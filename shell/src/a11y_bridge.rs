//! W7.H2 — the platform screen-reader bridge. The GUI hands the ENGINE's accessibility tree to
//! AccessKit (→ AT-SPI on Linux; the macOS/Windows adapters come in through the same `accesskit_winit`
//! crate and compile from the same call sites). Nothing here computes a role or a name: the tree is
//! `manuk_a11y::accesskit_bridge::tree_update` of the page's own `A11yNode`, so an assistive
//! technology reads exactly what the agent reads. This module only (1) declares which nodes accept
//! which actions — AT-SPI's `Action` interface exists only where a node says so — and (2) moves the
//! document-space bounds into window space so a screen magnifier / hit-test lands on the pixels.

use accesskit::{Action, Role, TreeUpdate};
use manuk_a11y::A11yNode;

/// Project the engine tree for a window whose page content starts `top` px below the window's top edge
/// and is scrolled by `scroll_y` document px.
pub fn tree_for(root: &A11yNode, top: f32, scroll_y: f32) -> TreeUpdate {
    let mut up = manuk_a11y::accesskit_bridge::tree_update(root);
    decorate(&mut up, top, scroll_y);
    up
}

/// Node ids for the browser's own chrome. DOM NodeIds count up from 0, so the chrome takes the top of
/// the u64 range and can never collide with a page node.
pub const WINDOW_ID: u64 = u64::MAX;
pub const TOOLBAR_ID: u64 = u64::MAX - 1;
pub const OMNIBOX_ID: u64 = u64::MAX - 2;
pub const TABLIST_ID: u64 = u64::MAX - 3;
pub const BACK_ID: u64 = u64::MAX - 4;
pub const FORWARD_ID: u64 = u64::MAX - 5;
pub const RELOAD_ID: u64 = u64::MAX - 6;
pub const NEWTAB_ID: u64 = u64::MAX - 7;
/// Tab `i` (strip order) is `TAB_BASE - i`.
pub const TAB_BASE: u64 = u64::MAX - 100;

/// What the GUI tells the bridge about its own (painted, non-DOM) chrome.
pub struct ChromeInfo {
    /// `(title-or-url, is_active)` per tab, strip order.
    pub tabs: Vec<(String, bool)>,
    pub omnibox_open: bool,
    /// What the omnibox holds: the typed text while open, else the current URL.
    pub omnibox_text: String,
    pub omnibox_focused: bool,
    /// Window width in physical px, the display scale, and the painted tab strip `(x, width)` per tab
    /// plus the `+` button x, all in CSS px — what `draw_chrome` paints, so bounds land on the pixels.
    pub win_w: f64,
    pub dpr: f64,
    pub tab_x: Vec<(f64, f64)>,
    pub newtab_x: f64,
    pub field_w: f64,
}

/// Which strip tab (if any) an AT-targeted id names.
pub fn tab_index(id: u64) -> Option<usize> {
    (id <= TAB_BASE && id > TAB_BASE - 1000).then(|| (TAB_BASE - id) as usize)
}

/// Re-root `up` under a window node that also carries the browser chrome (tab strip, back/forward/
/// reload, new-tab, the address field), so a screen reader can reach the omnibox and the tabs, not
/// only the page. The page tree is left exactly as the engine produced it.
pub fn wrap_with_chrome(mut up: TreeUpdate, chrome: &ChromeInfo) -> TreeUpdate {
    use accesskit::{Node, NodeId};
    let page_root = up.tree.as_ref().map(|t| t.root);
    let btn = |label: &str| {
        let mut n = Node::new(Role::Button);
        n.set_label(label);
        n.add_action(Action::Click);
        n
    };
    let mut tab_ids = Vec::new();
    let mut extra: Vec<(NodeId, Node)> = Vec::new();
    for (i, (title, active)) in chrome.tabs.iter().enumerate() {
        let id = NodeId(TAB_BASE - i as u64);
        let mut n = Node::new(Role::Tab);
        n.set_label(if title.is_empty() {
            "New Tab"
        } else {
            title.as_str()
        });
        n.set_selected(*active);
        n.add_action(Action::Click);
        extra.push((id, n));
        tab_ids.push(id);
    }
    let mut newtab = btn("New tab");
    newtab.add_action(Action::Focus);
    extra.push((NodeId(NEWTAB_ID), newtab));
    tab_ids.push(NodeId(NEWTAB_ID));
    let mut tablist = Node::new(Role::TabList);
    tablist.set_label("Tabs");
    tablist.set_children(tab_ids);
    extra.push((NodeId(TABLIST_ID), tablist));
    extra.push((NodeId(BACK_ID), btn("Back")));
    extra.push((NodeId(FORWARD_ID), btn("Forward")));
    extra.push((NodeId(RELOAD_ID), btn("Reload")));
    let mut omni = Node::new(Role::UrlInput);
    omni.set_label("Address and search bar");
    omni.set_value(chrome.omnibox_text.clone());
    omni.add_action(Action::Focus);
    omni.add_action(Action::SetValue);
    extra.push((NodeId(OMNIBOX_ID), omni));
    let mut toolbar = Node::new(Role::Toolbar);
    toolbar.set_label("Navigation");
    toolbar.set_children(vec![
        NodeId(BACK_ID),
        NodeId(FORWARD_ID),
        NodeId(RELOAD_ID),
        NodeId(OMNIBOX_ID),
    ]);
    extra.push((NodeId(TOOLBAR_ID), toolbar));
    let mut win = Node::new(Role::Window);
    win.set_label("manuk");
    let mut kids = vec![NodeId(TABLIST_ID), NodeId(TOOLBAR_ID)];
    kids.extend(page_root);
    win.set_children(kids);
    extra.push((NodeId(WINDOW_ID), win));
    let (d, strip, band) = (chrome.dpr, 32.0, 44.0);
    let rect = |x0: f64, y0: f64, x1: f64, y1: f64| accesskit::Rect {
        x0: x0 * d,
        y0: y0 * d,
        x1: x1 * d,
        y1: y1 * d,
    };
    for (id, n) in extra.iter_mut() {
        let r = match id.0 {
            WINDOW_ID => accesskit::Rect {
                x0: 0.0,
                y0: 0.0,
                x1: chrome.win_w,
                y1: chrome.win_w,
            },
            TABLIST_ID => accesskit::Rect {
                x0: 0.0,
                y0: 0.0,
                x1: chrome.win_w,
                y1: strip * d,
            },
            TOOLBAR_ID => accesskit::Rect {
                x0: 0.0,
                y0: strip * d,
                x1: chrome.win_w,
                y1: (strip + band) * d,
            },
            NEWTAB_ID => rect(chrome.newtab_x, 0.0, chrome.newtab_x + 30.0, strip),
            BACK_ID => rect(0.0, strip, 30.0, strip + band),
            FORWARD_ID => rect(30.0, strip, 56.0, strip + band),
            RELOAD_ID => rect(56.0, strip, 92.0, strip + band),
            OMNIBOX_ID => accesskit::Rect {
                x0: 112.0 * d,
                y0: (strip + 6.0) * d,
                x1: 112.0 * d + chrome.field_w,
                y1: (strip + band - 6.0) * d,
            },
            i => match tab_index(i).and_then(|k| chrome.tab_x.get(k)) {
                Some((x, w)) => rect(*x, 0.0, x + w, strip),
                None => continue,
            },
        };
        n.set_bounds(r);
    }
    up.nodes.extend(extra);
    if let Some(t) = up.tree.as_mut() {
        t.root = NodeId(WINDOW_ID);
    }
    if chrome.omnibox_focused {
        up.focus = NodeId(OMNIBOX_ID);
    }
    up
}

/// Which actions a node of this role accepts. Click = activate (follow a link, press, toggle);
/// Focus = move the caret/keyboard focus there; SetValue = replace a text field's value.
fn actions_for(role: Role) -> &'static [Action] {
    match role {
        Role::Link
        | Role::Button
        | Role::CheckBox
        | Role::RadioButton
        | Role::Switch
        | Role::MenuItem
        | Role::Tab
        | Role::ComboBox
        | Role::ListBoxOption => &[Action::Click, Action::Focus],
        Role::TextInput
        | Role::MultilineTextInput
        | Role::SearchInput
        | Role::PasswordInput
        | Role::EmailInput
        | Role::NumberInput
        | Role::UrlInput
        | Role::PhoneNumberInput => &[Action::Focus, Action::SetValue],
        _ => &[],
    }
}

fn decorate(up: &mut TreeUpdate, top: f32, scroll_y: f32) {
    let dy = (top - scroll_y) as f64;
    for (_, node) in up.nodes.iter_mut() {
        for a in actions_for(node.role()) {
            node.add_action(*a);
        }
        if let Some(mut b) = node.bounds() {
            b.y0 += dy;
            b.y1 += dy;
            node.set_bounds(b);
        }
    }
}

/// The centre of node `id`'s box in DOCUMENT space, for turning an AT "click" into the same
/// hit-tested click a pointer would make.
pub fn center_of(root: &A11yNode, id: manuk_dom::NodeId) -> Option<(f32, f32)> {
    if root.node == id {
        let b = root.bbox?;
        return Some((b.x + b.width / 2.0, b.y + b.height / 2.0));
    }
    root.children.iter().find_map(|c| center_of(c, id))
}

/// Gate seam: with `MANUK_A11Y_DUMP=<path>` set, write the tree that was SENT to the platform as TSV
/// (`role<TAB>label<TAB>value`, one node per line) so the AT-SPI gate can compare what an AT-SPI
/// client reads back against what the engine produced. Writing is atomic (rename) so a reader never
/// sees a half file. Unset in every real run.
pub fn dump_if_requested(up: &TreeUpdate) {
    let Ok(path) = std::env::var("MANUK_A11Y_DUMP") else {
        return;
    };
    let mut out = String::new();
    for (_, n) in &up.nodes {
        let t = |s: Option<&str>| s.unwrap_or("").replace(['\t', '\n'], " ");
        out.push_str(&format!(
            "{:?}\t{}\t{}\n",
            n.role(),
            t(n.label()),
            t(n.value())
        ));
    }
    let tmp = format!("{path}.tmp");
    if std::fs::write(&tmp, out).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

#[cfg(test)]
mod chrome_tests {
    use super::*;

    #[test]
    fn chrome_ids_never_collide_with_dom_ids_and_tabs_round_trip() {
        assert_eq!(tab_index(TAB_BASE), Some(0));
        assert_eq!(tab_index(TAB_BASE - 3), Some(3));
        assert_eq!(tab_index(5), None);
        assert_eq!(tab_index(OMNIBOX_ID), None);
    }

    #[test]
    fn wrap_roots_page_under_a_window_with_an_omnibox() {
        let page = TreeUpdate {
            nodes: vec![(accesskit::NodeId(0), accesskit::Node::new(Role::Document))],
            tree: Some(accesskit::Tree::new(accesskit::NodeId(0))),
            tree_id: accesskit::TreeId::ROOT,
            focus: accesskit::NodeId(0),
        };
        let info = ChromeInfo {
            tabs: vec![("A".into(), true)],
            omnibox_open: true,
            omnibox_text: "typed".into(),
            omnibox_focused: true,
            win_w: 800.0,
            dpr: 1.0,
            tab_x: vec![(0.0, 100.0)],
            newtab_x: 100.0,
            field_w: 400.0,
        };
        let up = wrap_with_chrome(page, &info);
        assert_eq!(up.tree.unwrap().root.0, WINDOW_ID);
        assert_eq!(up.focus.0, OMNIBOX_ID);
        let omni = up.nodes.iter().find(|(i, _)| i.0 == OMNIBOX_ID).unwrap();
        assert_eq!(omni.1.value(), Some("typed"));
        assert!(
            omni.1.bounds().is_some(),
            "AT-SPI exposes Component only for nodes with bounds"
        );
    }
}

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

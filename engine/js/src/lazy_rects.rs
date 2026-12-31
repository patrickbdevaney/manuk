//! FL.P1.11: the per-node rect map an input dispatch publishes to script, built on the first
//! geometry read instead of before every dispatch. Most hover/press/click handlers never ask where
//! anything is, and the map is a walk of the whole box tree.
//!
//! [`LazyRects::map`] hands out an empty placeholder to publish; the bindings pass whatever pointer
//! is published through [`resolve`], which builds the real map the first time one is read. A forced
//! reflow republishes its own maps and never comes through here.
//!
//! One difference from building eagerly: a map built after the handler mutated the tree *without*
//! forcing a reflow (`elementFromPoint`) walks the old boxes against the new parents.
//!
//! `MANUK_NO_LAZY_RECTS=1` builds eagerly (the A/B off arm); `MANUK_LAZY_RECTS_MUTATE=empty` never
//! builds (the gate's mutant).

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;

pub type RectMap = HashMap<manuk_dom::NodeId, [f32; 4]>;

struct Inner {
    /// Published in place of the real map; its address is what says "not built yet".
    placeholder: RectMap,
    built: OnceCell<RectMap>,
    build: Box<dyn Fn() -> RectMap>,
}

thread_local! {
    static LIVE: RefCell<Vec<*const Inner>> = const { RefCell::new(Vec::new()) };
}

/// Lives as long as the dispatch that publishes it; drop it after the dispatch's reflow scope.
pub struct LazyRects {
    inner: Box<Inner>,
}

impl LazyRects {
    /// `build` runs at most once, during a script re-entry that happens while `self` is alive.
    pub fn new(build: impl Fn() -> RectMap + 'static) -> LazyRects {
        let inner = Box::new(Inner {
            placeholder: HashMap::new(),
            built: OnceCell::new(),
            build: Box::new(build),
        });
        if std::env::var_os("MANUK_NO_LAZY_RECTS").is_some() {
            let _ = inner.built.set((inner.build)());
        }
        LIVE.with(|l| l.borrow_mut().push(&*inner as *const Inner));
        LazyRects { inner }
    }

    /// The map to publish to script.
    pub fn map(&self) -> &RectMap {
        &self.inner.placeholder
    }
}

impl Drop for LazyRects {
    fn drop(&mut self) {
        let me = &*self.inner as *const Inner;
        LIVE.with(|l| l.borrow_mut().retain(|&p| p != me));
    }
}

/// The published pointer, or the built map when it is a live placeholder.
#[cfg_attr(not(feature = "_sm"), allow(dead_code))]
pub(crate) fn resolve(published: *const RectMap) -> *const RectMap {
    let found = LIVE.with(|l| {
        l.borrow()
            .iter()
            .rev()
            // SAFETY: an entry is removed by `Drop` before its box is freed.
            .find(|&&p| std::ptr::eq(unsafe { &(*p).placeholder }, published))
            .copied()
    });
    let Some(inner) = found else { return published };
    if std::env::var("MANUK_LAZY_RECTS_MUTATE").as_deref() == Ok("empty") {
        return published;
    }
    // SAFETY: as above; the borrow of `LIVE` is released, so `build` may take it again.
    let inner = unsafe { &*inner };
    inner.built.get_or_init(|| (inner.build)())
}

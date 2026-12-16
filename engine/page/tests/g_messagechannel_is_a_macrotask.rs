//! **G_MESSAGECHANNEL_IS_A_MACROTASK — a posted message waits for the microtask queue to drain.**
//! (USABLE.1.a.a; login.yahoo.com painted a 0 px page until this.)
//!
//! React's scheduler yields by posting a message and returning. If the message is delivered as a
//! MICROTASK it runs before anything else in the event loop — network completions included — so a
//! hydrating app that suspended on a chunk still in flight spins on the microtask queue forever.
//!
//! The probe: a chain of 40 self-requeueing microtasks, and a message posted before the chain's
//! second link. A macrotask handler sees the chain finished; a microtask-queued one sees it running.
//!
//! **To watch it go RED:** in engine/js/src/sm/event_loop.rs make `MessageChannel.postMessage` use
//! `queueMicrotask` again.
use manuk_text::FontContext;

#[test]
fn a_posted_message_is_delivered_after_the_microtask_queue_drains() {
    let fonts = FontContext::new();
    let html = r##"<!doctype html><html><body><div id="out">unset</div><script>
var link = 0, chainDone = false, seenAtMessage = -1;
function step() { link++; if (link < 40) { queueMicrotask(step); } else { chainDone = true; } }
queueMicrotask(step);
var mc = new MessageChannel();
mc.port1.onmessage = function () {
  seenAtMessage = link;
  document.getElementById('out').textContent = 'link=' + seenAtMessage + ' chainDone=' + chainDone;
};
mc.port2.postMessage(null);
</script></body></html>"##;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let page = rt.block_on(async {
        let mut p =
            manuk_page::Page::load_async(html, "http://127.0.0.1:9/index.html", &fonts, 800.0)
                .await;
        p.finish_loading(&fonts, 800.0).await;
        p
    });
    let root = page.dom().root();
    let n = manuk_css::query_selector_all(page.dom(), root, "#out")[0];
    assert_eq!(page.dom().text_content(n), "link=40 chainDone=true");
}

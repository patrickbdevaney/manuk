//! W7.H3 — built-in content blocking for the HUMAN GUI: EasyList + EasyPrivacy (pinned under
//! `engine/net/data/`) on Brave's `adblock` engine, network + cosmetic.
//!
//! **Off by default** (agent mode, tests, headless): the GUI front-end calls [`set_enabled`] at
//! startup. Page content stays untrusted: only requests carrying a page initiator are judged —
//! a top-level navigation is never blocked. Without the `adblock` feature everything here is inert.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);
/// Requests refused since start (for the scorecard / UI counter).
pub static BLOCKED: AtomicU64 = AtomicU64::new(0);

/// Turn human-mode blocking on/off (GUI: on unless the user opted out; agent mode: off).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::SeqCst);
}
pub fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

/// Request type guessed from the path extension (call sites do not carry it).
pub fn guess_type(url: &str) -> &'static str {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    match path.rsplit('.').next().unwrap_or("") {
        "js" | "mjs" => "script",
        "gif" | "png" | "jpg" | "jpeg" | "webp" | "svg" | "avif" => "image",
        "css" => "stylesheet",
        _ => "other",
    }
}

#[cfg(feature = "adblock")]
mod imp {
    use std::collections::HashSet;
    use std::sync::mpsc::{channel, Sender};
    use std::sync::Mutex;

    pub const EASYLIST: &str = include_str!("../data/easylist.txt");
    pub const EASYPRIVACY: &str = include_str!("../data/easyprivacy.txt");

    enum Q {
        Net(String, String, &'static str, Sender<bool>),
        Cosmetic(String, Sender<(HashSet<String>, bool, HashSet<String>)>),
        Generic(
            Vec<String>,
            Vec<String>,
            HashSet<String>,
            Sender<Vec<String>>,
        ),
    }

    static TX: Mutex<Option<Sender<Q>>> = Mutex::new(None);
    static OVERRIDE: Mutex<Option<String>> = Mutex::new(None);

    /// Test seam: replace the combined list text (None = the pinned lists).
    pub fn set_list(text: Option<String>) {
        *OVERRIDE.lock().unwrap() = text;
        *TX.lock().unwrap() = None;
    }

    fn tx() -> Sender<Q> {
        let mut g = TX.lock().unwrap();
        g.get_or_insert_with(|| {
            let (tx, rx) = channel::<Q>();
            let over = OVERRIDE.lock().unwrap().clone();
            // The engine is not `Send`: one thread owns it.
            std::thread::spawn(move || {
                use adblock::lists::{FilterSet, ParseOptions};
                let mut fs = FilterSet::new(false);
                match over {
                    Some(t) => {
                        fs.add_filter_list(t, ParseOptions::default());
                    }
                    None => {
                        fs.add_filter_list(EASYLIST.to_string(), ParseOptions::default());
                        fs.add_filter_list(EASYPRIVACY.to_string(), ParseOptions::default());
                    }
                }
                let e = adblock::Engine::new_with_filter_set(fs);
                for q in rx {
                    match q {
                        Q::Net(url, src, ty, r) => {
                            let b = adblock::request::Request::new(&url, &src, ty, "GET")
                                .map(|req| e.check_network_request(&req).should_block())
                                .unwrap_or(false);
                            let _ = r.send(b);
                        }
                        Q::Cosmetic(url, r) => {
                            let u = e.url_cosmetic_resources(&url);
                            let _ = r.send((u.hide_selectors, u.generichide, u.exceptions));
                        }
                        Q::Generic(c, i, ex, r) => {
                            let _ = r.send(e.hidden_class_id_selectors(&c, &i, &ex));
                        }
                    }
                }
            });
            tx
        })
        .clone()
    }

    pub fn blocks(url: &str, source: &str, ty: &'static str) -> bool {
        let (rtx, rrx) = channel();
        if tx()
            .send(Q::Net(url.into(), source.into(), ty, rtx))
            .is_err()
        {
            return false;
        }
        rrx.recv().unwrap_or(false)
    }

    /// `selector { display:none !important }` rules, one per selector (one invalid selector must
    /// not void the rest of a list). `classes`/`ids` are the document's tokens for generic hiding.
    pub fn cosmetic_css(page_url: &str, classes: &[String], ids: &[String]) -> String {
        let (rtx, rrx) = channel();
        if tx().send(Q::Cosmetic(page_url.into(), rtx)).is_err() {
            return String::new();
        }
        let Ok((mut sel, generichide, exc)) = rrx.recv() else {
            return String::new();
        };
        if !generichide {
            let (gtx, grx) = channel();
            if tx()
                .send(Q::Generic(classes.to_vec(), ids.to_vec(), exc, gtx))
                .is_ok()
            {
                if let Ok(g) = grx.recv() {
                    sel.extend(g);
                }
            }
        }
        let mut v: Vec<String> = sel.into_iter().filter(|s| !s.contains('{')).collect();
        v.sort();
        let mut out = String::new();
        for s in v {
            out.push_str(&s);
            out.push_str("{display:none!important}\n");
        }
        out
    }
}

#[cfg(feature = "adblock")]
pub use imp::set_list;

/// Should this subresource (requested by the page at `initiator`) be refused? `None` initiator =
/// top-level navigation / embedder request: never blocked.
pub fn blocks(url: &str, initiator: Option<&str>) -> bool {
    if !enabled() {
        return false;
    }
    let Some(src) = initiator else { return false };
    #[cfg(feature = "adblock")]
    {
        let b = imp::blocks(url, src, guess_type(url));
        if b {
            BLOCKED.fetch_add(1, Ordering::Relaxed);
        }
        b
    }
    #[cfg(not(feature = "adblock"))]
    {
        let _ = (url, src);
        false
    }
}

/// Element-hiding stylesheet for the page at `page_url` ("" when off).
pub fn cosmetic_css(page_url: &str, classes: &[String], ids: &[String]) -> String {
    if !enabled() || !page_url.starts_with("http") {
        return String::new();
    }
    #[cfg(feature = "adblock")]
    {
        imp::cosmetic_css(page_url, classes, ids)
    }
    #[cfg(not(feature = "adblock"))]
    {
        let _ = (classes, ids);
        String::new()
    }
}

#[cfg(all(test, feature = "adblock"))]
mod tests {
    use super::*;

    /// Fixture conformance: (url, page, expected_blocked). Pre-registered gate: >= 95% agree.
    /// Process-global flag/list ⇒ one test.
    #[test]
    fn fixture_conformance_and_cosmetic() {
        set_list(None);
        set_enabled(true);
        let page = "https://news-site.example/";
        let must_block = [
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "https://securepubads.g.doubleclick.net/tag/js/gpt.js",
            "https://www.google-analytics.com/analytics.js",
            "https://www.googletagmanager.com/gtag/js?id=G-1",
            "https://connect.facebook.net/en_US/fbevents.js",
            "https://static.ads-twitter.com/uwt.js",
            "https://cdn.taboola.com/libtrc/loader.js",
            "https://widgets.outbrain.com/outbrain.js",
            "https://bat.bing.com/bat.js",
            "https://script.hotjar.com/modules.js",
            "https://cdn.mxpnl.com/libs/mixpanel-2-latest.min.js",
            "https://js-agent.newrelic.com/nr-loader-spa.min.js",
            "https://sb.scorecardresearch.com/beacon.js",
            "https://ads.pubmatic.com/AdServer/js/pwt.js",
            "https://static.criteo.net/js/ld/publishertag.js",
            "https://c.amazon-adsystem.com/aax2/apstag.js",
            "https://secure.quantserve.com/quant.js",
            "https://cdn.krxd.net/controltag/abc.js",
            "https://example-ads.net/banner/ad.gif?ad_type=banner&adserver=x",
            "https://tracker.example/pixel.gif?utm_source=a&cid=1&ga_cid=2",
        ];
        let must_allow = [
            "https://news-site.example/app.js",
            "https://news-site.example/style.css",
            "https://cdn.jsdelivr.net/npm/vue@3/dist/vue.global.js",
            "https://cdnjs.cloudflare.com/ajax/libs/jquery/3.7.1/jquery.min.js",
            "https://fonts.googleapis.com/css2?family=Inter",
            "https://upload.wikimedia.org/wikipedia/commons/a/a9/Example.jpg",
            "https://images.unsplash.com/photo-1.jpg",
            "https://news-site.example/img/hero.webp",
            "https://unpkg.com/react@18/umd/react.production.min.js",
            "https://www.gstatic.com/images/branding/product/1x/logo.png",
            "https://news-site.example/api/articles.json",
            "https://avatars.githubusercontent.com/u/1?v=4",
            "https://static.licdn.com/sc/h/abc.js",
            "https://res.cloudinary.com/demo/image/upload/sample.jpg",
            "https://news-site.example/video/clip.mp4",
            "https://news-site.example/fonts/inter.woff2",
            "https://cdn.shopify.com/s/files/1/0001/theme.css",
            "https://i.ytimg.com/vi/abc/hqdefault.jpg",
            "https://news-site.example/favicon.ico",
            "https://news-site.example/js/main.bundle.js",
        ];
        let mut ok = 0;
        let mut bad = vec![];
        for u in must_block {
            if blocks(u, Some(page)) {
                ok += 1
            } else {
                bad.push(format!("missed {u}"))
            }
        }
        for u in must_allow {
            if !blocks(u, Some(page)) {
                ok += 1
            } else {
                bad.push(format!("overblocked {u}"))
            }
        }
        let total = must_block.len() + must_allow.len();
        let pct = 100.0 * ok as f64 / total as f64;
        eprintln!("conformance {ok}/{total} = {pct:.1}% ; {bad:?}");
        assert!(pct >= 95.0, "conformance {pct:.1}% < 95%: {bad:?}");
        // Top-level navigation is never blocked, even to a listed host.
        assert!(!blocks(
            "https://www.google-analytics.com/analytics.js",
            None
        ));
        // Off ⇒ nothing blocked (agent mode).
        set_enabled(false);
        assert!(!blocks(must_block[0], Some(page)));
        set_enabled(true);
        // Cosmetic: a url-specific + generic rule produce hide CSS.
        set_list(Some(
            "###sponsored-box\nexample.org##.promo-banner\n##.ad-slot\n||tracker.test^\n".into(),
        ));
        let css = cosmetic_css(
            "https://example.org/a",
            &["promo-banner".into(), "ad-slot".into(), "content".into()],
            &["sponsored-box".into()],
        );
        eprintln!("css={css}");
        assert!(css.contains(".promo-banner{display:none!important}"));
        assert!(css.contains(".ad-slot{display:none!important}"));
        assert!(css.contains("#sponsored-box{display:none!important}"));
        assert!(!css.contains(".content"));
        // Mutation guard: an empty list blocks nothing and hides nothing.
        set_list(Some(String::new()));
        assert!(!blocks("https://tracker.test/x.js", Some(page)));
        assert!(cosmetic_css("https://example.org/a", &["ad-slot".into()], &[]).is_empty());
        set_list(None);
        set_enabled(false);
    }
}

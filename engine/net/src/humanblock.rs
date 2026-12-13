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

    use crate::hostsplit::{table_has, table_has_suffix};
    use std::io::Read;

    // Written by `build.rs` from the pinned lists: plain `||host^` and `##.class` / `###id` rules as
    // hash tables, the rest as gzipped text. Only the rest is compiled into the `adblock` engine
    // (W7.H3.a.a.a); the inflated text is one large allocation, returned to the OS once parsed.
    const HOSTS_ANY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/hosts_any.bin"));
    const HOSTS_THIRD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/hosts_third.bin"));
    const GENERIC_HIDE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/generic_hide.bin"));
    const RULES_REST_GZ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/rules_rest.gz"));

    fn rules_rest() -> String {
        let mut out = String::with_capacity(2 << 20);
        if let Err(e) = flate2::read::GzDecoder::new(RULES_REST_GZ).read_to_string(&mut out) {
            tracing::error!("content blocker: embedded rules unreadable: {e}");
        }
        out
    }

    /// The engine plus the host tables that stand in for the rules it was not given.
    pub(super) struct Split {
        pub(super) engine: adblock::Engine,
        any: &'static [u8],
        third: &'static [u8],
        generic: &'static [u8],
    }

    impl Split {
        /// `over` replaces the pinned lists (test seam): all of it goes to the engine, no tables.
        pub(super) fn new(over: Option<String>) -> Self {
            use adblock::lists::{FilterSet, ParseOptions};
            let (text, any, third, generic) = match over {
                Some(t) => (t, &[][..], &[][..], &[][..]),
                None => (rules_rest(), HOSTS_ANY, HOSTS_THIRD, GENERIC_HIDE),
            };
            let mut fs = FilterSet::new(false);
            fs.add_filter_list(text, ParseOptions::default());
            Split {
                engine: adblock::Engine::new_with_filter_set(fs),
                any,
                third,
                generic,
            }
        }

        pub(super) fn should_block(&self, url: &str, source: &str, ty: &str) -> bool {
            let Ok(req) = adblock::request::Request::new(url, source, ty, "GET") else {
                return false;
            };
            if self.engine.check_network_request(&req).should_block() {
                return true;
            }
            let listed = table_has_suffix(self.any, &req.hostname)
                || (req.is_third_party && table_has_suffix(self.third, &req.hostname));
            // A table hit is a match like any other: the engine's exceptions still get the last word.
            listed
                && self
                    .engine
                    .check_network_request_subset(&req, true, false)
                    .should_block()
        }
    }

    impl Split {
        /// The selectors to hide on the page at `url`, given its class and id tokens.
        pub(super) fn hidden_selectors(
            &self,
            url: &str,
            classes: &[String],
            ids: &[String],
        ) -> HashSet<String> {
            let u = self.engine.url_cosmetic_resources(url);
            let mut sel = u.hide_selectors;
            if u.generichide {
                return sel;
            }
            sel.extend(
                self.engine
                    .hidden_class_id_selectors(classes, ids, &u.exceptions),
            );
            let tokens = classes
                .iter()
                .map(|c| format!(".{c}"))
                .chain(ids.iter().map(|i| format!("#{i}")));
            sel.extend(tokens.filter(|s| table_has(self.generic, s) && !u.exceptions.contains(s)));
            sel
        }
    }

    enum Q {
        Net(String, String, &'static str, Sender<bool>),
        Cosmetic(String, Vec<String>, Vec<String>, Sender<HashSet<String>>),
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
                let split = Split::new(over);
                for q in rx {
                    match q {
                        Q::Net(url, src, ty, r) => {
                            let _ = r.send(split.should_block(&url, &src, ty));
                        }
                        Q::Cosmetic(url, classes, ids, r) => {
                            let _ = r.send(split.hidden_selectors(&url, &classes, &ids));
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
        let q = Q::Cosmetic(page_url.into(), classes.to_vec(), ids.to_vec(), rtx);
        if tx().send(q).is_err() {
            return String::new();
        }
        let Ok(sel) = rrx.recv() else {
            return String::new();
        };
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

    /// W7.H3.a.a.a: the split (host tables + reduced engine) must decide exactly like the engine
    /// holding the full lists. Probes: every `@@` exception's own URL, and every 3rd plain host rule
    /// (plus a subdomain of it), from both a third-party and a first-party page.
    #[test]
    fn split_decides_like_the_full_lists() {
        use crate::hostsplit::plain_host_rule;
        use adblock::lists::{FilterSet, ParseOptions};
        let lists = [
            include_str!("../data/easylist.txt"),
            include_str!("../data/easyprivacy.txt"),
        ];
        let mut fs = FilterSet::new(false);
        for l in lists {
            fs.add_filter_list(l.to_string(), ParseOptions::default());
        }
        let full = adblock::Engine::new_with_filter_set(fs);
        let split = imp::Split::new(None);

        let mut probes: Vec<(String, String)> = Vec::new();
        let other = "https://news-site.example/".to_string();
        let mut plain = 0;
        for line in lists.iter().flat_map(|l| l.lines()) {
            if let Some((h, _)) = plain_host_rule(line) {
                plain += 1;
                if plain % 3 == 0 {
                    probes.push((format!("https://{h}/a.js"), other.clone()));
                    probes.push((format!("https://sub.{h}/p.gif"), other.clone()));
                    probes.push((format!("https://{h}/x"), format!("https://{h}/")));
                    probes.push((format!("https://not{h}/a.js"), other.clone()));
                }
            } else if let Some(body) = line.strip_prefix("@@||") {
                let (pat, opts) = body.split_once('$').unwrap_or((body, ""));
                let url = format!("https://{}", pat.replace(['^', '*', '|'], "/"));
                let src = opts
                    .split(',')
                    .find_map(|o| o.strip_prefix("domain="))
                    .and_then(|d| d.split('|').find(|d| !d.starts_with('~')))
                    .map(|d| format!("https://{d}/"));
                probes.push((url.clone(), src.unwrap_or_else(|| other.clone())));
                probes.push((url.clone(), url));
            }
        }
        assert!(plain > 50_000, "the split moved only {plain} rules");

        // Cosmetic: every table selector's token, on a neutral page and on every exception's page.
        let (mut classes, mut ids) = (Vec::new(), Vec::new());
        let mut pages: std::collections::BTreeSet<String> = [other.clone()].into();
        for line in lists.iter().flat_map(|l| l.lines()) {
            if let Some(sel) = crate::hostsplit::simple_generic_rule(line) {
                match sel.split_at(1) {
                    (".", n) => classes.push(n.to_string()),
                    (_, n) => ids.push(n.to_string()),
                }
            } else if let Some((domains, _)) = line.split_once("#@#") {
                pages.extend(
                    domains
                        .split(',')
                        .filter(|d| !d.is_empty() && !d.starts_with('~') && !d.contains('*'))
                        .map(|d| format!("https://{d}/")),
                );
            } else if let Some(h) = line
                .strip_prefix("@@||")
                .filter(|l| l.contains("generichide"))
                .and_then(|l| l.split(['^', '/', '$']).next())
            {
                pages.insert(format!("https://{h}/"));
            }
        }
        assert!(classes.len() + ids.len() > 8_000);
        let mut hidden = 0;
        for page in &pages {
            let u = full.url_cosmetic_resources(page);
            let mut want = u.hide_selectors;
            if !u.generichide {
                want.extend(full.hidden_class_id_selectors(&classes, &ids, &u.exceptions));
            }
            hidden += want.len();
            let got = split.hidden_selectors(page, &classes, &ids);
            let diff: Vec<&String> = want.symmetric_difference(&got).take(5).collect();
            assert!(diff.is_empty(), "{page}: selectors differ, e.g. {diff:?}");
        }
        eprintln!(
            "cosmetic equivalence: {} table selectors, {} pages, {hidden} hides, 0 differ",
            classes.len() + ids.len(),
            pages.len()
        );
        let (mut blocked, mut differ) = (0usize, Vec::new());
        for (url, src) in &probes {
            for ty in ["script", "image", "stylesheet", "other"] {
                let want = adblock::request::Request::new(url, src, ty, "GET")
                    .map(|r| full.check_network_request(&r).should_block())
                    .unwrap_or(false);
                blocked += usize::from(want);
                if split.should_block(url, src, ty) != want {
                    differ.push(format!("{ty} {url} from {src}: full={want}"));
                }
            }
        }
        eprintln!(
            "split equivalence: {plain} table rules, {} probes x4 types, {blocked} blocked, {} differ",
            probes.len(),
            differ.len()
        );
        assert!(
            differ.is_empty(),
            "{} differ, e.g. {:?}",
            differ.len(),
            &differ[..differ.len().min(10)]
        );
    }
}

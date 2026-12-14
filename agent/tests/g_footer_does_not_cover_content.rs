//! **G_FOOTER_DOES_NOT_COVER_CONTENT — DRIVE.1.a (chrome_ver=145.0.7632.116).**
//!
//! quotes.toscrape.com/scroll: after 10 quotes load, the first view withheld the 10th quote's author as
//! `covered` and the agent miscounted (L12 1/3). The page's sticky-footer CSS (`html{position:relative;
//! min-height:100%}` `.footer{position:absolute;bottom:0;height:6em;background:#f5f5f5}`, `body{margin-bottom:60px}`)
//! lays an opaque abspos footer over the bottom of the document. Only text the footer really paints over may be
//! withheld; the author line sits above it. A really covered line (REAL) must still be withheld.

use manuk_agent::AgentBrowser;

fn page() -> String {
    let mut q = String::new();
    for i in 1..=10 {
        q.push_str(&format!("<div class='quote'><span class='text'>Quote number {i} text</span><span>by <small class='author'>Author{i}</small></span><div class='tags'>Tags: <a class='tag'>t{i}</a> <a class='tag'>u{i}</a></div></div>"));
    }
    format!(
        r#"<!doctype html><html><head><style>
body{{font-family:sans-serif;margin-bottom:60px}}
.container{{width:1170px;margin:0 auto;padding:0 15px;overflow:auto}}
.quote{{padding:10px;margin-bottom:30px;border:1px solid #333}}
.quote span.text{{display:block;margin-bottom:5px;font-size:large}}
.quote .tags{{margin-top:10px}}
.tag{{padding:2px 5px;color:white;font-size:small;background-color:#7CA3E6}}
html{{position:relative;min-height:100%}}
.footer{{position:absolute;bottom:0;width:100%;height:6em;background-color:#f5f5f5}}
.container .text-muted{{margin:20px 0}}
</style></head><body><div class="container"><div class="quotes">{q}</div></div>
<footer class="footer"><div class="container"><p class="text-muted">Quotes by: GoodReads</p></div></footer></body></html>"#
    )
}

fn serve(body: String) -> String {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut tmp = [0u8; 4096];
            let _ = s.read(&mut tmp);
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
        }
    });
    format!("http://{addr}/")
}

#[test]
fn footer_leaves_the_last_authors_visible_and_real_cover_withheld() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let mut b = AgentBrowser::new(1280, 800);
        b.navigate(&serve(page())).await.expect("load");
        let why = b.shield().unwrap().reason_lines();
        assert!(!why.contains("Author10") && !why.contains("covered"), "10th author withheld:\n{why}");

        // control: a box that really paints over text still withholds it.
        let real = page().replace(
            "</body>",
            "<div style='position:absolute;left:0;top:0;width:100%;height:60px;z-index:5;background:#fff'>over</div></body>",
        ).replace("<div class=\"quotes\">", "<div class=\"quotes\"><p>SECRETWORD</p>");
        let mut b2 = AgentBrowser::new(1280, 800);
        b2.navigate(&serve(real)).await.expect("load");
        let why2 = b2.shield().unwrap().reason_lines();
        assert!(why2.contains("SECRETWORD"), "really covered text not withheld:\n{why2}");
    });
}

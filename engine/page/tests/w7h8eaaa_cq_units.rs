//! W7.H8.e.a.a.a — container query length units resolve against the nearest query container, not the
//! viewport (Chrome 145). The page is 1024px wide, so a viewport fallback gives `50cqw` = 512px.
use manuk_text::FontContext;

fn page(html: &str) -> manuk_page::Page {
    manuk_page::Page::load(html, "https://example.test/", &FontContext::new(), 1024.0)
}

fn size(p: &manuk_page::Page, id: &str) -> (f32, f32) {
    let n = p
        .dom()
        .flat_descendants(p.dom().root())
        .into_iter()
        .find(|&n| p.dom().element(n).and_then(|e| e.attr("id")) == Some(id))
        .expect("id");
    let r = p.node_rects()[&n];
    (r.width, r.height)
}

#[test]
fn cqw_resolves_against_the_container() {
    let p = page(
        "<style>body{margin:0}.c{width:400px;container-type:inline-size}\
         #a{width:50cqw;height:10px}#b{width:calc(100cqi - 100px);height:10px}\
         #d{width:var(--half);--half:50cqw;height:10px}\
         .p::before{content:'';display:block;width:25cqw;height:7px}</style>\
         <div class=c><div id=a></div><div><div id=b></div></div><div id=d></div></div>\
         <div id=i style='width:400px;container-type:inline-size'><div id=s style='width:50cqw;height:10px'></div></div>\
         <div id=out style='width:50cqw;height:10px'></div>",
    );
    assert_eq!(size(&p, "a").0, 200.0, "child of the container");
    assert_eq!(size(&p, "b").0, 300.0, "grandchild, inside calc()");
    assert_eq!(size(&p, "d").0, 200.0, "through a custom property");
    assert_eq!(size(&p, "s").0, 200.0, "style= attribute");
    assert_eq!(size(&p, "out").0, 512.0, "no container: the viewport");
}

#[test]
fn nearest_container_wins_and_each_axis_skips_to_one_that_has_it() {
    let p = page(
        "<style>body{margin:0}#o{width:600px;height:300px;container-type:size}\
         #n{width:200px;container-type:inline-size}\
         #x{width:50cqw;height:50cqh}#y{width:10cqmax;height:10cqmin}</style>\
         <div id=o><div id=n><div id=x></div><div id=y></div></div></div>",
    );
    assert_eq!(size(&p, "x"), (100.0, 150.0), "cqw inner, cqh outer");
    assert_eq!(size(&p, "y"), (30.0, 20.0), "cqmax/cqmin of 200 and 300");
}

#[test]
fn a_container_is_the_container_of_its_own_pseudo_element() {
    let p = page(
        "<style>body{margin:0}#c{width:400px;container-type:inline-size}\
         #c::before{content:'';display:block;width:50cqw;height:10px}\
         #w{width:max-content}</style><div id=c></div>",
    );
    let c = p.dom().find_first("div").expect("div");
    let before = p
        .styles_of(c)
        .and_then(|s| s.before.clone())
        .expect("::before");
    assert_eq!(before.width, manuk_css::Dim::Px(200.0));
}

#[test]
fn units_inside_an_at_container_rule_resolve_too() {
    let p = page(
        "<style>body{margin:0}#c{width:400px;container-type:inline-size}#a{height:10px;width:1px}\
         @container (min-width:300px){#a{width:25cqw}}</style><div id=c><div id=a></div></div>",
    );
    assert_eq!(size(&p, "a").0, 100.0);
}

/// The restyle paths (forced reflow, incremental sized pass, last-size guess) follow a resize.
#[test]
fn a_script_resizing_the_container_moves_the_units() {
    let p = page(
        "<style>body{margin:0}#c{width:400px;container-type:inline-size}#a{width:50cqw;height:10px}</style>\
         <div id=c><div id=a></div></div><p>x</p><p>y</p><p>z</p><p>w</p><pre id=log></pre>\
         <script>var c=document.getElementById('c'),a=document.getElementById('a'),o=[a.offsetWidth];\
         c.style.width='600px';o.push(a.offsetWidth);c.style.width='100px';o.push(a.offsetWidth);\
         a.style.width='10cqw';o.push(a.offsetWidth);\
         document.getElementById('log').textContent=o.join(' ');</script>",
    );
    let log = p
        .dom()
        .flat_descendants(p.dom().root())
        .into_iter()
        .find(|&n| p.dom().element(n).and_then(|e| e.attr("id")) == Some("log"))
        .expect("log");
    assert_eq!(p.dom().text_content(log), "200 300 50 10");
    assert_eq!(size(&p, "a").0, 10.0);
}

"""FL.A1: the 60 full-browser flows. Frozen before the first measured run (see README.md); never tuned to results.
Each flow = pages (served under /f/<ID>/), steps (a semantic DSL both arms execute), and a verify condition on what the
SERVER logged (verify.py helpers). Step vocabulary is in run.py. `{ID}` pages use relative URLs, so they work on either host."""
import server
FLOWS = []          # dicts: id, family, title, steps, verify
def page(fid, rest, html, ctype="text/html; charset=utf-8", hdrs=()):
    server.PAGES[f"{fid}/{rest}"] = (ctype, html, tuple(hdrs))
def flow(fid, family, title, steps, verify, pages=None, index=None):
    if index is not None:
        page(fid, "", index); page(fid, "index", index)
    for k, v in (pages or {}).items(): page(fid, k, v)
    FLOWS.append({"id": fid, "family": family, "title": title, "steps": steps, "verify": verify})
IMG = lambda e: f"fetch('b/{e}?r='+Math.random())"
IMGV = lambda e, v: f"fetch('b/{e}?v='+encodeURIComponent({v}))"
LOGIN_FORM = ("<title>login</title><h1>Sign in</h1><form method=post action='login{q}'>{extra}<label>User <input name=user></label>"
              "<label>Password <input type=password name=pass></label>{remember}<button>Sign in</button></form>")
def login_page(q="", remember="", extra=""): return LOGIN_FORM.format(q=q, remember=remember, extra=extra)
FORM = "<title>{t}</title><form method=post action=post>{body}<button>Send</button></form>"
UP = "<title>{t}</title><form method=post action=upload enctype=multipart/form-data>{body}<button>Upload</button></form>"
BTN = lambda ev, label="Press": f"<title>fr</title><button onclick=\"{IMG(ev)}\">{label}</button>"
LOGIN = [("goto", ""), ("type", "User", "alice"), ("type", "Password", "wonderland"), ("click", "Sign in")]

# ---------------- A: persisted profile reused across runs ----------------
flow("A01", "profile", "persistent cookie survives a browser restart", [("goto", ""), ("click", "Set preference"), ("restart",), ("goto", "show"), ("read", "show")],
     "cookie_after_restart", index="<title>a01</title><a href='set?kind=persist&v=blue'>Set preference</a>")
flow("A02", "profile", "session cookie is dropped on restart (browser semantics)", [("goto", ""), ("click", "Set session preference"), ("restart",), ("goto", "show"), ("read", "show")],
     "session_cookie_dropped", index="<title>a02</title><a href='set?kind=session&v=red'>Set session preference</a>")
flow("A03", "profile", "localStorage survives a browser restart", [("goto", ""), ("click", "Save note"), ("restart",), ("goto", ""), ("click", "Report note")],
     "ls_after_restart", index="<title>a03</title><button onclick=\"localStorage.setItem('n','kept-4471')\">Save note</button>"
     "<button onclick=\"" + IMGV("ls", "localStorage.getItem('n')||'NONE'") + "\">Report note</button>")
flow("A04", "profile", "log in once, reuse the session in a second run without logging in", LOGIN[:0] + [("goto", ""), ("type", "User", "alice"), ("type", "Password", "wonderland"), ("check", "Remember"), ("click", "Sign in"), ("restart",), ("goto", "account"), ("read", "acct")],
     "reused_login", index=login_page(remember="<label><input type=checkbox name=remember> Remember me</label>"))
flow("A05", "profile", "cookies on two sites stay separate across restart", [("goto", "set?kind=persist&v=main-one"), ("goto", "@ALT@/f/A05/set?kind=persist&v=alt-two"), ("restart",), ("goto", "show"), ("read", "main"), ("goto", "@ALT@/f/A05/show"), ("read", "alt")],
     "two_sites_separate", index="<title>a05</title>")
flow("A06", "profile", "logout is remembered across restart", [("goto", ""), ("type", "User", "alice"), ("type", "Password", "wonderland"), ("check", "Remember"), ("click", "Sign in"), ("click", "Log out"), ("restart",), ("goto", "account"), ("read", "acct")],
     "logout_persisted", index=login_page(remember="<label><input type=checkbox name=remember> Remember me</label>"))

# ---------------- B: login + cookie/session reuse ----------------
flow("B01", "login", "form login lands on the account page", LOGIN + [("read", "acct")], "login_ok", index=login_page())
flow("B02", "login", "wrong password, then the right one", [("goto", ""), ("type", "User", "alice"), ("type", "Password", "nope"), ("click", "Sign in"), ("read", "err"), ("type", "User", "alice"), ("type", "Password", "wonderland"), ("click", "Sign in"), ("read", "acct")],
     "login_retry", index=login_page())
flow("B03", "login", "CSRF hidden token travels with the form", [("goto", "csrf"), ("type", "Note", "hello"), ("click", "Save"), ("read", "saved")], "csrf_ok", index="<title>b03</title>")
# B04 needs a logged-out start: on a shared profile (soak.py) an earlier cycle's session would skip the form. PRECONDITION is
# the logout navigation; soak.py --drop-precondition removes it (the control that brings the mismatches back).
PRECONDITION = ("goto", "logout")
flow("B04", "login", "login redirect returns to the page you wanted", [PRECONDITION, ("goto", "private"), ("type", "User", "alice"), ("type", "Password", "wonderland"), ("click", "Sign in"), ("read", "private")],
     "next_redirect", index=login_page(q="?next=private"))
flow("B06", "login", "SameSite=Lax cookie rides a top-level link navigation", [("goto", "@ALT@/f/B06/set?kind=persist&v=lax-1&lax=1"), ("goto", ""), ("click", "Open alt site"), ("read", "show")],
     "lax_link", index="<title>b06</title><a href='@ALT@/f/B06/show'>Open alt site</a>")
flow("B07", "login", "logout clears the session", LOGIN + [("click", "Log out"), ("goto", "account"), ("read", "acct")], "logged_out", index=login_page())
flow("C01", "forms", "choose an option in a select", [("goto", ""), ("select", "Colour", "blue"), ("click", "Send")], "field:color=blue",
     index=FORM.format(t="c01", body="<label>Colour <select name=color><option value=red>Red</option><option value=blue>Blue</option><option value=green>Green</option></select></label>"))
flow("C02", "forms", "tick two checkboxes", [("goto", ""), ("check", "Alpha"), ("check", "Gamma"), ("click", "Send")], "fields:a=1,g=1",
     index=FORM.format(t="c02", body="<label><input type=checkbox name=a value=1> Alpha</label><label><input type=checkbox name=b value=1> Beta</label><label><input type=checkbox name=g value=1> Gamma</label>"))
flow("C03", "forms", "pick a radio button", [("goto", ""), ("check", "Express"), ("click", "Send")], "field:ship=express",
     index=FORM.format(t="c03", body="<label><input type=radio name=ship value=std> Standard</label><label><input type=radio name=ship value=express> Express</label>"))
flow("C04", "forms", "multi-line text keeps its newline", [("goto", ""), ("type", "Message", "line one\nline two"), ("click", "Send")], "field_nl:msg",
     index=FORM.format(t="c04", body="<label>Message <textarea name=msg></textarea></label>"))
flow("C05", "forms", "fill three fields in one go and submit", [("goto", ""), ("fill", [("Name", "Ada"), ("Email", "ada@example.com"), ("Age", "36")]), ("click", "Send")], "fields:name=Ada,email=ada@example.com,age=36",
     index=FORM.format(t="c05", body="<label>Name <input name=name></label><label>Email <input type=email name=email></label><label>Age <input type=number name=age></label>"))
flow("C06", "forms", "POST-redirect-GET lands on a thanks page", [("goto", ""), ("type", "Name", "Grace"), ("click", "Send"), ("read", "done")], "prg",
     index="<title>c06</title><form method=post action=prg><label>Name <input name=name></label><button>Send</button></form>")
flow("C07", "forms", "client-side required validation blocks, then allows, the POST", [("goto", ""), ("click", "Send"), ("type", "Name", "Linus"), ("click", "Send")], "one_post:name=Linus",
     index=FORM.format(t="c07", body="<label>Name <input name=name required></label>"))
flow("D01", "files", "upload one file", [("goto", ""), ("upload", "Attachment", ["a.txt"]), ("click", "Upload")], "uploaded:a.txt",
     index=UP.format(t="d01", body="<label>Attachment <input type=file name=f></label>"))
flow("D02", "files", "upload two files at once", [("goto", ""), ("upload", "Attachments", ["a.txt", "b.bin"]), ("click", "Upload")], "uploaded:a.txt,b.bin",
     index=UP.format(t="d02", body="<label>Attachments <input type=file name=f multiple></label>"))
flow("D03", "files", "file plus a text field in one multipart form", [("goto", ""), ("type", "Caption", "my photo"), ("upload", "Attachment", ["b.bin"]), ("click", "Upload")], "uploaded:b.bin+field:cap=my photo",
     index=UP.format(t="d03", body="<label>Caption <input name=cap></label><label>Attachment <input type=file name=f></label>"))
flow("D04", "files", "download a Content-Disposition attachment", [("goto", ""), ("download", "Download report")], "downloaded:report.csv",
     index="<title>d04</title><a href='dl/report.csv'>Download report</a>")
flow("D05", "files", "download a file the page builds in JS (blob + a[download])", [("goto", ""), ("download", "Export")], "downloaded:notes.txt",
     index="<title>d05</title><a id=x download='notes.txt' href='#'>Export</a><script>var a=document.getElementById('x');a.href=URL.createObjectURL(new Blob(['blob-made-8812\\n'],{type:'text/plain'}));</script>")
flow("D06", "files", "download that needs the login cookie", LOGIN + [("goto", "gate"), ("download", "Get secure file")], "downloaded:secure.txt",
     index=login_page(), pages={"gate": "<title>gate</title><a href='dl/secure.txt'>Get secure file</a>"})
flow("E01", "popups", "a target=_blank link opens a tab the agent can use", [("goto", ""), ("click", "Open help"), ("tab", 2), ("read", "tab")], "beacon:helpopen",
     index="<title>e01</title><a href='help' target=_blank>Open help</a>", pages={"help": "<title>help</title><p>Help page 5521</p><script>" + IMG("helpopen") + "</script>"})
flow("E02", "popups", "window.open from a click opens a tab", [("goto", ""), ("click", "Launch"), ("tab", 2), ("read", "tab")], "beacon:popopen",
     index="<title>e02</title><button onclick=\"window.open('pop')\">Launch</button>", pages={"pop": "<title>pop</title><p>Popup 3309</p><script>" + IMG("popopen") + "</script>"})
flow("E03", "popups", "the popup posts a message back to the opener", [("goto", ""), ("click", "Launch"), ("tab", 2), ("click", "Send hello"), ("tab", 1), ("read", "opener")], "text:opener:got: hello-7741",
     index="<title>e03</title><button onclick=\"window.open('pop')\">Launch</button><p id=o>waiting</p><script>addEventListener('message',function(e){document.getElementById('o').textContent='got: '+e.data})</script>",
     pages={"pop": "<title>pop</title><button onclick=\"opener.postMessage('hello-7741','*')\">Send hello</button>"})
flow("E04", "popups", "accept an alert and the page carries on", [("goto", ""), ("dialog", "accept"), ("click", "Warn")], "beacon:afteralert",
     index="<title>e04</title><button onclick=\"alert('careful');" + IMG("afteralert") + "\">Warn</button>")
flow("E05", "popups", "dismiss a confirm dialog", [("goto", ""), ("dialog", "dismiss"), ("click", "Delete")], "beacon:confirmfalse",
     index="<title>e05</title><button onclick=\"if(confirm('sure?')){" + IMG("confirmtrue") + "}else{" + IMG("confirmfalse") + "}\">Delete</button>")
flow("E06", "popups", "answer a prompt with text", [("goto", ""), ("dialog", "accept", "manuk-ans"), ("click", "Ask")], "beacon_v:prompted=manuk-ans",
     index="<title>e06</title><button onclick=\"var v=prompt('name?');fetch('b/prompted?v='+encodeURIComponent(v))\">Ask</button>")
flow("F01", "iframes", "click a button inside a same-origin iframe", [("goto", ""), ("click", "Inner press")], "beacon:f01in",
     index="<title>f01</title><iframe src='inner' width=300 height=100></iframe>", pages={"inner": BTN("f01in", "Inner press")})
flow("F02", "iframes", "click a button inside a cross-origin iframe", [("goto", ""), ("click", "Alien press")], "beacon_host:f02in=localhost",
     index="<title>f02</title><iframe src='@ALT@/f/F02/inner' width=300 height=100></iframe>", pages={"inner": BTN("f02in", "Alien press")})
flow("F03", "iframes", "click through two nested iframes", [("goto", ""), ("click", "Deep press")], "beacon:f03in",
     index="<title>f03</title><iframe src='mid' width=400 height=200></iframe>", pages={"mid": "<title>mid</title><iframe src='inner' width=300 height=100></iframe>", "inner": BTN("f03in", "Deep press")})
flow("F04", "iframes", "click a button inside a srcdoc iframe", [("goto", ""), ("click", "Srcdoc press")], "beacon:f04in",
     index="<title>f04</title><iframe width=300 height=100 srcdoc=\"<button onclick=&quot;fetch('b/f04in')&quot;>Srcdoc press</button>\"></iframe>")
flow("F05", "iframes", "submit a form that lives in an iframe", [("goto", ""), ("type", "Inner name", "Zed"), ("click", "Inner send")], "fields:name=Zed",
     index="<title>f05</title><iframe src='inner' width=400 height=120></iframe>", pages={"inner": "<title>in</title><form method=post action=post><label>Inner name <input name=name></label><button>Inner send</button></form>"})
flow("F06", "iframes", "the iframe posts a message that updates the parent", [("goto", ""), ("click", "Tell parent"), ("read", "parent")], "text:parent:child says hi-6620",
     index="<title>f06</title><p id=o>quiet</p><iframe src='inner' width=300 height=100></iframe><script>addEventListener('message',function(e){document.getElementById('o').textContent='child says '+e.data})</script>",
     pages={"inner": "<title>in</title><button onclick=\"parent.postMessage('hi-6620','*')\">Tell parent</button>"})
flow("F07", "iframes", "a sandboxed iframe with allow-scripts still works", [("goto", ""), ("click", "Sandboxed press")], "beacon:f07in",
     index="<title>f07</title><iframe sandbox='allow-scripts' src='inner' width=300 height=100></iframe>", pages={"inner": BTN("f07in", "Sandboxed press")})

# ---------------- G: shadow DOM ----------------
CE = "<title>{t}</title><script>{js}</script>{html}"
flow("G01", "shadow", "click a button inside an open shadow root", [("goto", ""), ("click", "Shadow go")], "beacon:g01",
     index="<title>g01</title><div id=h></div><script>var r=document.getElementById('h').attachShadow({mode:'open'});r.innerHTML=\"<button>Shadow go</button>\";r.querySelector('button').onclick=function(){" + IMG("g01") + "}</script>")
flow("G02", "shadow", "type into an input inside a shadow root", [("goto", ""), ("type", "Shadow field", "typed-3318", True)], "beacon_v:g02=typed-3318",
     index="<title>g02</title><div id=h></div><script>var r=document.getElementById('h').attachShadow({mode:'open'});r.innerHTML=\"<label>Shadow field <input></label>\";var i=r.querySelector('input');i.addEventListener('keydown',function(e){if(e.key=='Enter')fetch('b/g02?v='+encodeURIComponent(i.value))})</script>")
flow("G03", "shadow", "click through two nested shadow roots", [("goto", ""), ("click", "Nested go")], "beacon:g03",
     index="<title>g03</title><div id=a></div><script>var r1=document.getElementById('a').attachShadow({mode:'open'});r1.innerHTML='<div id=b></div>';var r2=r1.getElementById('b').attachShadow({mode:'open'});r2.innerHTML='<button>Nested go</button>';r2.querySelector('button').onclick=function(){" + IMG("g03") + "}</script>")
flow("G04", "shadow", "click a slotted light-DOM link inside a shadow host", [("goto", ""), ("click", "Slotted press")], "beacon:g04",
     index="<title>g04</title><div id=h><button id=sb>Slotted press</button></div><script>var r=document.getElementById('h').attachShadow({mode:'open'});r.innerHTML='<div style=\"border:1px solid\"><slot></slot></div>';document.getElementById('sb').onclick=function(){" + IMG("g04") + "}</script>")
flow("G05", "shadow", "click a button in a declarative shadow root", [("goto", ""), ("click", "Declared go")], "beacon:g05",
     index="<title>g05</title><div id=h><template shadowrootmode=open><button onclick=\"" + IMG("g05").replace("'", "&#39;") + "\">Declared go</button></template></div>")

# ---------------- H: SPAs ----------------
SPA_ROUTER = ("<title>spa</title><nav><a href='#/home'>Home</a> <a href='#/about'>About</a></nav><main id=m></main><script>"
              "function r(){var h=location.hash||'#/home';document.getElementById('m').textContent=h=='#/about'?'About page 4417':'Home page 1102'}"
              "addEventListener('hashchange',r);r()</script>")
flow("H01", "spa", "hash router swaps content without a load", [("goto", ""), ("click", "About"), ("read", "main")], "text:main:About page 4417", index=SPA_ROUTER)
flow("H02", "spa", "pushState router, then Back", [("goto", ""), ("click", "About"), ("read", "a"), ("back",), ("read", "b")], "text2:a:About view 2204;b:Home view 9081",
     index="<title>h02</title><a href='/f/H02/about' id=a>About</a><main id=m>Home view 9081</main><script>document.getElementById('a').onclick=function(e){e.preventDefault();history.pushState({},'','/f/H02/about');document.getElementById('m').textContent='About view 2204'};"
           "addEventListener('popstate',function(){document.getElementById('m').textContent=location.pathname.endsWith('about')?'About view 2204':'Home view 9081'})</script>")
flow("H03", "spa", "fetch fills a list after a click", [("goto", ""), ("click", "Load items"), ("wait", "item-3"), ("read", "list")], "text:list:item-3",
     index="<title>h03</title><button onclick=\"fetch('items.json').then(r=>r.json()).then(j=>{document.getElementById('l').textContent=j.items.join(' ')})\">Load items</button><p id=l></p>")
flow("H04", "spa", "content that arrives after a timer", [("goto", ""), ("wait", "late-8830"), ("read", "late")], "text:late:late-8830",
     index="<title>h04</title><p id=m>loading</p><script>setTimeout(function(){document.getElementById('m').textContent='late-8830'},1500)</script>")
flow("H05", "spa", "typeahead suggestions from fetch, then pick one", [("goto", ""), ("type", "Search", "ma"), ("click", "market")], "beacon_v:picked=market",
     index="<title>h05</title><label>Search <input id=q></label><ul id=s></ul><script>var q=document.getElementById('q');q.addEventListener('input',function(){fetch('suggest?q='+encodeURIComponent(q.value)).then(r=>r.json()).then(function(a){var s=document.getElementById('s');s.innerHTML='';a.forEach(function(w){var b=document.createElement('button');b.textContent=w;b.onclick=function(){fetch('b/picked?v='+w)};s.appendChild(b)})})})</script>")
flow("H06", "spa", "content that loads when scrolled into view", [("goto", ""), ("scroll", 900), ("scroll", 900), ("wait", "lazy-5503"), ("read", "lazy")], "text:lazy:lazy-5503",
     index="<title>h06</title><div style='height:2400px'>top</div><p id=m>not yet</p><script>var done=false;function c(){if(!done&&scrollY>800){done=true;document.getElementById('m').textContent='lazy-5503'}}addEventListener('scroll',c);setInterval(c,200)</script>")
flow("I01", "pdf", "open a PDF URL and read its text", [("goto", "doc.pdf"), ("read", "pdf")], "text:pdf:manuk-pdf-token-5521", index="<title>i01</title>")
flow("I02", "pdf", "follow a link to a PDF and read its text", [("goto", ""), ("click", "Read the paper"), ("read", "pdf")], "text:pdf:manuk-pdf-token-5521",
     index="<title>i02</title><a href='doc.pdf'>Read the paper</a>")
flow("I03", "pdf", "a PDF served as an attachment downloads intact", [("goto", ""), ("download", "Get PDF")], "downloaded:doc.pdf",
     index="<title>i03</title><a href='dl/doc.pdf'>Get PDF</a>")
flow("I04", "pdf", "a PDF behind the login cookie is readable", LOGIN + [("goto", "secure.pdf"), ("read", "pdf")], "text:pdf:manuk-secure-pdf-9083", index=login_page())

# ---------------- J: other things a browser has to do ----------------
flow("J01", "browser", "follow a 301 -> 302 -> 200 redirect chain", [("goto", "r1"), ("read", "end")], "text:end:redirect-end-3304", index="<title>j01</title>")
flow("J02", "browser", "a custom 404 page is readable", [("goto", "missing"), ("read", "e404")], "text:e404:nothing-here-404", index="<title>j02</title>")
flow("J03", "browser", "gzip body and a Latin-1 page decode correctly", [("goto", "gz"), ("read", "gz"), ("goto", "latin"), ("read", "lat")], "text2:gz:gzip-body-6612 café;lat:café crème", index="<title>j03</title>")
flow("J04", "browser", "drag one element onto another", [("goto", ""), ("drag", "Card", "Done column")], "beacon:j04",
     index="<title>j04</title><div id=c role=button aria-label=Card draggable=true style='width:80px;height:40px;background:#9cf'>Card</div><div id=d role=button aria-label='Done column' style='width:200px;height:100px;background:#cfc;margin-top:20px'>Done column</div><script>var c=document.getElementById('c'),d=document.getElementById('d');c.ondragstart=function(e){e.dataTransfer.setData('text','x')};d.ondragover=function(e){e.preventDefault()};d.ondrop=function(e){e.preventDefault();" + IMG("j04") + "};d.addEventListener('mouseup',function(){" + IMG("j04") + "})</script>")
flow("J05", "browser", "hover reveals a menu, then pick an item", [("goto", ""), ("hover", "Account"), ("click", "Settings")], "beacon:j05",
     index="<title>j05</title><style>#m{display:none}#w:hover #m,#w:focus-within #m{display:block}</style><div id=w><button>Account</button><div id=m><a href='#' onclick=\"" + IMG("j05") + ";return false\">Settings</a></div></div>")
flow("J06", "browser", "type into a contenteditable region", [("goto", ""), ("type", "Notes", "edited-9917")], "beacon_v:j06=edited-9917",
     index="<title>j06</title><div role=textbox aria-label=Notes contenteditable id=e style='border:1px solid;min-height:40px'></div><script>var e=document.getElementById('e');e.addEventListener('input',function(){clearTimeout(window.t);window.t=setTimeout(function(){fetch('b/j06?v='+encodeURIComponent(e.textContent))},150)})</script>")
flow("J08", "browser", "CORS fetch to the other site is allowed by its header", [("goto", ""), ("click", "Fetch alt"), ("wait", "item-5"), ("read", "out")], "text:out:item-5",
     index="<title>j08</title><button onclick=\"fetch('@ALT@/f/J08/items.json').then(r=>r.json()).then(j=>{document.getElementById('o').textContent=j.items.join(' ')})\">Fetch alt</button><p id=o></p>")

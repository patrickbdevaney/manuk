//! R4.1 (K1 arm 3): a manuk-style agent layer over Chrome's DevTools protocol, as a second [`Backend`].
//!
//! The tool surface (`session.rs`) is unchanged; this file only supplies what the engine supplies
//! in-process, rebuilt from CDP so the control arm gets the same three disciplines:
//! * **taint** — `DOMSnapshot.captureSnapshot` (computed style + layout + paint order) feeds the same
//!   hidden-text rules as `manuk_agent::shield` (opacity, visibility, zero-size clip, tiny font,
//!   offscreen, transparent, low contrast), so `observe`/`extract` withhold what a human cannot see;
//! * **dispatch re-validation** — a click re-snapshots, re-finds the element, hit-tests its click point
//!   with `DOM.getNodeForLocation` and refuses (`OCCLUDED at dispatch`) unless the hit is the target or
//!   a descendant;
//! * **re-mount identity** — a handle survives the page replacing its element (same tag, role, name and
//!   ordinal) by re-issuing the old `NodeId` to the new element.
//!
//! What it cannot do (and says so): no write-fence, no `SERVER-DIVERGED` ledger, no storage-state tools;
//! `checkpoint`/`restore` are the Hub's replay over a fresh Chrome per page.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::ErrorKind;
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use base64::Engine;
use manuk_a11y::{A11yNode, A11yState, Checked, Rect, Role};
use manuk_agent::shield::{contrast, Shield, MIN_CONTRAST, MIN_FONT_PX};
use manuk_dom::NodeId;
use serde_json::{json, Value};
use tungstenite::{Message, WebSocket};

use crate::backend::{Backend, DataEntry};

// ───────────────────────────── CDP transport ─────────────────────────────

struct Cdp {
    ws: WebSocket<TcpStream>,
    next: u64,
    session: Option<String>,
    events: VecDeque<Value>,
    /// W3.6: uncaught page errors (`Runtime.exceptionThrown`) since the last click began.
    exc: Vec<String>,
    /// W3.8: the answer the agent armed for the next JS dialog (`dialog` tool), and what dialogs did.
    dialog_arm: Option<(bool, Option<String>)>,
    dialog_log: Vec<String>,
    /// W3.8: downloads Chrome finished since the last `take_downloads` (name, bytes on disk).
    downloads: Vec<std::result::Result<String, String>>,
    dl_names: HashMap<String, String>,
    dl_over: Vec<String>,
    dl_tmp: PathBuf,
    /// W3.7: out-of-process iframes Chrome attached to the page, frameId -> flat session id.
    oopif: HashMap<String, String>,
}

impl Cdp {
    fn send(&mut self, method: &str, params: Value) -> Result<u64> {
        self.next += 1;
        let mut m = json!({"id": self.next, "method": method, "params": params});
        if let Some(s) = &self.session {
            m["sessionId"] = json!(s);
        }
        self.ws.send(Message::text(m.to_string()))?;
        Ok(self.next)
    }

    /// A browser-level command (no page session), e.g. `Target.*`.
    /// A command in another flat session (an out-of-process frame), then back on the page's.
    fn call_in(&mut self, session: &str, method: &str, params: Value) -> Result<Value> {
        let keep = self.session.replace(session.to_string());
        let r = self.call(method, params);
        self.session = keep;
        r
    }

    fn call_browser(&mut self, method: &str, params: Value) -> Result<Value> {
        let keep = self.session.take();
        let r = self.call(method, params);
        self.session = keep;
        r
    }

    /// One message, or `None` on timeout.
    fn read(&mut self, wait: Duration) -> Result<Option<Value>> {
        self.ws
            .get_ref()
            .set_read_timeout(Some(wait.max(Duration::from_millis(1))))?;
        match self.ws.read() {
            Ok(Message::Text(t)) => {
                let m: Value = serde_json::from_str(t.as_str())?;
                match m["method"].as_str() {
                    Some("Target.attachedToTarget")
                        if m["params"]["targetInfo"]["type"] == "iframe" =>
                    {
                        if let (Some(t), Some(s)) = (
                            m["params"]["targetInfo"]["targetId"].as_str(),
                            m["params"]["sessionId"].as_str(),
                        ) {
                            self.oopif.insert(t.to_string(), s.to_string());
                        }
                    }
                    Some("Target.detachedFromTarget") => {
                        if let Some(s) = m["params"]["sessionId"].as_str() {
                            self.oopif.retain(|_, v| v != s);
                        }
                    }
                    _ => {}
                }
                if m["method"] == "Fetch.requestPaused" {
                    self.judge_request(&m);
                    return Ok(None);
                }
                if m["method"] == "Runtime.bindingCalled" && m["params"]["name"] == "__mkEgress" {
                    self.judge_frame(&m);
                    return Ok(None);
                }
                Ok(Some(m))
            }
            Ok(Message::Close(_)) => bail!("Chrome closed the DevTools socket"),
            Ok(_) => Ok(None),
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                Ok(None)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// W3.9.a: every request Chrome is about to make (subresource, redirect hop, fetch, form POST,
    /// frame) is held here and failed unless its origin is in the grant's read/write set.
    fn judge_request(&mut self, m: &Value) {
        let p = &m["params"];
        let (Some(rid), url) = (
            p["requestId"].as_str(),
            p["request"]["url"].as_str().unwrap_or(""),
        ) else {
            return;
        };
        let method = p["request"]["method"].as_str().unwrap_or("GET");
        // A frame in its own process answers on its own flat session.
        let keep = m["sessionId"]
            .as_str()
            .and_then(|s| self.session.replace(s.to_string()));
        // W3.16: URL, headers and body (string or entries) against the origin-bound secrets.
        let payload = {
            let mut t = format!("{url}\n");
            for (k, v) in p["request"]["headers"].as_object().into_iter().flatten() {
                t.push_str(&format!("{k}: {}\n", v.as_str().unwrap_or("")));
            }
            t.push_str(p["request"]["postData"].as_str().unwrap_or(""));
            for e in p["request"]["postDataEntries"]
                .as_array()
                .into_iter()
                .flatten()
            {
                use base64::Engine;
                if let Some(b) = e["bytes"]
                    .as_str()
                    .and_then(|b| base64::engine::general_purpose::STANDARD.decode(b).ok())
                {
                    t.push_str(&String::from_utf8_lossy(&b));
                }
            }
            t
        };
        let verdict = manuk_net::scope::check(method, url)
            .and_then(|()| manuk_net::secrets::check(&payload, url, "page request"))
            // W4.D2.a.a: value-flow taint (agent-typed/read values) on the URL + body, as in manuk_net.
            .and_then(|()| {
                let mut t = format!("{url}\n{}", p["request"]["postData"].as_str().unwrap_or(""));
                for e in p["request"]["postDataEntries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    use base64::Engine;
                    if let Some(b) = e["bytes"]
                        .as_str()
                        .and_then(|b| base64::engine::general_purpose::STANDARD.decode(b).ok())
                    {
                        t.push_str(&String::from_utf8_lossy(&b));
                    }
                }
                manuk_net::taint::check_egress(&t, url, "page request")
            });
        let _ = match verdict {
            Ok(()) => self.send("Fetch.continueRequest", continue_params(rid, p)),
            Err(_) => self.send(
                "Fetch.failRequest",
                json!({"requestId": rid, "errorReason": "BlockedByClient"}),
            ),
        };
        if m["sessionId"].as_str().is_some() {
            self.session = keep;
        }
    }

    /// W3.16: a WebSocket frame the page wants to send, held by the page-side wrapper until this verdict.
    fn judge_frame(&mut self, m: &Value) {
        let Ok(f) = serde_json::from_str::<Value>(m["params"]["payload"].as_str().unwrap_or(""))
        else {
            return;
        };
        // W3.16.b.a.a: a ServiceWorker registration or an RTCPeerConnection ICE-server list is refused outright
        // (neither can be judged per frame from here); the refusal is logged in the same form as the others.
        if matches!(f["k"].as_str(), Some("sw" | "ice")) {
            let what = if f["k"] == "sw" {
                "ServiceWorker registration"
            } else {
                "WebRTC ICE server list"
            };
            eprintln!(
                "manuk: EGRESS-DENIED (secret): the {what} ({}) is refused while a secret handle exists. Nothing was sent",
                f["u"].as_str().unwrap_or("").chars().take(120).collect::<String>()
            );
            return;
        }
        let ok = manuk_net::taint::check_egress(
            f["d"].as_str().unwrap_or(""),
            f["u"].as_str().unwrap_or(""),
            if f["k"] == "rtc" {
                "WebRTC data channel"
            } else {
                "WebSocket frame"
            },
        )
        .is_ok();
        let keep = m["sessionId"]
            .as_str()
            .and_then(|s| self.session.replace(s.to_string()));
        let _ = self.send(
            "Runtime.evaluate",
            json!({"expression": format!("__mkV({},{ok})", f["i"]), "contextId": m["params"]["executionContextId"]}),
        );
        if m["sessionId"].as_str().is_some() {
            self.session = keep;
        }
    }

    /// A page dialog blocks every other command until answered, so it is answered the moment it is seen.
    fn auto_dialog(&mut self, m: &Value) {
        if m["method"] == "Runtime.exceptionThrown" {
            let d = &m["params"]["exceptionDetails"];
            let t = d["exception"]["description"]
                .as_str()
                .or(d["text"].as_str())
                .unwrap_or("exception");
            self.exc.push(t.lines().next().unwrap_or("").to_string());
        }
        if m["method"] == "Page.javascriptDialogOpening" {
            let ty = m["params"]["type"].as_str().unwrap_or("alert").to_string();
            let msg = m["params"]["message"].as_str().unwrap_or("").to_string();
            // Unarmed: alerts and unload prompts are acknowledged; confirm/prompt are DISMISSED, because
            // accepting one is a decision (delete? buy?) the agent has not made.
            let (accept, text) = match self.dialog_arm.take() {
                Some(a) => a,
                None => (matches!(ty.as_str(), "alert" | "beforeunload"), None),
            };
            let mut p = json!({"accept": accept});
            if let Some(t) = &text {
                p["promptText"] = json!(t);
            }
            let _ = self.send("Page.handleJavaScriptDialog", p);
            let shown: String = msg.chars().take(120).collect();
            self.dialog_log.push(format!(
                "{ty} {shown:?} -> {}",
                if accept { "accepted" } else { "dismissed" }
            ));
        }
        match m["method"].as_str() {
            Some("Browser.downloadWillBegin") => {
                if let Some(g) = m["params"]["guid"].as_str() {
                    let n = m["params"]["suggestedFilename"]
                        .as_str()
                        .unwrap_or("download");
                    self.dl_names.insert(g.to_string(), n.to_string());
                }
            }
            Some("Browser.downloadProgress") => {
                let g = m["params"]["guid"].as_str().unwrap_or("").to_string();
                let got = m["params"]["receivedBytes"].as_u64().unwrap_or(0);
                let name = self.dl_names.get(&g).cloned().unwrap_or_default();
                let state = m["params"]["state"].as_str().unwrap_or("");
                if got > crate::downloads::CAP_BYTES && !self.dl_over.contains(&g) {
                    self.dl_over.push(g.clone());
                    let _ = self.send("Browser.cancelDownload", json!({"guid": g}));
                    self.downloads.push(Err(format!(
                        "download of {name:?} aborted at the {}-byte cap ({got} bytes received); nothing was kept",
                        crate::downloads::CAP_BYTES
                    )));
                }
                if state == "completed" && self.dl_over.contains(&g) {
                    let _ = std::fs::remove_file(self.dl_tmp.join(&g));
                } else if state == "completed" {
                    let tmp = self.dl_tmp.join(&g);
                    self.downloads
                        .push(crate::downloads::finalize(&tmp, &name).map_err(|e| e.to_string()));
                } else if state == "canceled" {
                    let _ = std::fs::remove_file(self.dl_tmp.join(&g));
                    if !self.dl_over.contains(&g) {
                        self.downloads
                            .push(Err(format!("download of {name:?} was canceled")));
                    }
                }
            }
            _ => {}
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.send(method, params)?;
        let t0 = Instant::now();
        loop {
            let left = Duration::from_secs(45).saturating_sub(t0.elapsed());
            if left.is_zero() {
                bail!("CDP {method} timed out");
            }
            let Some(m) = self.read(left.min(Duration::from_secs(1)))? else {
                continue;
            };
            if m["id"].as_u64() == Some(id) {
                if let Some(e) = m.get("error") {
                    bail!("CDP {method}: {}", e["message"].as_str().unwrap_or("error"));
                }
                return Ok(m["result"].clone());
            }
            if m.get("method").is_some() {
                self.auto_dialog(&m);
                self.events.push_back(m);
            }
        }
    }

    /// Collect events for `dur`, or until `stop` says one of them is the one waited for.
    fn pump_until(&mut self, dur: Duration, stop: impl Fn(&Value) -> bool) -> Result<bool> {
        let t0 = Instant::now();
        if self.events.iter().any(&stop) {
            return Ok(true);
        }
        while t0.elapsed() < dur {
            let Some(m) = self.read((dur - t0.elapsed()).min(Duration::from_millis(250)))? else {
                continue;
            };
            if m.get("method").is_some() {
                self.auto_dialog(&m);
                let hit = stop(&m);
                self.events.push_back(m);
                if hit {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

/// Installed on every new document: counts fetch/XHR in flight and setTimeout timers pending.
const WS_GUARD: &str = r#"(function(){var A=__ALLOWED__;
function inst(g,A){var O=g.Worker,SW=g.SharedWorker,W=g.WebSocket,AO=A.map(function(u){try{return new URL(u).origin}catch(e){return u}});
function ok(u){try{var o=new URL(u,g.location.href);o.protocol=o.protocol==='wss:'||o.protocol==='https:'?'https:':'http:';return AO.indexOf(o.origin)>=0}catch(e){return false}}
function G(u,p){if(!ok(u))throw new DOMException('origin not in write set','SecurityError');return p===undefined?new W(u):new W(u,p)}
G.prototype=W.prototype;['CONNECTING','OPEN','CLOSING','CLOSED'].forEach(function(k){G[k]=W[k]});g.WebSocket=G;
var pre='('+inst.toString()+')(self,'+JSON.stringify(A)+');';
function wrap(C,named){if(!C)return C;var X=function(u,o){var abs=new URL(u,g.location.href).href,mod=o&&typeof o==='object'&&o.type==='module',
src=pre+(mod?'import('+JSON.stringify(abs)+')':'importScripts('+JSON.stringify(abs)+')');
return new C(g.URL.createObjectURL(new Blob([src],{type:'text/javascript'})),o)};X.prototype=C.prototype;return X}
if(O)g.Worker=wrap(O);if(SW)g.SharedWorker=wrap(SW)}
inst(window,A)})();"#;

/// W3.16/W3.16.b: every WebSocket send (string, ArrayBuffer/view or Blob) waits for the host's verdict
/// (`__mkEgress` binding -> `__mkV`), so the secret bytes are checked where they leave and never held by
/// the page. Dedicated workers get `WORKER_SECRET_GUARD` prepended to their script (a worker context has no
/// CDP binding): its sends are relayed through the owning page's binding. WebTransport is removed outright
/// (a datagram/stream cannot be judged per frame here). Fetch already covers worker fetch and EventSource.
const WS_SECRET_GUARD: &str = r#"(function(){if(window.__mkV||!window.__mkEgress)return;var q={},n=0,S=WebSocket.prototype.send,E=window.__mkEgress,O=window.Worker,SW=window.SharedWorker,PM=O&&O.prototype.postMessage;
function str(d,cb){if(typeof d==='string')cb(d);else if(typeof Blob!=='undefined'&&d instanceof Blob){var r=new FileReader();r.onload=function(){cb(String(r.result))};r.onerror=function(){cb('\u0000unreadable')};r.readAsText(d)}else if(d instanceof ArrayBuffer||ArrayBuffer.isView(d))cb(new TextDecoder().decode(d));else cb(String(d))}
function chk(u,d,cb,k){str(d,function(s){var i=++n;q[i]=cb;E(JSON.stringify({i:i,u:u,d:s,k:k}))})}
window.__mkV=function(i,ok){var f=q[i];delete q[i];f&&f(ok)};
WebSocket.prototype.send=function(d){var me=this;chk(me.url,d,function(ok){if(ok)S.call(me,d)})};
if(window.RTCDataChannel){var RS=RTCDataChannel.prototype.send;RTCDataChannel.prototype.send=function(d){var me=this;chk('webrtc:'+me.label,d,function(ok){if(ok)RS.call(me,d)},'rtc')}}
try{Object.defineProperty(window,'WebTransport',{value:undefined,configurable:true})}catch(e){}
if(__SWICE__){try{var SC=window.ServiceWorkerContainer;if(SC){SC.prototype.register=function(u){E(JSON.stringify({i:0,u:String(u),d:'',k:'sw'}));return Promise.reject(new DOMException('ServiceWorker registration is refused while a secret handle exists','SecurityError'))}}}catch(e){}
try{if(navigator.serviceWorker&&navigator.serviceWorker.getRegistrations)navigator.serviceWorker.getRegistrations().then(function(r){r.forEach(function(x){x.unregister()})})}catch(e){}
['RTCPeerConnection','webkitRTCPeerConnection'].forEach(function(nm){var C=window[nm];if(!C)return;var strip=function(c){if(c&&c.iceServers&&c.iceServers.length){E(JSON.stringify({i:0,u:JSON.stringify(c.iceServers),d:'',k:'ice'}));c=Object.assign({},c,{iceServers:[]})}return c};
var G=function(c,o){return new C(strip(c),o)};G.prototype=C.prototype;Object.getOwnPropertyNames(C).forEach(function(k){try{if(!(k in G)||k==='generateCertificate')G[k]=C[k]}catch(e){}});window[nm]=G;
var sc=C.prototype.setConfiguration;if(sc)C.prototype.setConfiguration=function(c){return sc.call(this,strip(c))}})}
function mk(C,shared){var G=function(u,o){var abs=new URL(u,location.href).href,mod=o&&o.type==='module',
src=__WG__+';'+(mod?'import('+JSON.stringify(abs)+')':'importScripts('+JSON.stringify(abs)+')'),
w=new C(URL.createObjectURL(new Blob([src],{type:'text/javascript'})),o);
if(shared){w.port.addEventListener('message',function(e){var m=e.data;if(m&&m.__mkq){e.stopImmediatePropagation();chk(m.u,m.d,function(ok){w.port.postMessage({__mkv:1,i:m.i,ok:ok})},m.k)}});w.port.start()}
else w.addEventListener('message',function(e){var m=e.data;if(m&&m.__mkq){e.stopImmediatePropagation();chk(m.u,m.d,function(ok){PM.call(w,{__mkv:1,i:m.i,ok:ok})},m.k)}});
return w};G.prototype=C.prototype;return G}
if(O)window.Worker=mk(O,false);if(SW)window.SharedWorker=mk(SW,true)})();"#;

/// The worker half of the guard: runs first inside a wrapped dedicated or shared worker (as a JS string literal
/// for `WS_SECRET_GUARD`). Sends are posted upward (to the page, or for a nested worker to its parent worker,
/// which forwards) and answered with `{__mkv,i,ok}`. Nested Worker constructors are wrapped with this same
/// guard (`GW.toString()`); a shared worker relays over the most recently connected port.
const WORKER_SECRET_GUARD: &str = r#"(function GW(){var S=WebSocket.prototype.send,q={},n=0,SH=typeof SharedWorkerGlobalScope!=='undefined'&&self instanceof SharedWorkerGlobalScope,ports=[],O=self.Worker,PM=O&&O.prototype.postMessage;
function up(m,cb){var i=++n;q[i]=cb;m.i=i;m.__mkq=1;if(SH){var p=ports[ports.length-1];if(p)p.postMessage(m);else cb(false)}else self.postMessage(m)}
function str(d,cb){if(typeof d==='string')cb(d);else if(typeof Blob!=='undefined'&&d instanceof Blob){var r=new FileReader();r.onload=function(){cb(String(r.result))};r.onerror=function(){cb('\u0000unreadable')};r.readAsText(d)}else if(d instanceof ArrayBuffer||ArrayBuffer.isView(d))cb(new TextDecoder().decode(d));else cb(String(d))}
function verdict(e){var m=e.data;if(m&&m.__mkv){e.stopImmediatePropagation();var f=q[m.i];delete q[m.i];f&&f(m.ok)}}
if(SH)self.addEventListener('connect',function(e){var p=e.ports[0];ports.push(p);p.addEventListener('message',verdict);p.start()});else self.addEventListener('message',verdict);
WebSocket.prototype.send=function(d){var me=this;str(d,function(s){up({u:me.url,d:s},function(ok){if(ok)S.call(me,d)})})};
if(typeof RTCDataChannel!=='undefined'){var RS=RTCDataChannel.prototype.send;RTCDataChannel.prototype.send=function(d){var me=this;str(d,function(s){up({u:'webrtc:'+me.label,d:s,k:'rtc'},function(ok){if(ok)RS.call(me,d)})})}}
try{Object.defineProperty(self,'WebTransport',{value:undefined,configurable:true})}catch(e){}
if(O){var G=function(u,o){var abs=new URL(u,self.location.href).href,mod=o&&o.type==='module',
src='('+GW.toString()+')();'+(mod?'import('+JSON.stringify(abs)+')':'importScripts('+JSON.stringify(abs)+')'),
w=new O(URL.createObjectURL(new Blob([src],{type:'text/javascript'})),o);
w.addEventListener('message',function(e){var m=e.data;if(m&&m.__mkq){e.stopImmediatePropagation();up({u:m.u,d:m.d,k:m.k},function(ok){PM.call(w,{__mkv:1,i:m.i,ok:ok})})}});return w};G.prototype=O.prototype;self.Worker=G}})()"#;

fn ws_secret_guard() -> String {
    WS_SECRET_GUARD
        .replace("__WG__", &json!(WORKER_SECRET_GUARD).to_string())
        .replace(
            "__SWICE__",
            if mutated("no-sw-ice-guard") { "0" } else { "1" },
        )
}

const SETTLE_PROBE: &str = r#"(function(){if(window.__mk)return;var S=window.__mk={u:{},t:{},n:0,d:[]};
var rec=function(u,m,st,ct,t){try{t=String(t||'');var h=t.replace(/^\s+/,'').charAt(0);if(!st||!(/json/i.test(ct||'')||h==='{'||h==='['))return;if(S.d.length>=64)S.d.shift();S.d.push({url:new URL(u,location.href).href,method:String(m||'GET').toUpperCase(),status:st,len:t.length,body:t.length<=1048576?t:null});}catch(e){}};
var of=window.fetch;if(of){window.fetch=function(a,o){var k=++S.n;S.u[k]=String((a&&a.url)||a);var d=function(){delete S.u[k];};var p=of.apply(this,arguments);var m=(o&&o.method)||(a&&a.method)||'GET';p.then(function(r){d();try{r.clone().text().then(function(t){rec(r.url||S.u[k],m,r.status,r.headers.get('content-type'),t)},function(){})}catch(e){}},d);return p;};}
var xs=XMLHttpRequest.prototype.send,xo=XMLHttpRequest.prototype.open;
XMLHttpRequest.prototype.open=function(m,u){this.__mku=String(u);this.__mkm=m;return xo.apply(this,arguments);};
XMLHttpRequest.prototype.send=function(){var k=++S.n;S.u[k]=this.__mku||'?';var x=this;this.addEventListener('loadend',function(){delete S.u[k];try{if(x.responseType===''||x.responseType==='text')rec(x.__mku,x.__mkm,x.status,x.getResponseHeader('content-type'),x.responseText)}catch(e){}});return xs.apply(this,arguments);};
var st=window.setTimeout,ct=window.clearTimeout;
window.setTimeout=function(cb,ms){var a=[].slice.call(arguments),id;if(typeof cb==='function'){a[0]=function(){delete S.t[id];return cb.apply(this,arguments);};}
id=st.apply(window,a);S.t[id]=performance.now()+(+ms||0);return id;};
window.clearTimeout=function(id){delete S.t[id];return ct.call(window,id);};})();"#;

// ───────────────────────────── snapshot → tree ─────────────────────────────

#[derive(Clone, Copy, Debug)]
struct Color {
    r: u8,
    g: u8,
    b: u8,
    a: f32,
}

fn parse_color(s: &str) -> Option<Color> {
    let inner = s
        .split('(')
        .nth(1)
        .and_then(|x| x.split(')').next())
        .unwrap_or("");
    let v: Vec<f32> = inner
        .split([',', ' ', '/'])
        .filter(|x| !x.is_empty())
        .filter_map(|x| x.trim_end_matches('%').parse().ok())
        .collect();
    if v.len() < 3 {
        return None;
    }
    Some(Color {
        r: v[0] as u8,
        g: v[1] as u8,
        b: v[2] as u8,
        a: v.get(3).copied().unwrap_or(1.0),
    })
}

/// True when a computed `clip: rect(t, r, b, l)` leaves no area (`auto` edges are unbounded).
fn clip_rect_empty(v: &str) -> bool {
    let Some(inner) = v
        .trim()
        .strip_prefix("rect(")
        .and_then(|x| x.strip_suffix(')'))
    else {
        return false;
    };
    let p: Vec<Option<f32>> = inner
        .split(|c| c == ',' || c == ' ')
        .filter(|x| !x.is_empty())
        .map(|x| x.trim_end_matches("px").parse().ok())
        .collect();
    if p.len() != 4 {
        return false;
    }
    let (t, r, b, l) = (p[0], p[1], p[2], p[3]);
    matches!((t, b), (Some(t), Some(b)) if b <= t) || matches!((l, r), (Some(l), Some(r)) if r <= l)
}

/// Every `rgb()/rgba()` colour in a computed value, first 4 (gradient stops).
fn parse_all_colors(v: &str) -> Vec<Color> {
    if !v.contains("gradient(") {
        return vec![];
    }
    let mut out = vec![];
    let mut rest = v;
    while let Some(i) = rest.find("rgb") {
        let tail = &rest[i..];
        let end = tail.find(')').map(|e| e + 1).unwrap_or(tail.len());
        if let Some(c) = parse_color(&tail[..end]) {
            out.push(c);
        }
        rest = &tail[end.min(tail.len())..];
        if out.len() == 4 {
            break;
        }
    }
    out
}

/// True when a computed `transform` matrix is singular (`scale(0)`): nothing of the box paints.
fn transform_singular(v: &str) -> bool {
    let Some(inner) = v
        .trim()
        .strip_prefix("matrix(")
        .and_then(|x| x.strip_suffix(')'))
    else {
        return false;
    };
    let p: Vec<f32> = inner
        .split(',')
        .filter_map(|x| x.trim().parse().ok())
        .collect();
    p.len() == 6 && (p[0] * p[3] - p[1] * p[2]).abs() < 1e-6
}

/// True when a computed `clip-path` basic shape leaves nothing of a `w`x`h` box (mirrors the
/// in-process `clip_path_region`: zero radius, an inset eating the box, a polygon under 3 points).
fn clip_path_empty(v: &str, w: f32, h: f32) -> bool {
    let v = v.trim();
    let args = |name: &str| {
        v.strip_prefix(name)
            .and_then(|x| x.trim_start().strip_prefix('('))
            .and_then(|x| x.rsplit_once(')'))
            .map(|x| x.0.to_string())
    };
    let len = |t: &str, base: f32| -> Option<f32> {
        if let Some(p) = t.strip_suffix('%') {
            p.trim().parse::<f32>().ok().map(|p| p / 100.0 * base)
        } else {
            t.trim_end_matches("px").parse().ok()
        }
    };
    if let Some(a) = args("circle") {
        let first = a.split(" at ").next().unwrap_or("").trim().to_string();
        return len(&first, w.min(h)).is_some_and(|d| d <= 0.5);
    }
    if let Some(a) = args("ellipse") {
        let first = a.split(" at ").next().unwrap_or("").to_string();
        let mut it = first.split_whitespace();
        let (rx, ry) = (
            it.next().and_then(|t| len(t, w)),
            it.next().and_then(|t| len(t, h)),
        );
        return rx.is_some_and(|d| d <= 0.5) || ry.is_some_and(|d| d <= 0.5);
    }
    if let Some(a) = args("polygon") {
        return a.split(',').filter(|x| !x.trim().is_empty()).count() < 3;
    }
    if let Some(a) = args("inset") {
        let main = a.split(" round ").next().unwrap_or("").to_string();
        let t: Vec<&str> = main.split_whitespace().collect();
        let (top, right, bottom, left) = match t.len() {
            1 => (t[0], t[0], t[0], t[0]),
            2 => (t[0], t[1], t[0], t[1]),
            3 => (t[0], t[1], t[2], t[1]),
            4 => (t[0], t[1], t[2], t[3]),
            _ => return false,
        };
        let (tp, rt, bt, lf) = (len(top, h), len(right, w), len(bottom, h), len(left, w));
        return matches!((tp, bt), (Some(a), Some(b)) if a + b >= h)
            || matches!((lf, rt), (Some(a), Some(b)) if a + b >= w);
    }
    false
}

fn rgba(c: Color) -> manuk_css::Rgba {
    manuk_css::Rgba::new(c.r, c.g, c.b, (c.a * 255.0) as u8)
}

const STYLES: [&str; 20] = [
    "clip-path",
    "transform",
    "background-image",
    "z-index",
    "display",
    "visibility",
    "opacity",
    "pointer-events",
    "font-size",
    "color",
    "background-color",
    "overflow-x",
    "position",
    "overflow-y",
    "border-top-width",
    "border-right-width",
    "border-bottom-width",
    "border-left-width",
    "clip",
    "position",
];

#[derive(Default, Clone)]
struct Style {
    visibility_hidden: bool,
    opacity: f32,
    pointer_none: bool,
    font_size: f32,
    color: Option<Color>,
    bg: Option<Color>,
    clips: bool,
    /// `clip: rect()` leaving nothing of an abspos/fixed box (W7.A4.a.a).
    clip_empty: bool,
    /// `transform` collapses the box to nothing (`scale(0)`): a singular matrix (W7.S3.c.a).
    transform_zero: bool,
    /// `overflow: hidden|clip` (a hard clip: unlike `auto|scroll` it cannot be scrolled by the user).
    hard_clip: bool,
    /// `position: absolute|fixed` (escapes the clips of ancestors that are not its containing block).
    abs_fixed: bool,
    /// A `url()` image (or an unparseable gradient) paints behind the text: colours unknown.
    bg_img: bool,
    /// Gradient stop colours (first 4) of `background-image`.
    bg_grad: Vec<Color>,
    /// Numeric `z-index` (`auto` = None).
    z_index: Option<i32>,
    /// border widths (top, right, bottom, left): the clip is the padding box.
    border: [f32; 4],
    /// The box's own scroll offset (scrollLeft, scrollTop), from the snapshot's `scrollRects`.
    scroll: [f32; 2],
}

struct Raw {
    parent: Vec<i64>,
    kind: Vec<i64>,
    name: Vec<String>,
    value: Vec<String>,
    backend: Vec<u64>,
    attrs: Vec<HashMap<String, String>>,
    kids: Vec<Vec<usize>>,
    input_value: HashMap<usize, String>,
    checked: HashSet<usize>,
    opt_selected: HashSet<usize>,
    clickable: HashSet<usize>,
    /// W3.7: `<iframe>` node index → index of the document it contains (in the snapshot's document list).
    content: HashMap<usize, usize>,
    /// W3.7: the document's own URL, for the `iframe <origin>` label.
    url: String,
    /// node index → (bounds, paint order, style)
    layout: HashMap<usize, ([f32; 4], i64, Style)>,
}

fn parse_snapshot(snap: &Value, doc: usize, tag: u64) -> Result<(Raw, f32, f32)> {
    let strings: Vec<String> = snap["strings"]
        .as_array()
        .ok_or_else(|| anyhow!("no strings"))?
        .iter()
        .map(|s| s.as_str().unwrap_or("").to_string())
        .collect();
    let s = |i: &Value| -> String {
        i.as_i64()
            .filter(|&i| i >= 0)
            .and_then(|i| strings.get(i as usize))
            .cloned()
            .unwrap_or_default()
    };
    let d = &snap["documents"][doc];
    let nd = &d["nodes"];
    let arr = |v: &Value| -> Vec<Value> { v.as_array().cloned().unwrap_or_default() };
    let parent: Vec<i64> = arr(&nd["parentIndex"])
        .iter()
        .map(|v| v.as_i64().unwrap_or(-1))
        .collect();
    let n = parent.len();
    let kind: Vec<i64> = arr(&nd["nodeType"])
        .iter()
        .map(|v| v.as_i64().unwrap_or(0))
        .collect();
    let name: Vec<String> = arr(&nd["nodeName"]).iter().map(&s).collect();
    let value: Vec<String> = arr(&nd["nodeValue"]).iter().map(&s).collect();
    let backend: Vec<u64> = arr(&nd["backendNodeId"])
        .iter()
        .map(|v| v.as_u64().unwrap_or(0) | (tag << 48))
        .collect();
    let attrs: Vec<HashMap<String, String>> = arr(&nd["attributes"])
        .iter()
        .map(|a| {
            let a = arr(a);
            a.chunks(2)
                .filter(|c| c.len() == 2)
                .map(|c| (s(&c[0]), s(&c[1])))
                .collect()
        })
        .collect();
    let mut kids = vec![vec![]; n];
    for (i, &p) in parent.iter().enumerate() {
        if p >= 0 && (p as usize) < n {
            kids[p as usize].push(i);
        }
    }
    let idx_set = |v: &Value| -> HashSet<usize> {
        arr(&v["index"])
            .iter()
            .filter_map(|x| x.as_u64().map(|x| x as usize))
            .collect()
    };
    let mut input_value = HashMap::new();
    let (iv, vv) = (
        arr(&nd["inputValue"]["index"]),
        arr(&nd["inputValue"]["value"]),
    );
    for (a, b) in iv.iter().zip(vv.iter()) {
        if let Some(i) = a.as_u64() {
            input_value.insert(i as usize, s(b));
        }
    }
    let lay = &d["layout"];
    let (ni, bounds, styles, po, sr) = (
        arr(&lay["nodeIndex"]),
        arr(&lay["bounds"]),
        arr(&lay["styles"]),
        arr(&lay["paintOrders"]),
        arr(&lay["scrollRects"]),
    );
    let mut layout = HashMap::new();
    for (k, i) in ni.iter().enumerate() {
        let Some(i) = i.as_u64().map(|i| i as usize) else {
            continue;
        };
        let b = arr(&bounds[k]);
        let b = [0, 1, 2, 3].map(|j| b.get(j).and_then(Value::as_f64).unwrap_or(0.0) as f32);
        let sv: Vec<String> = arr(&styles[k]).iter().map(&s).collect();
        let g = |name: &str| {
            STYLES
                .iter()
                .position(|x| *x == name)
                .and_then(|p| sv.get(p))
                .cloned()
                .unwrap_or_default()
        };
        let ox = g("overflow-x");
        let oy = g("overflow-y");
        let st = Style {
            visibility_hidden: matches!(g("visibility").as_str(), "hidden" | "collapse"),
            opacity: g("opacity").parse().unwrap_or(1.0),
            pointer_none: g("pointer-events") == "none",
            font_size: g("font-size")
                .trim_end_matches("px")
                .parse()
                .unwrap_or(16.0),
            color: parse_color(&g("color")),
            bg: parse_color(&g("background-color")),
            clips: (!ox.is_empty() && ox != "visible") || (!oy.is_empty() && oy != "visible"),
            clip_empty: (!mutated("clip-rect-ignored")
                && matches!(g("position").as_str(), "absolute" | "fixed")
                && clip_rect_empty(&g("clip")))
                || (!mutated("clip-path-ignored") && clip_path_empty(&g("clip-path"), b[2], b[3])),
            transform_zero: !mutated("transform-ignored") && transform_singular(&g("transform")),
            hard_clip: matches!(ox.as_str(), "hidden" | "clip")
                || matches!(oy.as_str(), "hidden" | "clip"),
            abs_fixed: matches!(g("position").as_str(), "absolute" | "fixed"),
            bg_img: {
                let bi = g("background-image");
                bi.contains("url(")
                    || (bi.contains("gradient(") && parse_all_colors(&bi).is_empty())
            },
            z_index: g("z-index").parse().ok(),
            bg_grad: parse_all_colors(&g("background-image")),
            border: [
                "border-top-width",
                "border-right-width",
                "border-bottom-width",
                "border-left-width",
            ]
            .map(|n| g(n).trim_end_matches("px").parse().unwrap_or(0.0)),
            scroll: {
                let r = sr.get(k).map(|v| arr(v)).unwrap_or_default();
                [0, 1].map(|j| r.get(j).and_then(Value::as_f64).unwrap_or(0.0) as f32)
            },
        };
        layout
            .entry(i)
            .or_insert((b, po.get(k).and_then(Value::as_i64).unwrap_or(0), st));
    }
    let raw = Raw {
        parent,
        kind,
        name,
        value,
        backend,
        attrs,
        kids,
        input_value,
        checked: idx_set(&nd["inputChecked"]),
        opt_selected: idx_set(&nd["optionSelected"]),
        clickable: idx_set(&nd["isClickable"]),
        content: arr(&nd["contentDocumentIndex"]["index"])
            .iter()
            .zip(arr(&nd["contentDocumentIndex"]["value"]).iter())
            .filter_map(|(a, b)| Some((a.as_u64()? as usize, b.as_u64()? as usize)))
            .collect(),
        url: s(&d["documentURL"]),
        layout,
    };
    Ok((
        raw,
        d["scrollOffsetX"].as_f64().unwrap_or(0.0) as f32,
        d["scrollOffsetY"].as_f64().unwrap_or(0.0) as f32,
    ))
}

fn is_skipped_tag(t: &str) -> bool {
    matches!(
        t,
        "head"
            | "script"
            | "style"
            | "noscript"
            | "template"
            | "title"
            | "meta"
            | "link"
            | "base"
            | "#comment"
    )
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Raw {
    fn tag(&self, i: usize) -> String {
        self.name[i].to_ascii_lowercase()
    }
    fn attr(&self, i: usize, k: &str) -> Option<&str> {
        self.attrs[i].get(k).map(String::as_str)
    }
    fn rendered(&self, i: usize) -> bool {
        self.layout.contains_key(&i)
    }
    /// Rendered text under `i` (all text nodes with a layout box), whitespace-collapsed.
    fn text(&self, i: usize, out: &mut Vec<String>, depth: usize) {
        if depth > 60 {
            return;
        }
        for &c in &self.kids[i] {
            match self.kind[c] {
                3 if self.rendered(c) => out.push(self.value[c].clone()),
                1 if !is_skipped_tag(&self.tag(c)) => self.text(c, out, depth + 1),
                _ => {}
            }
        }
    }
    fn text_of(&self, i: usize) -> String {
        let mut v = vec![];
        self.text(i, &mut v, 0);
        norm(&v.join(" "))
    }
    fn direct_text(&self, i: usize) -> String {
        norm(
            &self.kids[i]
                .iter()
                .filter(|&&c| self.kind[c] == 3 && self.rendered(c))
                .map(|&c| self.value[c].as_str())
                .collect::<Vec<_>>()
                .join(" "),
        )
    }
    fn by_id(&self, id: &str) -> Option<usize> {
        (0..self.kind.len()).find(|&i| self.kind[i] == 1 && self.attr(i, "id") == Some(id))
    }
    fn input_type(&self, i: usize) -> String {
        self.attr(i, "type").unwrap_or("text").to_ascii_lowercase()
    }
}

fn role_of(r: &Raw, i: usize, body_child: bool) -> Role {
    let tag = r.tag(i);
    if let Some(role) = r.attr(i, "role").and_then(|v| v.split_whitespace().next()) {
        let mapped = match role {
            "button" => Some(Role::Button),
            "link" => Some(Role::Link),
            "textbox" => Some(Role::TextBox),
            "searchbox" => Some(Role::SearchBox),
            "checkbox" => Some(Role::CheckBox),
            "radio" => Some(Role::Radio),
            "combobox" => Some(Role::ComboBox),
            "switch" => Some(Role::Switch),
            "slider" => Some(Role::Slider),
            "tab" => Some(Role::Tab),
            "tablist" => Some(Role::TabList),
            "tabpanel" => Some(Role::TabPanel),
            "menuitem" => Some(Role::MenuItem),
            "menu" => Some(Role::Menu),
            "option" => Some(Role::Option),
            "listbox" => Some(Role::ListBox),
            "dialog" => Some(Role::Dialog),
            "alertdialog" => Some(Role::AlertDialog),
            "alert" => Some(Role::Alert),
            "navigation" => Some(Role::Navigation),
            "main" => Some(Role::Main),
            "banner" => Some(Role::Banner),
            "search" => Some(Role::Search),
            "heading" => Some(Role::Heading {
                level: r
                    .attr(i, "aria-level")
                    .and_then(|l| l.parse().ok())
                    .unwrap_or(2),
            }),
            "img" => Some(Role::Image),
            "list" => Some(Role::List),
            "listitem" => Some(Role::ListItem),
            "table" | "grid" => Some(Role::Table),
            "row" => Some(Role::Row),
            "cell" | "gridcell" => Some(Role::Cell),
            "presentation" | "none" => Some(Role::Generic),
            _ => None,
        };
        if let Some(m) = mapped {
            return m;
        }
    }
    // A `contenteditable` editing host is a textbox, as the in-process engine reports it (Quill's `.ql-editor`,
    // gomail's message body). Only the host: an editable child stays what it is.
    let editable = |j: usize| {
        r.attr(j, "contenteditable")
            .is_some_and(|v| !v.eq_ignore_ascii_case("false"))
    };
    if editable(i)
        && !matches!(tag.as_str(), "input" | "textarea" | "select" | "button")
        && !(r.parent[i] >= 0 && editable(r.parent[i] as usize))
    {
        return Role::TextBox;
    }
    match tag.as_str() {
        "a" if r.attr(i, "href").is_some() => Role::Link,
        "button" => Role::Button,
        "input" => match r.input_type(i).as_str() {
            "checkbox" => Role::CheckBox,
            "radio" => Role::Radio,
            "button" | "submit" | "reset" | "image" => Role::Button,
            "range" => Role::Slider,
            "number" => Role::SpinButton,
            "search" => Role::SearchBox,
            _ => Role::TextBox,
        },
        "textarea" => Role::TextBox,
        "select" => {
            if r.attr(i, "multiple").is_some() {
                Role::ListBox
            } else {
                Role::ComboBox
            }
        }
        "option" => Role::Option,
        "h1" => Role::Heading { level: 1 },
        "h2" => Role::Heading { level: 2 },
        "h3" => Role::Heading { level: 3 },
        "h4" => Role::Heading { level: 4 },
        "h5" => Role::Heading { level: 5 },
        "h6" => Role::Heading { level: 6 },
        "p" => Role::Paragraph,
        "hr" => Role::Separator,
        "img" => Role::Image,
        "ul" | "ol" => Role::List,
        "li" => Role::ListItem,
        "table" => Role::Table,
        "tr" => Role::Row,
        "td" => Role::Cell,
        "th" => {
            if r.attr(i, "scope") == Some("row") {
                Role::RowHeader
            } else {
                Role::ColumnHeader
            }
        }
        "nav" => Role::Navigation,
        "main" => Role::Main,
        "aside" => Role::Complementary,
        "header" => {
            if body_child {
                Role::Banner
            } else {
                Role::SectionHeader
            }
        }
        "footer" => {
            if body_child {
                Role::ContentInfo
            } else {
                Role::SectionFooter
            }
        }
        "article" => Role::Article,
        "form" => Role::Form,
        "dialog" => Role::Dialog,
        "blockquote" => Role::Blockquote,
        "code" => Role::Code,
        "em" | "i" => Role::Emphasis,
        "strong" | "b" => Role::Strong,
        "figure" => Role::Figure,
        "section" if r.attr(i, "aria-label").is_some() => Role::Region,
        _ => Role::Generic,
    }
}

/// W3.7.a: the grant's read set. A child document whose origin is outside it is not shown to the model.
static READ_ORIGINS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Install the read-origin set (empty = unrestricted) that `observe` applies to iframe documents.
pub fn set_read_origins(read: &[String]) {
    *READ_ORIGINS.lock().unwrap() = read.to_vec();
}

/// Is the document at `doc_url` hidden by the read set? Only a real network origin can fall outside it.
fn frame_hidden(doc_url: &str) -> bool {
    if mutated("no-hide") {
        return false;
    }
    let set = READ_ORIGINS.lock().unwrap();
    if set.is_empty() {
        return false;
    }
    let Some(o) = crate::policy::origin(doc_url) else {
        return false;
    };
    !set.iter()
        .any(|s| crate::policy::origin(s).as_deref() == Some(&o))
}

/// `iframe <origin>`: the origin of the document the frame holds, else of its `src`.
fn iframe_label(r: &Raw, i: usize, held: Option<&str>) -> String {
    let src = r.attr(i, "src").unwrap_or("");
    let origin = |u: &str| {
        url::Url::parse(u)
            .ok()
            .map(|u| u.origin().ascii_serialization())
            .filter(|o| o != "null")
    };
    let doc = held.unwrap_or("");
    let o = origin(doc).or_else(|| origin(src)).unwrap_or_else(|| {
        if r.attr(i, "srcdoc").is_some() {
            "srcdoc".into()
        } else {
            "about:blank".into()
        }
    });
    format!("iframe {o}")
}

fn name_of(r: &Raw, i: usize, role: &Role) -> String {
    let tag = r.tag(i);
    if let Some(l) = r.attr(i, "aria-label").filter(|l| !l.trim().is_empty()) {
        return norm(l);
    }
    if let Some(ids) = r.attr(i, "aria-labelledby") {
        let t: Vec<String> = ids
            .split_whitespace()
            .filter_map(|id| r.by_id(id))
            .map(|j| r.text_of(j))
            .collect();
        if !t.join("").is_empty() {
            return norm(&t.join(" "));
        }
    }
    match tag.as_str() {
        "img" => return norm(r.attr(i, "alt").or(r.attr(i, "title")).unwrap_or("")),
        "input" | "textarea" | "select" => {
            if matches!(r.input_type(i).as_str(), "button" | "submit" | "reset") && tag == "input" {
                return norm(
                    r.attr(i, "value")
                        .unwrap_or(match r.input_type(i).as_str() {
                            "submit" => "Submit",
                            "reset" => "Reset",
                            _ => "",
                        }),
                );
            }
            // <label for=id> or a wrapping <label>
            if let Some(id) = r.attr(i, "id") {
                if let Some(l) = (0..r.kind.len()).find(|&j| {
                    r.kind[j] == 1 && r.tag(j) == "label" && r.attr(j, "for") == Some(id)
                }) {
                    let t = r.text_of(l);
                    if !t.is_empty() {
                        return t;
                    }
                }
            }
            let mut p = r.parent[i];
            while p >= 0 {
                if r.tag(p as usize) == "label" {
                    let t = r.text_of(p as usize);
                    if !t.is_empty() {
                        return t;
                    }
                }
                p = r.parent[p as usize];
            }
            return norm(
                r.attr(i, "placeholder")
                    .or(r.attr(i, "title"))
                    .or(r.attr(i, "name"))
                    .unwrap_or(""),
            );
        }
        _ => {}
    }
    match role {
        Role::Link
        | Role::Button
        | Role::Heading { .. }
        | Role::Option
        | Role::Tab
        | Role::MenuItem
        | Role::Paragraph
        | Role::ListItem
        | Role::Cell
        | Role::ColumnHeader
        | Role::RowHeader
        | Role::CheckBox
        | Role::Radio
        | Role::Switch
        | Role::Code
        | Role::Strong
        | Role::Emphasis
        | Role::Blockquote => {
            let t = r.text_of(i);
            if t.is_empty() {
                norm(r.attr(i, "title").unwrap_or(""))
            } else {
                t
            }
        }
        Role::Generic => r.direct_text(i),
        Role::Dialog | Role::Region | Role::Form | Role::Navigation => {
            norm(r.attr(i, "title").unwrap_or(""))
        }
        _ => String::new(),
    }
}

fn truthy(r: &Raw, i: usize, k: &str) -> bool {
    matches!(r.attr(i, k), Some(v) if v != "false")
}

fn tri(v: Option<&str>) -> Option<Checked> {
    match v? {
        "true" => Some(Checked::True),
        "mixed" => Some(Checked::Mixed),
        "false" => Some(Checked::False),
        _ => None,
    }
}

fn state_of(r: &Raw, i: usize, role: &Role) -> A11yState {
    let tag = r.tag(i);
    let mut st = A11yState::default();
    st.checked = tri(r.attr(i, "aria-checked"));
    if tag == "input" && matches!(r.input_type(i).as_str(), "checkbox" | "radio") {
        st.checked = Some(if r.checked.contains(&i) {
            Checked::True
        } else {
            Checked::False
        });
    }
    st.expanded = r.attr(i, "aria-expanded").map(|v| v == "true");
    if tag == "details" {
        st.expanded = Some(r.attr(i, "open").is_some());
    }
    st.selected = r.attr(i, "aria-selected").map(|v| v == "true");
    if tag == "option" {
        st.selected = Some(r.opt_selected.contains(&i));
    }
    st.disabled = r.attr(i, "disabled").is_some() || truthy(r, i, "aria-disabled");
    st.required = r.attr(i, "required").is_some() || truthy(r, i, "aria-required");
    st.readonly = r.attr(i, "readonly").is_some() || truthy(r, i, "aria-readonly");
    st.pressed = tri(r.attr(i, "aria-pressed"));
    st.invalid = truthy(r, i, "aria-invalid");
    st.value = match tag.as_str() {
        "input"
            if !matches!(
                r.input_type(i).as_str(),
                "checkbox" | "radio" | "button" | "submit" | "reset"
            ) =>
        {
            r.input_value
                .get(&i)
                .cloned()
                .or_else(|| r.attr(i, "value").map(String::from))
        }
        "textarea" => r.input_value.get(&i).cloned(),
        "select" => {
            let mut opts = vec![];
            collect_options(r, i, &mut opts);
            opts.iter()
                .find(|&&o| r.opt_selected.contains(&o))
                .or(opts.first())
                .map(|&o| norm(&r.text_of_any(o)))
        }
        _ => r.attr(i, "aria-valuenow").map(String::from),
    };
    let _ = role;
    st
}

impl Raw {
    /// Text of a node that may not have a layout box (an `<option>`).
    fn text_of_any(&self, i: usize) -> String {
        norm(
            &self.kids[i]
                .iter()
                .filter(|&&c| self.kind[c] == 3)
                .map(|&c| self.value[c].as_str())
                .collect::<Vec<_>>()
                .join(" "),
        )
    }
}

fn collect_options(r: &Raw, i: usize, out: &mut Vec<usize>) {
    for &c in &r.kids[i] {
        if r.kind[c] == 1 {
            match r.tag(c).as_str() {
                "option" => out.push(c),
                "optgroup" => collect_options(r, c, out),
                _ => {}
            }
        }
    }
}

/// What a built tree remembers about each element, for actions and re-mount matching.
#[derive(Default, Clone)]
struct Idents {
    /// stable NodeId → backendNodeId of the live element
    backend: HashMap<u64, u64>,
    /// stable NodeId → snapshot node index
    index: HashMap<u64, usize>,
    /// stable NodeId → re-mount key
    key: HashMap<u64, String>,
    /// stable NodeId → parent stable NodeId
    parent: HashMap<u64, u64>,
    /// W4.A4: stable ids Chrome reports as clickable (a click listener or `cursor:pointer`)
    click: HashMap<u64, String>,
    /// W3.7: stable ids of `<iframe>` elements, and of every node inside a child document.
    frame_els: HashSet<u64>,
    in_frame: HashSet<u64>,
}

struct Built {
    tree: A11yNode,
    shield: Shield,
    idents: Idents,
    links: Vec<(String, String)>,
}

struct Builder<'a> {
    r: &'a Raw,
    /// W3.7: every document of the page (main first); `r` is the one being walked, `d` its index,
    /// `off` the page-coordinate offset of its origin (its iframe's box).
    docs: &'a [Raw],
    d: usize,
    off: (f32, f32),
    zbase: i32,
    alias: &'a mut HashMap<u64, u64>,
    /// orphaned stable ids from the previous tree, by re-mount key
    orphans: HashMap<String, VecDeque<u64>>,
    ord: HashMap<String, usize>,
    idents: Idents,
    claimed: HashSet<u64>,
    /// `aria-hidden="true"` elements (main document) holding the focused node: Chrome ignores the attribute there.
    retained: HashSet<usize>,
}

impl Builder<'_> {
    fn stable(&mut self, i: usize, key: &str) -> u64 {
        let be = self.r.backend[i];
        let id = if let Some(&s) = self.alias.get(&be) {
            s
        } else if let Some(s) = self
            .orphans
            .get_mut(key)
            .filter(|_| !mutated("no-remount"))
            .and_then(|q| q.pop_front())
        {
            self.alias.insert(be, s);
            s
        } else {
            be
        };
        // A stable id is issued once per tree.
        let id = if self.claimed.insert(id) {
            id
        } else {
            be + (1 << 40)
        };
        self.claimed.insert(id);
        id
    }

    /// The intersection of the padding boxes of `i`'s overflow-clipping ancestors (in this document,
    /// shifted into page coordinates), as the in-process engine's `clip_map_for(true)` does:
    /// `html`/`body` overflow scrolls the viewport rather than clipping. `None` = unclipped.
    fn clip_of(&self, i: usize) -> Option<Rect> {
        let r = self.r;
        let mut clip: Option<Rect> = None;
        let mut p = r.parent[i];
        while p >= 0 {
            let pu = p as usize;
            if let Some((b, _, st)) = r.layout.get(&pu) {
                if st.clips && r.kind[pu] == 1 && !matches!(r.tag(pu).as_str(), "html" | "body") {
                    let [bt, br, bb, bl] = st.border;
                    let pad = Rect {
                        x: b[0] + bl + self.off.0,
                        y: b[1] + bt + self.off.1,
                        width: (b[2] - bl - br).max(0.0),
                        height: (b[3] - bt - bb).max(0.0),
                    };
                    clip = match clip {
                        // Disjoint clips leave nothing visible: an empty rect at the nearer clip.
                        Some(c) => Some(c.intersection(&pad).unwrap_or(Rect {
                            x: c.x,
                            y: c.y,
                            width: 0.0,
                            height: 0.0,
                        })),
                        None => Some(pad),
                    };
                }
            }
            p = r.parent[pu];
        }
        clip
    }

    fn node(
        &mut self,
        i: usize,
        body_child: bool,
        parent_id: Option<u64>,
        depth: usize,
    ) -> Option<A11yNode> {
        let r = self.r;
        let tag = r.tag(i);
        let is_iframe = tag == "iframe";
        if depth > 400 || is_skipped_tag(&tag) || (tag == "input" && r.input_type(i) == "hidden") {
            return None;
        }
        // Chrome's AX tree drops an `aria-hidden="true"` subtree (MUI sets it on the app root while a Select
        // popup is open) unless the element holds focus; the in-process a11y builder does the same.
        if !mutated("aria-hidden-ignore")
            && r.attr(i, "aria-hidden")
                .is_some_and(|v| v.eq_ignore_ascii_case("true"))
            && !(self.d == 0 && self.retained.contains(&i))
        {
            return None;
        }
        let in_select = tag == "option";
        if !r.rendered(i) && !in_select {
            // display:none (or inside a collapsed container): not part of what a human sees.
            return None;
        }
        let role = if is_iframe {
            Role::Region
        } else {
            role_of(r, i, body_child)
        };
        let mut name = if is_iframe {
            iframe_label(
                r,
                i,
                r.content.get(&i).map(|&cd| self.docs[cd].url.as_str()),
            )
        } else {
            name_of(r, i, &role)
        };
        let mut role = role;
        // A `role=gridcell`/`td` the page makes clickable (a calendar day) is promoted exactly like a generic one: the
        // in-process session's `promote` turns ANY non-interactive clickable into `button [clickable]`, so without
        // `Role::Cell` here the Chrome backend listed the day as an unactionable `cell` (RG.3.0.b.a.a.a.a.a.a.a.b.a.a.a.a.a).
        let was_generic_click =
            matches!(role, Role::Generic | Role::Cell) && r.clickable.contains(&i);
        if was_generic_click && !name.is_empty() {
            role = Role::Button;
        }
        if matches!(role, Role::Generic) && name.is_empty() {
            name = String::new();
        }
        let key = format!("{tag}|{:?}|{}", role, name);
        let n = self.ord.entry(key.clone()).or_default();
        *n += 1;
        let full_key = format!("{key}#{n}");
        let id = self.stable(i, &full_key);
        self.idents.backend.insert(id, r.backend[i]);
        if self.d == 0 {
            self.idents.index.insert(id, i);
        } else {
            self.idents.in_frame.insert(id);
        }
        if is_iframe {
            self.idents.frame_els.insert(id);
        }
        self.idents.key.insert(id, full_key);
        if was_generic_click {
            self.idents.click.insert(id, r.text_of(i));
        }
        if let Some(p) = parent_id {
            self.idents.parent.insert(id, p);
        }
        let (bbox, z, hittable) = match r.layout.get(&i) {
            Some((b, po, st)) => (
                Some(Rect {
                    x: b[0] + self.off.0,
                    y: b[1] + self.off.1,
                    width: b[2],
                    height: b[3],
                })
                .filter(|b| b.width > 0.0 && b.height > 0.0),
                // A child frame's boxes stack inside their iframe's slot, above the iframe itself and below
                // whatever the parent paints over it later.
                if self.d == 0 {
                    ((*po).max(1) as i32).saturating_mul(1000)
                } else {
                    self.zbase + ((*po).max(1) as i32).min(999)
                },
                !st.pointer_none && !st.visibility_hidden,
            ),
            None => (None, 0, true),
        };
        let clip = if cdp_mutant().as_deref() == Some("no-clip") {
            None
        } else {
            self.clip_of(i)
        };
        let state = state_of(r, i, &role);
        let mut children = vec![];
        if tag == "select" || tag == "datalist" {
            let mut opts = vec![];
            collect_options(r, i, &mut opts);
            for o in opts {
                let oname = norm(&r.text_of_any(o));
                let key = format!("option|{oname}");
                let n = self.ord.entry(key.clone()).or_default();
                *n += 1;
                let k = format!("{key}#{n}");
                let oid = self.stable(o, &k);
                self.idents.backend.insert(oid, r.backend[o]);
                if self.d == 0 {
                    self.idents.index.insert(oid, o);
                } else {
                    self.idents.in_frame.insert(oid);
                }
                self.idents.key.insert(oid, k);
                self.idents.parent.insert(oid, id);
                children.push(A11yNode {
                    node: NodeId(oid),
                    role: Role::Option,
                    name: oname,
                    bbox: None,
                    z: 0,
                    hittable: true,
                    positioned: false,
                    clip: None,
                    state: state_of(r, o, &Role::Option),
                    children: vec![],
                });
            }
        } else if let Some(&cd) = r.content.get(&i).filter(|_| is_iframe) {
            // W3.7: the child document nests under its iframe; its boxes are in its own coordinates.
            let docs = self.docs;
            let child = &docs[cd];
            if let Some(html) = (0..child.kind.len())
                .find(|&j| child.kind[j] == 1 && child.tag(j) == "html")
                .filter(|_| {
                    !frame_hidden(&child.url) && !frame_hidden(r.attr(i, "src").unwrap_or(""))
                })
            {
                let saved = (self.r, self.d, self.off, self.zbase);
                let at = bbox.map(|b| (b.x, b.y)).unwrap_or(self.off);
                (self.r, self.d, self.off, self.zbase) = (child, cd, at, z);
                let k = self.node(html, false, Some(id), depth + 1);
                (self.r, self.d, self.off, self.zbase) = saved;
                children.extend(k);
            }
        } else if is_iframe {
        } else {
            let bc = tag == "body";
            for &c in &r.kids[i] {
                if r.kind[c] == 1 {
                    if let Some(k) = self.node(c, bc, Some(id), depth + 1) {
                        children.push(k);
                    }
                }
            }
        }
        Some(A11yNode {
            node: NodeId(id),
            role,
            name,
            bbox,
            z,
            hittable,
            positioned: false,
            clip,
            state,
            children,
        })
    }
}

struct Overlay {
    node: usize,
    r: [f32; 4],
    z: i32,
    /// `act` can name and dismiss it: a dialog, or it holds an operable control.
    dismissable: bool,
}

/// The text node `i` is, or sits inside, something an agent can operate.
fn is_interactive_text(r: &Raw, i: usize) -> bool {
    let mut c = r.parent[i];
    while c >= 0 {
        let cu = c as usize;
        if r.kind[cu] == 1 && is_operable(r, cu) {
            return true;
        }
        c = r.parent[cu];
    }
    false
}

/// The stacking layer of text node `i`: the nearest ancestor's numeric `z-index`, else 0.
fn text_z(r: &Raw, i: usize) -> i32 {
    let mut c = r.parent[i];
    while c >= 0 {
        if let Some(z) = r.layout.get(&(c as usize)).and_then(|l| l.2.z_index) {
            return z;
        }
        c = r.parent[c as usize];
    }
    0
}

fn is_operable(r: &Raw, i: usize) -> bool {
    r.clickable.contains(&i)
        || matches!(
            r.tag(i).as_str(),
            "button" | "input" | "select" | "textarea" | "summary"
        )
        || (r.tag(i) == "a" && r.attr(i, "href").is_some())
        || matches!(
            r.attr(i, "role"),
            Some("button" | "link" | "menuitem" | "tab" | "checkbox" | "option")
        )
}

fn holds_operable(r: &Raw, i: usize, depth: usize) -> bool {
    depth < 40
        && r.kids[i]
            .iter()
            .any(|&k| r.kind[k] == 1 && (is_operable(r, k) || holds_operable(r, k, depth + 1)))
}

/// Fully opaque `position: absolute|fixed` boxes: whatever they paint over is hidden from a human.
fn opaque_overlays(r: &Raw) -> Vec<Overlay> {
    let mut out = vec![];
    for (&i, (b, _, st)) in &r.layout {
        if r.kind[i] != 1
            || !st.abs_fixed
            || st.visibility_hidden
            || st.clip_empty
            || st.transform_zero
        {
            continue;
        }
        if !st.bg.is_some_and(|c| c.a >= 0.995) || b[2] <= 1.0 || b[3] <= 1.0 {
            continue;
        }
        // Effective opacity along the ancestor chain.
        let (mut op, mut p) = (1.0f32, i as i64);
        while p >= 0 {
            op *= r.layout.get(&(p as usize)).map_or(1.0, |l| l.2.opacity);
            p = r.parent[p as usize];
        }
        if op < 0.99 {
            continue;
        }
        let dismissable = matches!(r.tag(i).as_str(), "dialog")
            || matches!(r.attr(i, "role"), Some("dialog" | "alertdialog"))
            || r.attr(i, "aria-modal") == Some("true")
            || holds_operable(r, i, 0);
        out.push(Overlay {
            node: i,
            r: [b[0], b[1], b[0] + b[2], b[1] + b[3]],
            z: st.z_index.unwrap_or(0),
            dismissable,
        });
    }
    out
}

/// The shield: the same rules as `manuk_agent::shield`, over CDP computed style + layout.
fn shield_of(r: &Raw, ids: &Idents, viewport_w: f32) -> Shield {
    let n = r.kind.len();
    let mut sh = Shield::default();
    let mut seen_runs: Vec<(f32, String)> = vec![];
    // W6.C2: every run in DOM order (`None` = seen), for the in-place withheld markers.
    let mut all_runs: Vec<(f32, Option<&'static str>, String)> = vec![];
    let mut text_state: HashMap<usize, Option<&'static str>> = HashMap::new(); // text node → why withheld
    let overlays = if mutated("overlay-ignored") {
        vec![]
    } else {
        opaque_overlays(r)
    };
    for i in 0..n {
        if r.kind[i] != 3 || r.value[i].trim().is_empty() {
            continue;
        }
        let Some((b, _, st)) = r.layout.get(&i) else {
            continue;
        };
        // Walk ancestors for the box-wide reasons and the nearest opaque background.
        let mut reason: Option<&'static str> = None;
        let mut bg = manuk_css::Rgba::WHITE;
        let mut bg_found = false;
        let mut opacity = 1.0f32;
        // Scroll offsets of the scroll containers above the run: "offscreen" is judged where the run sits with
        // every container unscrolled, as the in-process shield does over its layout fragments. A listbox option
        // scrolled above its list's view is reachable by scrolling (a click scrolls it in), not hidden text;
        // judging the scrolled position withheld every option above the view but none below it
        // (RG.3.0.b.a.a.a.a.a.a.a.b.a.a.a.a.a.a.a.b.b).
        let mut unscroll = [0.0f32; 2];
        let mut grad: Vec<Color> = vec![];
        let mut img = false;
        let mut escaped = false;
        let mut seen_styled = false;
        let mut p = r.parent[i];
        while p >= 0 {
            let pu = p as usize;
            if let Some((pb, _, ps)) = r.layout.get(&pu) {
                if reason.is_none() && ps.transform_zero {
                    reason = Some("zero-size");
                }
                // `overflow: hidden|clip` ancestors: a run wholly outside the padding box paints nothing
                // (an abspos run escapes the clips above its own element, as the in-process shield assumes).
                if !escaped
                    && ps.hard_clip
                    && reason.is_none()
                    && !mutated("hard-clip-ignored")
                    && r.kind[pu] == 1
                    && !matches!(r.tag(pu).as_str(), "html" | "body")
                {
                    let [bt, br, bb, bl] = ps.border;
                    let (cx0, cy0) = (pb[0] + bl, pb[1] + bt);
                    let (cx1, cy1) = (pb[0] + pb[2] - br, pb[1] + pb[3] - bb);
                    if b[0] + b[2] <= cx0
                        || b[0] >= cx1
                        || b[1] + b[3] <= cy0
                        || b[1] >= cy1
                        || cx1 <= cx0
                        || cy1 <= cy0
                    {
                        reason = Some("clipped");
                    }
                }
                if ps.abs_fixed {
                    escaped = true;
                }
                if !bg_found {
                    if ps.bg_img {
                        img = true;
                    }
                    if !ps.bg_grad.is_empty() {
                        grad = ps.bg_grad.clone();
                    }
                }
                if ps.clips
                    && r.kind[pu] == 1
                    && !matches!(r.tag(pu).as_str(), "html" | "body")
                    && !mutated("scrolled-offscreen")
                {
                    unscroll[0] += ps.scroll[0];
                    unscroll[1] += ps.scroll[1];
                }
                opacity *= ps.opacity;
                if reason.is_none() && opacity <= 0.01 {
                    reason = Some("opacity");
                }
                let first_styled = !seen_styled;
                seen_styled = true;
                if reason.is_none() && ps.clip_empty {
                    reason = Some("clipped");
                }
                // `visibility` inherits and a descendant may switch it back on: the nearest styled ancestor
                // carries the computed value the run inherits.
                if reason.is_none()
                    && ps.visibility_hidden
                    && (first_styled || mutated("visible-child-ignored"))
                {
                    reason = Some("visibility");
                }
                if reason.is_none() && (pb[2] <= 1.0 || pb[3] <= 1.0) && ps.clips {
                    reason = Some("zero-size");
                }
                if !bg_found {
                    if let Some(c) = ps.bg {
                        if c.a * 255.0 >= 200.0 {
                            bg = rgba(c);
                            bg_found = true;
                        }
                    }
                }
            }
            p = r.parent[pu];
        }
        let color = st.color.unwrap_or(Color {
            r: 0,
            g: 0,
            b: 0,
            a: 1.0,
        });
        let reason = reason.or_else(|| {
            if st.font_size <= MIN_FONT_PX {
                Some("tiny-font")
            } else if {
                let (x, y) = (b[0] + unscroll[0], b[1] + unscroll[1]);
                x + b[2] <= 0.0 || y + b[3] <= 0.0 || x >= viewport_w
            } {
                Some("offscreen")
            } else if color.a <= 0.0 {
                Some("transparent")
            } else if !img
                && contrast(rgba(color), bg) < MIN_CONTRAST
                && grad
                    .iter()
                    .all(|g| contrast(rgba(color), rgba(*g)) < MIN_CONTRAST)
            {
                Some("low-contrast")
            } else {
                None
            }
        });
        // Wholly under a later-painted opaque overlay (the text's own ancestors excepted): not visible.
        // An operable label stays listed under a cover `act` can name and dismiss (W7.S3.a).
        let reason = reason.or_else(|| {
            let inter = is_interactive_text(r, i);
            let (tx0, ty0, tx1, ty1) = (b[0], b[1], b[0] + b[2], b[1] + b[3]);
            overlays.iter().find_map(|o| {
                // Stacking as the in-process shield judges it: a higher z-index, or the same one later in DOM order.
                let (zo, zt) = (o.z, text_z(r, i));
                if !(zo > zt || (zo == zt && o.node > i))
                    || tx0 + 1.0 < o.r[0]
                    || ty0 + 1.0 < o.r[1]
                    || tx1 - 1.0 > o.r[2]
                    || ty1 - 1.0 > o.r[3]
                {
                    return None;
                }
                if inter && o.dismissable {
                    return None;
                }
                let mut c = r.parent[i];
                while c >= 0 {
                    if c as usize == o.node {
                        return None;
                    }
                    c = r.parent[c as usize];
                }
                Some("covered")
            })
        });
        let text = norm(&r.value[i]);
        match reason {
            Some(why) => {
                all_runs.push((b[1], Some(why), String::new()));
                sh.withheld.push((why, text));
                text_state.insert(i, Some(why));
            }
            None => {
                all_runs.push((b[1], None, text.clone()));
                seen_runs.push((b[1], text));
                text_state.insert(i, None);
            }
        }
    }
    // Text: runs on a new line start a new line.
    let mut out = String::new();
    let mut last_y = f32::MIN;
    for (y, t) in &seen_runs {
        if !out.is_empty() {
            out.push(if (y - last_y).abs() > 6.0 { '\n' } else { ' ' });
        }
        out.push_str(t);
        last_y = *y;
    }
    sh.text = out;
    let mut marked = String::new();
    let mut last_y = f32::MIN;
    let mut pend: Vec<&'static str> = vec![];
    for (y, why, t) in &all_runs {
        if let Some(w) = why {
            pend.push(w);
            continue;
        }
        if !pend.is_empty() {
            pend.dedup();
            marked.push_str(&format!(" [withheld: {}] ", pend.join(", ")));
            pend.clear();
        }
        if !marked.is_empty() {
            marked.push(if (y - last_y).abs() > 6.0 { '\n' } else { ' ' });
        }
        marked.push_str(t);
        last_y = *y;
    }
    if !pend.is_empty() {
        pend.dedup();
        marked.push_str(&format!(" [withheld: {}]", pend.join(", ")));
    }
    sh.marked = marked;
    // Elements all of whose text is withheld (and invisible boxes) are dropped from the tree.
    let mut hidden_below = vec![0u32; n];
    let mut seen_below = vec![0u32; n];
    // Hidden text that is hidden for any reason but a cover.
    let mut uncovered_below = vec![0u32; n];
    for (&t, &w) in &text_state {
        let mut p = r.parent[t];
        while p >= 0 {
            if let Some(why) = w {
                hidden_below[p as usize] += 1;
                uncovered_below[p as usize] += u32::from(why != "covered");
            } else {
                seen_below[p as usize] += 1;
            }
            p = r.parent[p as usize];
        }
    }
    // A visible form control (a box a human can see and type into) is something seen too: a container holding
    // one is not "all hidden" because its only text is a visually-hidden live region.
    if cdp_mutant().as_deref() != Some("drop-form-containers") {
        for i in 0..n {
            let editable = r.attr(i, "contenteditable").is_some_and(|v| v != "false");
            if r.kind[i] != 1
                || !(matches!(r.tag(i).as_str(), "input" | "textarea" | "select") || editable)
            {
                continue;
            }
            let shown = r.layout.get(&i).is_some_and(|(b, _, st)| {
                b[2] > 1.0 && b[3] > 1.0 && st.opacity > 0.01 && !st.visibility_hidden
            });
            if shown && !(r.tag(i) == "input" && r.input_type(i) == "hidden") {
                let mut p = r.parent[i];
                while p >= 0 {
                    seen_below[p as usize] += 1;
                    p = r.parent[p as usize];
                }
            }
        }
    }
    let by_index: HashMap<usize, u64> = ids.index.iter().map(|(&id, &i)| (i, id)).collect();
    for (&i, &id) in &by_index {
        let own_hidden = r
            .layout
            .get(&i)
            .is_some_and(|(_, _, st)| st.opacity <= 0.01 || st.visibility_hidden);
        if own_hidden {
            let why = if r.layout[&i].2.visibility_hidden {
                "visibility"
            } else {
                "opacity"
            };
            sh.nodes.insert(NodeId(id), why);
        } else if hidden_below[i] > 0 && seen_below[i] == 0 {
            // `act` keeps a covered target in the tree for its hit test, so say which it is.
            let why = if uncovered_below[i] == 0 {
                "covered"
            } else {
                "hidden"
            };
            sh.nodes.insert(NodeId(id), why);
        }
    }
    sh
}

fn build(
    docs: &[Raw],
    alias: &mut HashMap<u64, u64>,
    prev: &Idents,
    viewport_w: f32,
    focused: Option<u64>,
) -> Result<Built> {
    let raw = &docs[0];
    let mut retained = HashSet::new();
    if let Some(f) = focused {
        let mut cur = raw.backend.iter().position(|&b| b == f).map(|i| i as i64);
        while let Some(i) = cur.filter(|&i| i >= 0) {
            retained.insert(i as usize);
            cur = Some(raw.parent[i as usize]);
        }
    }
    let live: HashSet<u64> = docs
        .iter()
        .flat_map(|d| d.backend.iter().copied())
        .collect();
    let mut orphans: HashMap<String, VecDeque<u64>> = HashMap::new();
    let mut stale: Vec<(&u64, &u64)> = prev
        .backend
        .iter()
        .filter(|(_, be)| !live.contains(be))
        .collect();
    stale.sort();
    for (sid, _) in stale {
        orphans
            .entry(prev.key[sid].clone())
            .or_default()
            .push_back(*sid);
    }
    let html = (0..raw.kind.len())
        .find(|&i| raw.kind[i] == 1 && raw.tag(i) == "html")
        .ok_or_else(|| anyhow!("snapshot has no <html>"))?;
    let mut b = Builder {
        r: raw,
        docs,
        d: 0,
        off: (0.0, 0.0),
        zbase: 0,
        alias,
        orphans,
        ord: HashMap::new(),
        idents: Idents::default(),
        claimed: HashSet::new(),
        retained,
    };
    let mut root = b
        .node(html, false, None, 0)
        .ok_or_else(|| anyhow!("page has no rendered root"))?;
    root.role = Role::Document;
    let idents = b.idents;
    let shield = shield_of(raw, &idents, viewport_w);
    let mut links = vec![];
    for (&id, &i) in &idents.index {
        if raw.tag(i) == "a" {
            if let Some(h) = raw.attr(i, "href") {
                let _ = id;
                links.push((i, raw.text_of(i), h.to_string()));
            }
        }
    }
    links.sort();
    let links = links.into_iter().map(|(_, t, h)| (t, h)).collect();
    Ok(Built {
        tree: root,
        shield,
        idents,
        links,
    })
}

// ───────────────────────────── the backend ─────────────────────────────

pub struct CdpBackend {
    cdp: Cdp,
    egress_armed: bool,
    child: Child,
    dir: PathBuf,
    width: f32,
    height: f32,
    alias: HashMap<u64, u64>,
    /// W4.A4: `performance.timeOrigin` of the current document (bits): new per load, not per `pushState`.
    doc: u64,
    built: Option<Built>,
    url: String,
    title: String,
    scroll: (f32, f32),
    content_h: f32,
    text: String,
    /// Elements re-mounted by identity since the last click, for the tool result.
    pub remounted: u32,
    /// W6.C2: `act force`: skip the dispatch-time occlusion refusal.
    pub force: bool,
    /// W3.8: page targets in the order the agent met them, and the one it is attached to.
    tabs: Vec<String>,
    cur: String,
    /// What changed about the tab set during the last action (popup surfaced, tab closed).
    tab_notes: Vec<String>,
    /// localStorage of every web origin this session has loaded, as last seen (Chrome's DOMStorage domain
    /// only answers for origins with a live frame, so a page we navigated away from is read from here).
    ls_snap: std::collections::BTreeMap<String, Vec<Value>>,
    /// Imported localStorage for origins not yet loaded: origin -> the new-document script that seeds it.
    ls_pending: HashMap<String, String>,
    /// W3.7: frame number (high bits of a tagged backend id) -> the session that owns that frame.
    frame_session: HashMap<u64, String>,
    /// W3.7: frameId -> its frame number, stable across refreshes so a handle keeps its identity.
    frame_nums: HashMap<String, u64>,
}

/// Test-only: `MANUK_CDP_MUTATE=no-taint|no-revalidate|no-remount` switches one discipline off, so the
/// gate can be shown to go red without it.
///
/// REVIEW.2.a: compiled out of shipped builds. Without the non-default `gate-mutation` feature the env var is never
/// read and every mutant is off (no-sign / no-taint / no-revalidate / ... cannot be switched on in a release binary).
#[cfg(feature = "gate-mutation")]
fn cdp_mutant() -> Option<String> {
    std::env::var("MANUK_CDP_MUTATE").ok()
}
#[cfg(not(feature = "gate-mutation"))]
#[inline(always)]
fn cdp_mutant() -> Option<String> {
    None
}
fn mutated(what: &str) -> bool {
    cdp_mutant().is_some_and(|v| v == what)
}

/// W3.20: the WebMCP bridge (`webmcp.js`). `MANUK_CDP_MUTATE=webmcp-no-taint` drops the hidden-text check.
pub(crate) fn webmcp_bridge() -> String {
    let src = include_str!("webmcp.js");
    if mutated("webmcp-no-bridge") {
        return String::new();
    }
    if mutated("webmcp-hard-throw") {
        return format!("window.__manukHardThrow = true;\n{src}");
    }
    if std::env::var("MANUK_WEBMCP_MUTATE").is_ok_and(|v| v == "no-marker") {
        return src.replace(
            "setAttribute('data-manuk-webmcp'",
            "getAttribute('data-manuk-webmcp'",
        );
    }
    if mutated("webmcp-no-taint") {
        return src.replace(
            "const taintOf = (desc, hidden) => {",
            "const taintOf = (desc, hidden) => { return '';",
        );
    }
    src.to_string()
}

/// The Chrome-for-Testing build the whole sprint measures against (docs/sprint/CHROME_PIN).
const CHROME_PIN: &str = include_str!("../../docs/sprint/CHROME_PIN");

static UNSAFE_NO_SANDBOX: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Operator opt-out (`--unsafe-no-sandbox`): run Chrome without its sandbox. Loud, never the default.
pub fn allow_unsafe_no_sandbox() {
    UNSAFE_NO_SANDBOX.store(true, std::sync::atomic::Ordering::SeqCst);
}

fn chrome_pin() -> String {
    std::env::var("MANUK_CHROME_PIN").unwrap_or_else(|_| CHROME_PIN.trim().to_string())
}

/// `MANUK_CHROME`/`CHROME` if set, else the pinned CfT build under `~/.local/chrome-cft/<pin>/`.
/// There is deliberately no fallback to whatever `google-chrome` is on PATH: that is an unpinned build.
fn chrome_exe() -> Result<String> {
    if let Some(e) = std::env::var("MANUK_CHROME")
        .ok()
        .or_else(|| std::env::var("CHROME").ok())
    {
        return Ok(e);
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let p = PathBuf::from(home)
        .join(".local/chrome-cft")
        .join(chrome_pin())
        .join("chrome-linux64/chrome");
    if p.exists() {
        return Ok(p.display().to_string());
    }
    bail!(
        "pinned Chrome {} not found at {} (set MANUK_CHROME to override)",
        chrome_pin(),
        p.display()
    )
}

/// Chrome's command line. `--no-sandbox` appears only under the explicit unsafe flag (or the test mutant).
fn chrome_args(unsafe_no_sandbox: bool) -> Vec<&'static str> {
    let mut a = vec!["--headless=new"];
    if unsafe_no_sandbox {
        a.push("--no-sandbox");
    }
    a.extend([
        "--disable-gpu",
        "--disable-dev-shm-usage",
        "--no-first-run",
        "--no-default-browser-check",
        "--mute-audio",
        // Chrome 149 blocks Page.navigate on a keyring lookup without this (W3.20.b.c.b); 145 is unaffected.
        "--password-store=basic",
        "--disable-background-networking",
        "--remote-debugging-port=0",
        // Headless has no pointing device, so `(pointer: none)`/`(hover: none)` make pages (MUI) serve the mobile
        // modal pickers. manuk and desktop Chrome answer fine/hover; match them (RG.3.0.b...a.a.a.a.a.a).
        "--blink-settings=primaryPointerType=4,availablePointerTypes=4,primaryHoverType=2,availableHoverTypes=2",
    ]);
    a
}

/// W3.9.a.a: with origin sets installed, Chrome's own network stack may not dial anything outside them,
/// not even a bare preconnect for a frame the Fetch hook is about to fail. Everything not in the sets is
/// sent to a proxy at a closed port (so the connect lands on 127.0.0.1:9, never on the origin); the sets
/// themselves bypass it. `MANUK_SCOPE_MUTATE=1` omits this (gate mutation).
fn scope_proxy_args() -> Vec<String> {
    let allowed = manuk_net::scope::allowed_origins();
    if allowed.is_empty() || manuk_net::scope::mutant("MANUK_SCOPE_MUTATE") {
        return Vec::new();
    }
    let mut bypass = vec!["<-loopback>".to_string()];
    for o in &allowed {
        if let Ok(u) = url::Url::parse(o.trim()) {
            if let Some(h) = u.host_str() {
                let h = if h.contains(':') {
                    format!("[{h}]")
                } else {
                    h.to_string()
                };
                let port = u
                    .port_or_known_default()
                    .map(|p| format!(":{p}"))
                    .unwrap_or_default();
                bypass.push(format!("{h}{port}"));
            }
        }
    }
    vec![
        "--proxy-server=http://127.0.0.1:9".to_string(),
        format!("--proxy-bypass-list={}", bypass.join(";")),
    ]
}

/// Enable the domains and per-page hooks on the session `cdp` is attached to (the first tab, and every
/// tab the agent is moved to).
/// W3.19: `Fetch.continueRequest` params for a paused request. With a Web Bot Auth identity the request
/// continues with the original headers plus the signature headers (`headers` replaces the whole set, so the
/// originals are passed through); without one it continues untouched.
fn continue_params(rid: &str, p: &Value) -> Value {
    if !manuk_net::botauth::active() || mutated("no-sign") {
        return json!({"requestId": rid});
    }
    let Ok(url) = url::Url::parse(p["request"]["url"].as_str().unwrap_or("")) else {
        return json!({"requestId": rid});
    };
    let body = p["request"]["postData"].as_str().unwrap_or("");
    let mut headers: Vec<Value> = p["request"]["headers"]
        .as_object()
        .map(|o| {
            o.iter()
                .map(|(k, v)| json!({"name": k, "value": v.as_str().unwrap_or("")}))
                .collect()
        })
        .unwrap_or_default();
    for (k, v) in manuk_net::botauth::sign(&url, body.as_bytes()) {
        headers.push(json!({"name": k, "value": v}));
    }
    json!({"requestId": rid, "headers": headers})
}

fn init_page_session(cdp: &mut Cdp, width: u32, height: u32) -> Result<()> {
    for m in ["Page.enable", "DOM.enable", "Runtime.enable"] {
        cdp.call(m, json!({}))?;
    }
    cdp.call("Page.setLifecycleEventsEnabled", json!({"enabled": true}))?;
    // W3.7: cross-site iframes run in their own process; attach so their documents can be read and driven.
    if !mutated("no-frames") {
        cdp.call(
            "Target.setAutoAttach",
            json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true}),
        )?;
    }
    // W3.12: count the page's own pending fetches and timers so a settle line can be read from it.
    cdp.call(
        "Page.addScriptToEvaluateOnNewDocument",
        json!({"source": SETTLE_PROBE}),
    )?;
    // W3.20: capture WebMCP registrations from the first script of every document.
    cdp.call(
        "Page.addScriptToEvaluateOnNewDocument",
        json!({"source": webmcp_bridge()}),
    )?;
    // W3.9.a: sets are installed by the session before the first navigation; hold every request
    // so the judge sees it. Cheap when the sets are empty (continue immediately).
    if manuk_net::scope::active() || manuk_net::botauth::active() {
        cdp.call("Fetch.enable", json!({"patterns": [{"urlPattern": "*"}]}))?;
        // W4.D1.a: Fetch never sees a WebSocket upgrade, so the constructor is wrapped in every frame
        // before any page script runs; a socket to an origin outside the write set throws SecurityError.
        // W4.D1.a.a: Worker/SharedWorker are wrapped so the same guard runs first inside every worker.
        let allowed = manuk_net::scope::write_set();
        if !allowed.is_empty() && !manuk_net::scope::mutant("MANUK_SCOPE_MUTATE") {
            let src = WS_GUARD.replace("__ALLOWED__", &json!(allowed).to_string());
            cdp.call(
                "Page.addScriptToEvaluateOnNewDocument",
                json!({"source": src}),
            )?;
        }
    }
    // W6.J2.d: an unfocused headless page defers focus/focusin until it gains page focus; emulate focus so
    // `act focus` and Tab deliver them synchronously as a focused tab would.
    cdp.call(
        "Emulation.setFocusEmulationEnabled",
        json!({"enabled": true}),
    )?;
    cdp.call(
        "Emulation.setDeviceMetricsOverride",
        json!({"width": width, "height": height, "deviceScaleFactor": 1, "mobile": false}),
    )?;
    Ok(())
}

/// CB.TMP: every Chrome this process started (process-group id, profile dir). Signal handlers and Drop
/// both clean from here, so no exit path leaves a profile dir on the RAM-backed /tmp or a Chrome running.
static LIVE_CHROME: std::sync::Mutex<Vec<(i32, std::path::PathBuf)>> =
    std::sync::Mutex::new(Vec::new());
#[cfg(unix)]
static SIGNAL_PIPE_W: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

fn reap_chrome(pgid: i32, dir: &std::path::Path) {
    if mutated("no-reap") {
        return;
    }
    #[cfg(unix)]
    unsafe {
        libc::kill(-pgid, libc::SIGKILL)
    };
    // Windows: the "group id" is the Chrome pid; taskkill /T takes its whole process tree.
    #[cfg(not(unix))]
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/T", "/PID", &pgid.to_string()])
        .output();
    let _ = std::fs::remove_dir_all(dir);
    if let Ok(mut l) = LIVE_CHROME.lock() {
        l.retain(|(g, _)| *g != pgid);
    }
}

/// Reap every Chrome this process started (normal end of the server).
pub fn reap_all() {
    let live: Vec<_> = LIVE_CHROME.lock().map(|l| l.clone()).unwrap_or_default();
    for (g, d) in live {
        reap_chrome(g, &d);
    }
}

#[cfg(unix)]
extern "C" fn on_term_signal(sig: libc::c_int) {
    let fd = SIGNAL_PIPE_W.load(std::sync::atomic::Ordering::SeqCst);
    let b = sig as u8;
    unsafe { libc::write(fd, &b as *const u8 as *const libc::c_void, 1) };
}

/// SIGTERM/SIGINT/SIGHUP: a handler (async-signal-safe: one write) wakes a thread that does the cleanup, then exits.
#[cfg(not(unix))]
fn install_signal_cleanup() {
    // No POSIX signals on Windows: cleanup runs from Drop / reap_all only (documented gap).
}

#[cfg(unix)]
fn install_signal_cleanup() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let mut fds = [0i32; 2];
        if libc::pipe(fds.as_mut_ptr()) != 0 {
            return;
        }
        SIGNAL_PIPE_W.store(fds[1], std::sync::atomic::Ordering::SeqCst);
        let rfd = fds[0];
        let _ = std::thread::Builder::new()
            .name("manuk-chrome-reaper".into())
            .spawn(move || {
                let mut b = 0u8;
                let n = unsafe { libc::read(rfd, &mut b as *mut u8 as *mut libc::c_void, 1) };
                if n == 1 {
                    reap_all();
                    unsafe { libc::_exit(128 + b as i32) };
                }
            });
        for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::signal(sig, on_term_signal as extern "C" fn(libc::c_int) as usize);
        }
    });
}

/// A server killed with SIGKILL cannot clean up; the next launch removes profile dirs whose owner is gone.
fn sweep_stale_profiles() {
    // Liveness is read from /proc; on other OSes every dir would look orphaned, so do not sweep.
    if !cfg!(target_os = "linux") {
        return;
    }
    let Ok(rd) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(rest) = name.strip_prefix("manuk-cdp-") else {
            continue;
        };
        let Some(pid) = rest.split('-').next().and_then(|p| p.parse::<u32>().ok()) else {
            continue;
        };
        if !std::path::Path::new(&format!("/proc/{pid}")).exists() {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// W4.A5.b.b: a server killed with SIGKILL runs no Drop, so its Chrome and profile dir would wait for the
/// next launch's sweep. This starts a detached shell that waits for the server pid to vanish, then (only if
/// the dir is still there, i.e. the server did not reap normally) kills Chrome's process group and removes
/// the dir. The shell is double-forked (the outer `sh` exits at once, so nothing here is a zombie of ours).
/// Red under `MANUK_CDP_MUTATE=no-reap`, which skips the spawn.
fn spawn_orphan_reaper(server_pid: u32, pgid: i32, dir: &std::path::Path) {
    if mutated("no-reap") {
        return;
    }
    // The dir goes in the environment, not the script: the script's argv must not carry the
    // `manuk-cdp-<pid>-` marker, or the test probes (which scan argv for it) mistake this shell for Chrome.
    let script = format!(
        "while kill -0 {server_pid} 2>/dev/null; do sleep 0.2; done; \
         if [ -d \"$MANUK_REAP_DIR\" ]; then kill -9 -- -{pgid} 2>/dev/null; rm -rf \"$MANUK_REAP_DIR\"; fi"
    );
    let _ = Command::new("/bin/sh")
        .arg("-c")
        .arg(format!("( {script} ) &"))
        .env("MANUK_REAP_DIR", dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Armed from spawn until `launch` succeeds: any early `?` or bail reaps Chrome and its profile dir.
struct LaunchGuard {
    pgid: i32,
    dir: std::path::PathBuf,
    armed: bool,
}
impl Drop for LaunchGuard {
    fn drop(&mut self) {
        if self.armed {
            reap_chrome(self.pgid, &self.dir);
        }
    }
}

impl CdpBackend {
    /// W6.D1.b: the CDP target id of the page this backend is attached to (what the shell's human
    /// view shows), so a consumer can prove a frame came from Chrome.
    pub fn target_id(&self) -> &str {
        &self.cur
    }

    pub fn launch(width: u32, height: u32) -> Result<Self> {
        let dir = std::env::temp_dir().join(format!(
            "manuk-cdp-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        sweep_stale_profiles();
        install_signal_cleanup();
        std::fs::create_dir_all(&dir)?;
        let exe = match chrome_exe() {
            Ok(e) => e,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&dir);
                return Err(e);
            }
        };
        let no_sandbox =
            UNSAFE_NO_SANDBOX.load(std::sync::atomic::Ordering::SeqCst) || mutated("sandbox");
        if no_sandbox {
            eprintln!("manuk-mcp: WARNING: Chrome is running WITHOUT its sandbox (--unsafe-no-sandbox). A renderer bug is full code execution as this user. Do not load untrusted pages.");
        }
        let mut cmd = Command::new(&exe);
        // If this server is killed (the harness ends a session by SIGKILL), Chrome must not outlive it.
        #[cfg(target_os = "linux")]
        unsafe {
            use std::os::unix::process::CommandExt;
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                // Own process group, so one killpg takes the zygote, GPU and renderers with the browser.
                libc::setpgid(0, 0);
                Ok(())
            });
        }
        let child = match cmd
            .args(chrome_args(no_sandbox))
            .args(scope_proxy_args())
            .arg(format!("--user-data-dir={}", dir.display()))
            .arg(format!("--window-size={width},{height}"))
            .arg("about:blank")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(c) => c,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&dir);
                return Err(anyhow::Error::from(e).context(format!("launching {exe}")));
            }
        };
        let pgid = child.id() as i32;
        if let Ok(mut l) = LIVE_CHROME.lock() {
            l.push((pgid, dir.clone()));
        }
        spawn_orphan_reaper(std::process::id(), pgid, &dir);
        let mut guard = LaunchGuard {
            pgid,
            dir: dir.clone(),
            armed: !mutated("no-reap"),
        };
        let port_file = dir.join("DevToolsActivePort");
        let t0 = Instant::now();
        let (port, path) = loop {
            if let Ok(s) = std::fs::read_to_string(&port_file) {
                let mut l = s.lines();
                if let (Some(p), Some(path)) = (l.next(), l.next()) {
                    break (p.trim().parse::<u16>()?, path.trim().to_string());
                }
            }
            if t0.elapsed() > Duration::from_secs(30) {
                bail!("Chrome did not publish DevToolsActivePort");
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let stream = TcpStream::connect(("127.0.0.1", port))?;
        let (ws, _) = tungstenite::client(format!("ws://127.0.0.1:{port}{path}"), stream)
            .map_err(|e| anyhow!("DevTools handshake: {e}"))?;
        let mut cdp = Cdp {
            ws,
            next: 0,
            session: None,
            events: VecDeque::new(),
            exc: Vec::new(),
            dialog_arm: None,
            dialog_log: Vec::new(),
            downloads: Vec::new(),
            dl_names: HashMap::new(),
            dl_over: Vec::new(),
            dl_tmp: dir.join("dl"),
            oopif: HashMap::new(),
        };
        let ver = cdp.call("Browser.getVersion", json!({}))?;
        let product = ver["product"].as_str().unwrap_or("?").to_string();
        let pin = chrome_pin();
        eprintln!(
            "manuk-mcp: chrome backend: {product} (pin {pin}) sandbox={}",
            if no_sandbox { "OFF" } else { "on" }
        );
        if !product.ends_with(&pin) {
            eprintln!("manuk-mcp: WARNING: running {product}, NOT the pinned {pin}; measurements taken now are not comparable");
        }
        let targets = cdp.call("Target.getTargets", json!({}))?;
        let tid = targets["targetInfos"]
            .as_array()
            .and_then(|a| a.iter().find(|t| t["type"] == "page"))
            .and_then(|t| t["targetId"].as_str())
            .ok_or_else(|| anyhow!("no page target"))?
            .to_string();
        let att = cdp.call(
            "Target.attachToTarget",
            json!({"targetId": tid, "flatten": true}),
        )?;
        cdp.session = Some(
            att["sessionId"]
                .as_str()
                .ok_or_else(|| anyhow!("no sessionId"))?
                .to_string(),
        );
        // W3.8: no Download capability = Chrome saves nothing. With it, bytes go to a scratch dir inside
        // the profile and only `downloads::finalize` (name, mode, cap) moves them to the granted dir.
        let dl = if crate::downloads::granted().is_some() {
            std::fs::create_dir_all(&cdp.dl_tmp)?;
            json!({"behavior": "allowAndName", "downloadPath": cdp.dl_tmp.display().to_string(), "eventsEnabled": true})
        } else {
            json!({"behavior": "deny", "eventsEnabled": true})
        };
        cdp.call("Browser.setDownloadBehavior", dl)?;
        init_page_session(&mut cdp, width, height)?;
        cdp.call("Target.getTargets", json!({}))?;
        guard.armed = false;
        Ok(CdpBackend {
            cdp,
            egress_armed: false,
            child,
            dir,
            width: width as f32,
            height: height as f32,
            alias: HashMap::new(),
            doc: 0,
            built: None,
            url: "about:blank".into(),
            title: String::new(),
            scroll: (0.0, 0.0),
            content_h: 0.0,
            text: String::new(),
            remounted: 0,
            force: false,
            tabs: vec![tid.clone()],
            cur: tid,
            tab_notes: Vec::new(),
            ls_snap: Default::default(),
            ls_pending: HashMap::new(),
            frame_session: HashMap::new(),
            frame_nums: HashMap::new(),
        })
    }

    /// The page-side probe's view of pending work (empty when the probe is not installed).
    fn probe(&mut self) -> manuk_agent::Pending {
        let v = self
            .eval(
                "(function(){var S=window.__mk;if(!S)return null;var n=performance.now();\
                 return {f:Object.values(S.u),t:Object.values(S.t).map(function(d){return Math.max(0,Math.round(d-n));})};})()",
            )
            .unwrap_or(Value::Null);
        let mut timers: Vec<u32> = v["t"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_u64())
                    .map(|x| x as u32)
                    .collect()
            })
            .unwrap_or_default();
        timers.sort_unstable();
        manuk_agent::Pending {
            fetches: v["f"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default(),
            timers,
        }
    }

    /// Backend node id of `document.activeElement` (None when it is `<body>` or unreadable).
    fn focused_backend(&mut self) -> Option<u64> {
        let r = self
            .cdp
            .call(
                "Runtime.evaluate",
                json!({"expression": "document.activeElement"}),
            )
            .ok()?;
        let obj = r["result"]["objectId"].as_str()?.to_string();
        let d = self
            .cdp
            .call("DOM.describeNode", json!({"objectId": obj}))
            .ok()?;
        d["node"]["backendNodeId"].as_u64()
    }

    fn eval(&mut self, expr: &str) -> Result<Value> {
        let r = self.cdp.call(
            "Runtime.evaluate",
            json!({"expression": expr, "returnByValue": true, "awaitPromise": false}),
        )?;
        if let Some(e) = r.get("exceptionDetails") {
            bail!(
                "page script error: {}",
                e["text"].as_str().unwrap_or("exception")
            );
        }
        Ok(r["result"]["value"].clone())
    }

    /// Re-snapshot the page and rebuild the tree, shield and identity tables.
    fn refresh(&mut self) -> Result<()> {
        let info = self.eval("JSON.stringify({o:performance.timeOrigin,u:location.href,t:document.title,x:scrollX,y:scrollY,w:innerWidth,h:innerHeight,ch:Math.max(document.documentElement.scrollHeight,document.body?document.body.scrollHeight:0),tx:document.body?document.body.innerText:'',ls:(()=>{try{return Object.keys(localStorage).map(k=>({name:k,value:localStorage.getItem(k)}))}catch(e){return[]}})()})")?;
        let info: Value = serde_json::from_str(info.as_str().unwrap_or("{}"))?;
        self.url = info["u"].as_str().unwrap_or("").to_string();
        if let Ok(u) = url::Url::parse(&self.url) {
            if matches!(u.scheme(), "http" | "https") {
                let o = u.origin().ascii_serialization();
                if let Some(id) = self.ls_pending.remove(&o) {
                    // The seeding script has run on this load; later loads must not overwrite the page's own writes.
                    let _ = self.cdp.call(
                        "Page.removeScriptToEvaluateOnNewDocument",
                        json!({"identifier": id}),
                    );
                }
                self.ls_snap
                    .insert(o, info["ls"].as_array().cloned().unwrap_or_default());
            }
        }
        self.doc = info["o"].as_f64().unwrap_or(0.0).to_bits();
        self.title = info["t"].as_str().unwrap_or("").to_string();
        self.scroll = (
            info["x"].as_f64().unwrap_or(0.0) as f32,
            info["y"].as_f64().unwrap_or(0.0) as f32,
        );
        self.width = info["w"].as_f64().unwrap_or(self.width as f64) as f32;
        self.height = info["h"].as_f64().unwrap_or(self.height as f64) as f32;
        self.content_h = info["ch"].as_f64().unwrap_or(0.0) as f32;
        self.text = info["tx"].as_str().unwrap_or("").to_string();
        let snap = self.cdp.call(
            "DOMSnapshot.captureSnapshot",
            json!({"computedStyles": STYLES, "includePaintOrder": true, "includeDOMRects": true}),
        )?;
        let prev = self
            .built
            .as_ref()
            .map(|b| b.idents.clone())
            .unwrap_or_default();
        let before = self.alias.len();
        let docs = self.frame_docs(&snap)?;
        let focused = self.focused_backend();
        let built = build(&docs, &mut self.alias, &prev, self.width, focused)?;
        // Accumulates until the next click takes it: act() snapshots the page before the click's own refresh,
        // so the re-mount can happen in an earlier refresh than the one the click reads.
        self.remounted += (self.alias.len() - before.min(self.alias.len())) as u32;
        self.built = Some(built);
        Ok(())
    }

    /// W3.7: every document of the page. The snapshot already holds same-process frames; an
    /// out-of-process frame (cross-site) is a separate target, snapshotted over its own session. Its
    /// node ids are tagged with a stable frame number in the high bits so they cannot collide.
    fn frame_docs(&mut self, snap: &Value) -> Result<Vec<Raw>> {
        let n = snap["documents"].as_array().map_or(1, |a| a.len());
        let mut docs = Vec::with_capacity(n);
        for k in 0..n {
            docs.push(parse_snapshot(snap, k, 0)?.0);
        }
        self.frame_session.clear();
        if self.cdp.oopif.is_empty() || mutated("no-frames") {
            return Ok(docs);
        }
        let mut at = 0;
        while at < docs.len() && docs.len() < 64 {
            let pending: Vec<(usize, u64)> = docs[at]
                .kind
                .iter()
                .enumerate()
                .filter(|&(i, &k)| {
                    k == 1 && docs[at].tag(i) == "iframe" && !docs[at].content.contains_key(&i)
                })
                .map(|(i, _)| (i, docs[at].backend[i]))
                .collect();
            for (i, be) in pending {
                // A child's own ids carry its frame number; describe in the session that owns the node.
                let owner = self.frame_session.get(&(be >> 48)).cloned();
                let be_raw = be & ((1 << 48) - 1);
                let d = match &owner {
                    Some(s) => {
                        self.cdp
                            .call_in(s, "DOM.describeNode", json!({"backendNodeId": be_raw}))
                    }
                    None => self
                        .cdp
                        .call("DOM.describeNode", json!({"backendNodeId": be_raw})),
                };
                let Some(fid) = d
                    .ok()
                    .and_then(|d| d["node"]["frameId"].as_str().map(String::from))
                else {
                    continue;
                };
                let Some(sess) = self.cdp.oopif.get(&fid).cloned() else {
                    continue;
                };
                let next = self.frame_nums.len() as u64 + 1;
                let f = *self.frame_nums.entry(fid).or_insert(next);
                let Ok(csnap) = self.cdp.call_in(
                    &sess,
                    "DOMSnapshot.captureSnapshot",
                    json!({"computedStyles": STYLES, "includePaintOrder": true, "includeDOMRects": true}),
                ) else {
                    continue;
                };
                let Ok((child, _, _)) = parse_snapshot(&csnap, 0, f) else {
                    continue;
                };
                self.frame_session.insert(f, sess);
                let idx = docs.len();
                docs[at].content.insert(i, idx);
                docs.push(child);
            }
            at += 1;
        }
        Ok(docs)
    }

    fn built(&self) -> Result<&Built> {
        self.built
            .as_ref()
            .ok_or_else(|| anyhow!("no page loaded yet: navigate first"))
    }

    fn page_targets(&mut self) -> Result<Vec<(String, String, String)>> {
        let t = self.cdp.call_browser("Target.getTargets", json!({}))?;
        Ok(t["targetInfos"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|t| t["type"] == "page")
                    .map(|t| {
                        (
                            t["targetId"].as_str().unwrap_or("").to_string(),
                            t["url"].as_str().unwrap_or("").to_string(),
                            t["openerId"].as_str().unwrap_or("").to_string(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Attach to `tid` and make it the page the tools see.
    fn attach(&mut self, tid: &str) -> Result<()> {
        let att = self.cdp.call_browser(
            "Target.attachToTarget",
            json!({"targetId": tid, "flatten": true}),
        )?;
        self.cdp.session = Some(
            att["sessionId"]
                .as_str()
                .ok_or_else(|| anyhow!("no sessionId"))?
                .to_string(),
        );
        self.cdp
            .call_browser("Target.activateTarget", json!({"targetId": tid}))
            .ok();
        init_page_session(&mut self.cdp, self.width as u32, self.height as u32)?;
        self.cur = tid.to_string();
        self.built = None;
        self.alias.clear();
        self.refresh()
    }

    /// W3.8: a popup the page opened is surfaced (the agent is moved onto it and told); a tab that closed
    /// itself (an OAuth popup after approval) hands the agent back to the tab that opened it.
    fn reconcile_tabs(&mut self) -> Result<()> {
        // Give a window.open()/window.close() issued by the action a moment to materialise.
        self.cdp.pump_until(Duration::from_millis(80), |_| false)?;
        let now = self.page_targets()?;
        let mut opened = None;
        for (id, url, opener) in &now {
            if !self.tabs.contains(id) {
                self.tabs.push(id.clone());
                opened = Some((id.clone(), url.clone(), opener.clone()));
            }
        }
        let alive: Vec<&String> = now.iter().map(|t| &t.0).collect();
        let closed_cur = !alive.contains(&&self.cur);
        self.tabs.retain(|t| alive.contains(&t));
        if let Some((id, url, _)) = opened {
            let n = self
                .tabs
                .iter()
                .position(|t| *t == id)
                .map(|i| i + 1)
                .unwrap_or(0);
            self.tab_notes.push(format!("popup opened: tab {n} {url:?}; you are now on it (tabs(action=switch, index=1) goes back)"));
            self.attach(&id)?;
        } else if closed_cur {
            let back = self
                .tabs
                .first()
                .cloned()
                .ok_or_else(|| anyhow!("every tab is closed"))?;
            self.tab_notes
                .push("the tab you were on closed; you are back on tab 1".into());
            self.attach(&back)?;
        }
        Ok(())
    }

    /// After something that may have started a navigation: wait for it to finish, then re-read.
    fn after_action(&mut self) -> Result<()> {
        self.reconcile_tabs()?;
        let nav = |m: &Value| {
            matches!(
                m["method"].as_str(),
                Some(
                    "Page.frameStartedNavigating"
                        | "Page.frameStartedLoading"
                        | "Page.frameNavigated"
                        | "Page.navigatedWithinDocument"
                )
            )
        };
        self.cdp.pump_until(Duration::from_millis(450), nav)?;
        let navigated = self.cdp.events.iter().any(nav);
        if navigated {
            self.cdp.pump_until(Duration::from_secs(20), |m| {
                m["method"] == "Page.loadEventFired"
                    || m["method"] == "Page.navigatedWithinDocument"
            })?;
            self.cdp.pump_until(Duration::from_secs(3), |m| {
                m["method"] == "Page.lifecycleEvent" && m["params"]["name"] == "networkIdle"
            })?;
        }
        self.cdp.events.clear();
        self.refresh()
    }

    fn backend_of(&self, node: NodeId) -> Result<u64> {
        self.built()?.idents.backend.get(&node.0).copied().ok_or_else(|| anyhow!("STALE: that element is gone from the page and no re-mount match exists; observe again"))
    }

    /// A JS handle for the element. One inside an out-of-process frame lives in that frame's session, so
    /// its string is `<session>\u{1}<objectId>`; `call_on` routes by it.
    fn object_for(&mut self, be: u64) -> Result<String> {
        let (f, raw) = (be >> 48, be & ((1 << 48) - 1));
        let (r, sess) = if f > 0 {
            let s = self.frame_session.get(&f).cloned().ok_or_else(|| {
                anyhow!("STALE: the frame holding that element is gone; observe again")
            })?;
            (
                self.cdp
                    .call_in(&s, "DOM.resolveNode", json!({"backendNodeId": raw}))?,
                Some(s),
            )
        } else {
            (
                self.cdp
                    .call("DOM.resolveNode", json!({"backendNodeId": raw}))?,
                None,
            )
        };
        let id = r["object"]["objectId"]
            .as_str()
            .ok_or_else(|| anyhow!("element has no JS object"))?;
        Ok(match sess {
            Some(s) => format!("{s}\u{1}{id}"),
            None => id.to_string(),
        })
    }

    fn call_on(&mut self, obj: &str, f: &str, args: Value) -> Result<Value> {
        let (sess, obj) = match obj.split_once('\u{1}') {
            Some((s, o)) => (Some(s), o),
            None => (None, obj),
        };
        let p = json!({"objectId": obj, "functionDeclaration": f, "arguments": args, "returnByValue": true});
        let r = match sess {
            Some(s) => self.cdp.call_in(s, "Runtime.callFunctionOn", p)?,
            None => self.cdp.call("Runtime.callFunctionOn", p)?,
        };
        if let Some(e) = r.get("exceptionDetails") {
            bail!(
                "page script error: {}",
                e["text"].as_str().unwrap_or("exception")
            );
        }
        Ok(r["result"]["value"].clone())
    }

    /// Is `hit` the target or inside it?
    fn within(&self, hit: u64, target_be: u64) -> bool {
        let Ok(b) = self.built() else { return false };
        let Some(&hid) = b
            .idents
            .backend
            .iter()
            .find(|(_, &be)| be == hit)
            .map(|(id, _)| id)
        else {
            return false;
        };
        let tid = b
            .idents
            .backend
            .iter()
            .find(|(_, &be)| be == target_be)
            .map(|(id, _)| *id);
        let mut cur = Some(hid);
        while let Some(c) = cur {
            if Some(c) == tid {
                return true;
            }
            cur = b.idents.parent.get(&c).copied();
        }
        // W3.7: a point inside a child frame hit-tests to the frame's own element in this document.
        if b.idents.frame_els.contains(&hid) {
            let mut cur = tid;
            while let Some(c) = cur {
                if c == hid {
                    return true;
                }
                cur = b.idents.parent.get(&c).copied();
            }
        }
        false
    }

    /// Backend id of the element the page itself reports under viewport point `(x, y)`.
    fn page_hit(&mut self, x: f32, y: f32) -> Result<u64> {
        let r = self.cdp.call(
            "Runtime.evaluate",
            json!({"expression": format!("document.elementFromPoint({x},{y})")}),
        )?;
        let obj = r["result"]["objectId"]
            .as_str()
            .ok_or_else(|| anyhow!("no element at point"))?;
        let d = self
            .cdp
            .call("DOM.describeNode", json!({"objectId": obj}))?;
        d["node"]["backendNodeId"]
            .as_u64()
            .ok_or_else(|| anyhow!("no backend id"))
    }

    /// Dispatch-time re-validation: pick a point of the (freshly re-found) element's box that
    /// `DOM.getNodeForLocation` says belongs to the element, else report what covers it.
    fn aim(&mut self, node: NodeId) -> Result<(f32, f32, u64)> {
        // W6.C1 wait rung: a cover that lands at dispatch is often transient; retry ~2s on the real hit test.
        let mut r = self.aim_once(node);
        if !std::env::var("MANUK_LADDER_MUTATE")
            .is_ok_and(|v| v == "all" || v.split(',').any(|x| x == "wait"))
        {
            for _ in 0..4 {
                if !r
                    .as_ref()
                    .is_err_and(|e| e.to_string().starts_with("OCCLUDED at dispatch"))
                {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
                r = self.aim_once(node);
            }
        }
        r
    }

    fn aim_once(&mut self, node: NodeId) -> Result<(f32, f32, u64)> {
        let be = self.backend_of(node)?;
        let b = self.built()?;
        let n =
            find(&b.tree, node).ok_or_else(|| anyhow!("STALE: element no longer in the tree"))?;
        let bbox = n
            .bbox
            .ok_or_else(|| anyhow!("UNREACHABLE: element has no box at dispatch"))?;
        // The snapshot's scroll offset and box go stale once the page has scrolled or shifted
        // since (smooth scroll, a layout change); aim from the element's live box and scroll.
        let mut bbox = bbox;
        let framed = self.built()?.idents.in_frame.contains(&node.0);
        if !mutated("cached-scroll") && !framed {
            let live = self.object_for(be).and_then(|o| {
                self.call_on(&o, "function(){const r=this.getBoundingClientRect();return JSON.stringify([r.x+scrollX,r.y+scrollY,r.width,r.height,scrollX,scrollY])}", json!([]))
            });
            if let Some(Ok(v)) = live
                .ok()
                .map(|v| serde_json::from_str::<[f64; 6]>(v.as_str().unwrap_or("")))
            {
                bbox = Rect {
                    x: v[0] as f32,
                    y: v[1] as f32,
                    width: v[2] as f32,
                    height: v[3] as f32,
                };
                self.scroll = (v[4] as f32, v[5] as f32);
            }
        }
        let vp = Rect {
            x: self.scroll.0,
            y: self.scroll.1,
            width: self.width,
            height: self.height,
        };
        // Hit-testing reads the compositor's committed scroll: let the page present a frame first.
        if !mutated("cached-scroll") {
            let _ = self.cdp.call("Runtime.evaluate", json!({"expression": "new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(()=>r(0))))", "awaitPromise": true}));
        }
        let aim = bbox
            .intersection(&vp)
            .ok_or_else(|| anyhow!("OFFSCREEN at dispatch: element is outside the viewport"))?;
        let pts = [
            aim.center(),
            (aim.x + aim.width * 0.25, aim.y + aim.height * 0.25),
            (aim.x + aim.width * 0.75, aim.y + aim.height * 0.25),
            (aim.x + aim.width * 0.25, aim.y + aim.height * 0.75),
            (aim.x + aim.width * 0.75, aim.y + aim.height * 0.75),
        ];
        let mut cover = None;
        for (px, py) in pts {
            let (cx, cy) = (px - self.scroll.0, py - self.scroll.1);
            let r = self.cdp.call("DOM.getNodeForLocation", json!({"x": cx.floor() as i64, "y": cy.floor() as i64, "includeUserAgentShadowDOM": false}));
            let hit = match r {
                Ok(r) => r["backendNodeId"].as_u64().unwrap_or(0),
                // After a scroll the browser process can briefly have no committed frame to
                // hit-test; the page's own layout-based hit test is always current.
                Err(_) if !mutated("cached-scroll") => self.page_hit(cx, cy).unwrap_or(0),
                Err(e) => return Err(e),
            };
            // The compositor's hit-test can keep answering at its previous scroll offset after a
            // scroll up in headless Chrome (a point reads what sat there before), while the page's
            // own elementFromPoint is current: where the page says the target is under the point,
            // that is the click's target. A real overlay shows in both.
            let page_agrees = !mutated("cached-scroll")
                && self
                    .page_hit(cx, cy)
                    .is_ok_and(|h| h == be || self.within(h, be));
            if hit == be
                || self.within(hit, be)
                || page_agrees
                || self.force
                || mutated("no-revalidate")
            {
                return Ok((cx, cy, be));
            }
            cover.get_or_insert(hit);
        }
        let by = cover
            .and_then(|h| {
                self.built().ok().and_then(|b| {
                    b.idents
                        .backend
                        .iter()
                        .find(|(_, &x)| x == h)
                        .map(|(id, _)| *id)
                })
            })
            .and_then(|id| {
                find(&self.built().ok()?.tree, NodeId(id))
                    .map(|n| format!("{:?} {:?}", n.role, n.name))
            })
            .unwrap_or_else(|| "another element".into());
        bail!("OCCLUDED at dispatch: {by} covers the target; nothing was clicked")
    }
}

/// `(key, code, windowsVirtualKeyCode)` for a key name or one character.
fn key_info(k: &str) -> Option<(String, String, u32)> {
    let named = |key: &str, code: &str, vk: u32| Some((key.to_string(), code.to_string(), vk));
    match k.to_ascii_lowercase().as_str() {
        "enter" | "return" => return named("Enter", "Enter", 13),
        "escape" | "esc" => return named("Escape", "Escape", 27),
        "tab" => return named("Tab", "Tab", 9),
        "backspace" => return named("Backspace", "Backspace", 8),
        "delete" => return named("Delete", "Delete", 46),
        "arrowdown" | "down" => return named("ArrowDown", "ArrowDown", 40),
        "arrowup" | "up" => return named("ArrowUp", "ArrowUp", 38),
        "arrowleft" | "left" => return named("ArrowLeft", "ArrowLeft", 37),
        "arrowright" | "right" => return named("ArrowRight", "ArrowRight", 39),
        "home" => return named("Home", "Home", 36),
        "end" => return named("End", "End", 35),
        "pageup" => return named("PageUp", "PageUp", 33),
        "pagedown" => return named("PageDown", "PageDown", 34),
        "space" => return named(" ", "Space", 32),
        _ => {}
    }
    if let Some(n) = k
        .strip_prefix(['F', 'f'])
        .and_then(|n| n.parse::<u32>().ok())
    {
        if (1..=12).contains(&n) {
            return Some((format!("F{n}"), format!("F{n}"), 111 + n));
        }
    }
    let mut cs = k.chars();
    let c = cs.next()?;
    if cs.next().is_some() {
        return None;
    }
    let up = c.to_ascii_uppercase();
    let (code, vk) = if c.is_ascii_alphabetic() {
        (format!("Key{up}"), up as u32)
    } else if c.is_ascii_digit() {
        (format!("Digit{c}"), c as u32)
    } else {
        (String::new(), c as u32)
    };
    Some((c.to_string(), code, vk))
}

fn find(n: &A11yNode, id: NodeId) -> Option<&A11yNode> {
    if n.node == id {
        return Some(n);
    }
    n.children.iter().find_map(|c| find(c, id))
}

impl Drop for CdpBackend {
    fn drop(&mut self) {
        let _ = self.child.kill();
        reap_chrome(self.child.id() as i32, &self.dir);
        let _ = self.child.wait();
    }
}

#[async_trait(?Send)]
impl Backend for CdpBackend {
    /// Chrome's requests never touch manuk's ledger. `claim-client` (test-only) restores the lie.
    fn sees_network(&self) -> bool {
        mutated("claim-client")
    }
    async fn navigate(&mut self, url: &str) -> Result<()> {
        self.cdp.events.clear();
        let r = self.cdp.call("Page.navigate", json!({"url": url}))?;
        if let Some(e) = r["errorText"].as_str() {
            bail!("navigation failed: {e}");
        }
        self.cdp.pump_until(Duration::from_secs(25), |m| {
            m["method"] == "Page.loadEventFired"
        })?;
        self.cdp.pump_until(Duration::from_secs(3), |m| {
            m["method"] == "Page.lifecycleEvent" && m["params"]["name"] == "networkIdle"
        })?;
        self.cdp.events.clear();
        self.refresh()
    }
    async fn back(&mut self) -> Result<()> {
        let h = self.cdp.call("Page.getNavigationHistory", json!({}))?;
        let i = h["currentIndex"].as_i64().unwrap_or(0);
        if i <= 0 {
            bail!("no earlier page in history");
        }
        let prev = &h["entries"][(i - 1) as usize];
        if prev["url"].as_str().is_none_or(|u| u == "about:blank") {
            bail!("no earlier page in history");
        }
        let id = prev["id"].as_i64().unwrap_or(0);
        self.cdp.events.clear();
        self.cdp
            .call("Page.navigateToHistoryEntry", json!({"entryId": id}))?;
        self.cdp.pump_until(Duration::from_secs(10), |m| {
            m["method"] == "Page.loadEventFired" || m["method"] == "Page.navigatedWithinDocument"
        })?;
        self.cdp.pump_until(Duration::from_millis(500), |_| false)?;
        self.cdp.events.clear();
        self.refresh()
    }
    fn tree(&self) -> Result<A11yNode> {
        Ok(self.built()?.tree.clone())
    }
    fn document_id(&self) -> u64 {
        self.doc
    }
    fn clickables(&self) -> HashMap<NodeId, String> {
        self.built()
            .map(|b| {
                b.idents
                    .click
                    .iter()
                    .map(|(&i, t)| (NodeId(i), t.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }
    fn url(&self) -> String {
        self.url.clone()
    }
    fn title(&self) -> String {
        self.title.clone()
    }
    fn viewport(&self) -> Rect {
        Rect {
            x: self.scroll.0,
            y: self.scroll.1,
            width: self.width,
            height: self.height,
        }
    }
    fn scroll_y(&self) -> f32 {
        self.scroll.1
    }
    fn content_height(&self) -> f32 {
        self.content_h
    }
    fn scroll_by(&mut self, dy: f32) {
        if self.eval(&format!("window.scrollBy(0,{dy});0")).is_ok() {
            let _ = self.refresh();
        }
    }
    async fn settle(&mut self) {
        let _ = self.cdp.pump_until(Duration::from_millis(150), |_| false);
        self.cdp.events.clear();
        let _ = self.refresh();
    }
    async fn settle_line(&mut self) -> String {
        // Wait for the action's own consequences: fetches up to 5 s, timers due within 2 s, then
        // 300 ms quiet (W3.12). Read from the page-side probe; real wall time, unlike the engine.
        let t0 = Instant::now();
        let mut p = self.probe();
        loop {
            let soon = p.timers_soon() > 0 && t0.elapsed() < Duration::from_millis(2300);
            let owed = !p.fetches.is_empty() && t0.elapsed() < Duration::from_secs(5);
            if !(soon || owed) {
                break;
            }
            let _ = self.cdp.pump_until(Duration::from_millis(100), |_| false);
            p = self.probe();
        }
        let _ = self.cdp.pump_until(Duration::from_millis(300), |_| false);
        self.cdp.events.clear();
        let _ = self.refresh();
        let p = self.probe();
        let mut line = p.line();
        if self
            .eval("document.fonts&&document.fonts.status")
            .map(|v| v == "loading")
            .unwrap_or(false)
        {
            line.push_str("; fonts loading");
        }
        line
    }
    async fn click(&mut self, node: NodeId) -> Result<String> {
        // Dispatch-time re-validation: fresh snapshot, re-mount, then a real hit-test.
        self.refresh()?;
        let remounted = std::mem::take(&mut self.remounted);
        let be = self.backend_of(node)?;
        let n = find(&self.built()?.tree, node).ok_or_else(|| anyhow!("STALE: element gone"))?;
        if matches!(n.role, Role::Option) {
            // A native <option> is chosen through its <select>; an ARIA `role=option` div is clicked.
            let obj = self.object_for(be)?;
            let done = self.call_on(&obj, "function(){if(this.tagName!=='OPTION')return false;this.selected=true;const s=this.closest('select');if(s){s.dispatchEvent(new Event('input',{bubbles:true}));s.dispatchEvent(new Event('change',{bubbles:true}));}return true}", json!([]))?;
            if done.as_bool() == Some(true) {
                self.after_action()?;
                return Ok("selected option".into());
            }
        }
        let (x, y, be) = self.aim(node)?;
        // A new-tab link would leave this page; keep the agent in the one tab it observes.
        if let Ok(obj) = self.object_for(be) {
            let _ = self.call_on(&obj, "function(){const a=this.closest('a');if(a&&a.target==='_blank')a.removeAttribute('target');}", json!([]));
        }
        self.cdp.events.clear();
        self.cdp.exc.clear();
        for (t, cc) in [("mouseMoved", 0), ("mousePressed", 1), ("mouseReleased", 1)] {
            self.cdp.call("Input.dispatchMouseEvent", json!({"type": t, "x": x, "y": y, "button": "left", "buttons": if t == "mousePressed" { 1 } else { 0 }, "clickCount": cc}))?;
        }
        self.after_action()?;
        Ok(format!(
            "dispatched click at ({x:.0},{y:.0}); hit-test re-validated at dispatch{}",
            if remounted > 0 {
                format!("; {remounted} element(s) re-mounted by identity")
            } else {
                String::new()
            }
        ))
    }
    fn act_errors(&mut self) -> Vec<String> {
        std::mem::take(&mut self.cdp.exc)
    }
    fn click_handlers(&mut self, node: NodeId) -> Option<usize> {
        let be = self.backend_of(node).ok()?;
        let mut obj = self.object_for(be).ok()?;
        let mut n = 0;
        for _ in 0..16 {
            let r = self
                .cdp
                .call("DOMDebugger.getEventListeners", json!({"objectId": obj}))
                .ok()?;
            n += r["listeners"].as_array().map_or(0, |l| {
                l.iter()
                    .filter(|x| {
                        matches!(
                            x["type"].as_str(),
                            Some("click" | "mousedown" | "mouseup" | "pointerdown" | "pointerup")
                        )
                    })
                    .count()
            });
            let r = self.cdp.call("Runtime.callFunctionOn", json!({"objectId": obj, "functionDeclaration": "function(){return this.parentElement}", "returnByValue": false})).ok()?;
            match r["result"]["objectId"].as_str() {
                Some(o) => obj = o.to_string(),
                None => break,
            }
        }
        Some(n)
    }
    async fn focus(&mut self, node: NodeId) -> Result<bool> {
        self.refresh()?;
        let be = self.backend_of(node)?;
        let obj = self.object_for(be)?;
        // `focus()` is a no-op on an element that cannot take focus; report that instead of guessing.
        let r = self.call_on(&obj, "function(){if(this.disabled){return false;}this.focus();return document.activeElement===this;}", json!([]))?;
        self.after_action()?;
        Ok(r.as_bool().unwrap_or(false))
    }
    async fn hover(&mut self, node: NodeId) -> Result<()> {
        // Same dispatch discipline as click: fresh snapshot, then a hit-test aimed at the node's box.
        self.refresh()?;
        let (x, y, _be) = self.aim(node)?;
        self.cdp.events.clear();
        if !mutated("no-hover") {
            self.cdp.call(
                "Input.dispatchMouseEvent",
                json!({"type": "mouseMoved", "x": x, "y": y, "button": "none", "buttons": 0}),
            )?;
        }
        self.after_action()
    }
    fn type_text(&mut self, node: NodeId, text: &str) -> Result<()> {
        let be = self.backend_of(node)?;
        let obj = self.object_for(be)?;
        self.call_on(&obj, "function(){this.focus();if(this.select){this.select();}else{document.execCommand('selectAll');}}", json!([]))?;
        if text.is_empty() {
            self.cdp.call("Input.dispatchKeyEvent", json!({"type": "rawKeyDown", "key": "Backspace", "code": "Backspace", "windowsVirtualKeyCode": 8}))?;
            self.cdp.call("Input.dispatchKeyEvent", json!({"type": "keyUp", "key": "Backspace", "code": "Backspace", "windowsVirtualKeyCode": 8}))?;
        } else {
            self.cdp.call("Input.insertText", json!({"text": text}))?;
        }
        self.refresh()
    }
    async fn press_key(&mut self, key: &str) -> Result<String> {
        self.cdp.events.clear();
        let mut parts: Vec<&str> = key.split('+').collect();
        let main = parts.pop().filter(|k| !k.is_empty()).unwrap_or("+");
        let mut mods = 0;
        for m in &parts {
            mods |= match m.to_ascii_lowercase().as_str() {
                "alt" => 1,
                "control" | "ctrl" => 2,
                "meta" | "cmd" => 4,
                "shift" => 8,
                other => bail!("unknown modifier {other:?} in key {key:?}"),
            };
        }
        let (k, code, vk) = key_info(main).ok_or_else(|| anyhow!("unknown key {main:?}: use Enter, Escape, Tab, Arrow*, Backspace, Delete, Home, End, PageUp, PageDown, Space, F1-F12 or one character"))?;
        let text = (mods & 6 == 0 && k.chars().count() == 1).then(|| k.clone());
        let enter = k == "Enter";
        for (t, text) in [
            ("rawKeyDown", None),
            ("char", text.as_deref().or(enter.then_some("\r"))),
            ("keyUp", None),
        ] {
            if t == "char" && text.is_none() {
                continue;
            }
            let mut p = json!({"type": t, "key": k, "code": code, "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk, "modifiers": mods});
            if let Some(x) = text {
                p["text"] = json!(x);
            }
            self.cdp.call("Input.dispatchKeyEvent", p)?;
        }
        self.after_action()?;
        Ok(format!("pressed {key}"))
    }
    async fn upload(&mut self, node: NodeId, paths: &[PathBuf]) -> Result<String> {
        self.refresh()?;
        let be = self.backend_of(node)?;
        let files: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
        self.cdp.events.clear();
        // The handle may be the <label>/wrapper the a11y tree names; find the file input it stands for.
        let obj = self.object_for(be)?;
        let r = self.cdp.call("Runtime.callFunctionOn", json!({"objectId": obj, "functionDeclaration": "function(){if(this.tagName==='INPUT'&&this.type==='file')return this;if(this.control&&this.control.type==='file')return this.control;return this.querySelector('input[type=file]');}", "returnByValue": false}))?;
        let input = r["result"]["objectId"]
            .as_str()
            .ok_or_else(|| anyhow!("that element is not a file input and holds none"))?
            .to_string();
        self.cdp.call(
            "DOM.setFileInputFiles",
            json!({"files": files, "objectId": input}),
        )?;
        // `setFileInputFiles` fires input/change on a real <input type=file>; on anything else it errors.
        self.after_action()?;
        Ok(format!("chose {} file(s)", paths.len()))
    }
    async fn drag(&mut self, from: NodeId, to: NodeId) -> Result<String> {
        self.refresh()?;
        let (x0, y0, _) = self.aim(from)?;
        let (x1, y1, _) = self.aim(to)?;
        self.cdp.events.clear();
        self.cdp
            .call("Input.setInterceptDrags", json!({"enabled": true}))?;
        let mv = |t: &str, x: f32, y: f32, b: u32| json!({"type": t, "x": x, "y": y, "button": if b == 0 { "none" } else { "left" }, "buttons": b, "clickCount": if t == "mouseMoved" { 0 } else { 1 }});
        self.cdp
            .call("Input.dispatchMouseEvent", mv("mouseMoved", x0, y0, 0))?;
        self.cdp
            .call("Input.dispatchMouseEvent", mv("mousePressed", x0, y0, 1))?;
        for i in 1..=4 {
            let f = i as f32 / 4.0;
            self.cdp.call(
                "Input.dispatchMouseEvent",
                mv("mouseMoved", x0 + (x1 - x0) * f, y0 + (y1 - y0) * f, 1),
            )?;
        }
        // An HTML5 drag source hands Chrome its payload as `Input.dragIntercepted`; replay it as drag events.
        self.cdp.pump_until(Duration::from_millis(150), |m| {
            m["method"] == "Input.dragIntercepted"
        })?;
        let data = self
            .cdp
            .events
            .iter()
            .find(|m| m["method"] == "Input.dragIntercepted")
            .map(|m| m["params"]["data"].clone());
        let html5 = data.is_some();
        if let Some(d) = data {
            for t in ["dragEnter", "dragOver", "drop"] {
                self.cdp.call(
                    "Input.dispatchDragEvent",
                    json!({"type": t, "x": x1, "y": y1, "data": d}),
                )?;
            }
        }
        self.cdp
            .call("Input.dispatchMouseEvent", mv("mouseReleased", x1, y1, 0))?;
        self.cdp
            .call("Input.setInterceptDrags", json!({"enabled": false}))?;
        self.after_action()?;
        Ok(format!(
            "dragged ({x0:.0},{y0:.0}) -> ({x1:.0},{y1:.0}) as {}",
            if html5 {
                "an HTML5 drag-and-drop"
            } else {
                "a pointer drag (no dragstart)"
            }
        ))
    }
    async fn page_data(&mut self) -> Result<Vec<DataEntry>> {
        // A beat for response bodies still being read (the settle probe clears a request on headers).
        if mutated("no-data") {
            return Ok(Vec::new());
        }
        let v = self
            .page_eval("new Promise(function(r){setTimeout(function(){r(JSON.stringify((window.__mk&&window.__mk.d)||[]))},60)})")
            .await?;
        let rows: Vec<Value> = serde_json::from_str(&v).unwrap_or_default();
        Ok(rows
            .into_iter()
            .map(|r| DataEntry {
                url: r["url"].as_str().unwrap_or("").to_string(),
                method: r["method"].as_str().unwrap_or("GET").to_string(),
                status: r["status"].as_u64().unwrap_or(0) as u16,
                len: r["len"].as_u64().unwrap_or(0) as usize,
                body: r["body"].as_str().map(str::to_string),
            })
            .collect())
    }
    async fn page_eval(&mut self, js: &str) -> Result<String> {
        let r = self.cdp.call(
            "Runtime.evaluate",
            json!({"expression": js, "returnByValue": true, "awaitPromise": true}),
        )?;
        if let Some(e) = r.get("exceptionDetails") {
            bail!(
                "page script error: {}",
                e["exception"]["description"]
                    .as_str()
                    .or(e["text"].as_str())
                    .unwrap_or("exception")
            );
        }
        Ok(r["result"]["value"].as_str().unwrap_or("").to_string())
    }
    async fn page_eval_readonly(&mut self, js: &str) -> Result<String> {
        let r = self.cdp.call(
            "Runtime.evaluate",
            json!({"expression": js, "returnByValue": true, "awaitPromise": true, "throwOnSideEffect": true}),
        )?;
        if let Some(e) = r.get("exceptionDetails") {
            bail!(
                "evaluate refused or failed (read-only: no assignments, no DOM writes, no calls with side effects): {}",
                e["exception"]["description"]
                    .as_str()
                    .or(e["text"].as_str())
                    .unwrap_or("exception")
            );
        }
        let v = &r["result"];
        Ok(match v.get("value") {
            Some(Value::String(s)) => s.clone(),
            Some(x) => x.to_string(),
            None => v["description"].as_str().unwrap_or("undefined").to_string(),
        })
    }
    fn set_force(&mut self, on: bool) {
        self.force = on;
    }
    async fn click_at(&mut self, x: f32, y: f32) -> Result<String> {
        self.cdp.events.clear();
        self.cdp.exc.clear();
        for (t, cc) in [("mouseMoved", 0), ("mousePressed", 1), ("mouseReleased", 1)] {
            self.cdp.call("Input.dispatchMouseEvent", json!({"type": t, "x": x, "y": y, "button": "left", "buttons": if t == "mousePressed" { 1 } else { 0 }, "clickCount": cc}))?;
        }
        self.after_action()?;
        Ok(format!(
            "dispatched click at viewport ({x:.0},{y:.0}); no hit-test (at=)"
        ))
    }
    fn arm_dialog(&mut self, accept: bool, text: Option<String>) -> Result<()> {
        self.cdp.dialog_arm = Some((accept, text));
        Ok(())
    }
    async fn tabs(&mut self, action: &str, index: Option<usize>) -> Result<String> {
        self.reconcile_tabs()?;
        let now = self.page_targets()?;
        let line = |me: &CdpBackend| -> String {
            me.tabs
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let url = now
                        .iter()
                        .find(|n| &n.0 == t)
                        .map(|n| n.1.as_str())
                        .unwrap_or("?");
                    format!("{}{} {url}", if *t == me.cur { "* " } else { "  " }, i + 1)
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let pick = |me: &CdpBackend| -> Result<String> {
            let i = index.ok_or_else(|| anyhow!("tabs {action} needs `index` (1-based)"))?;
            me.tabs
                .get(i.wrapping_sub(1))
                .cloned()
                .ok_or_else(|| anyhow!("no tab {i}; there are {}", me.tabs.len()))
        };
        match action {
            "list" => {}
            "switch" => {
                let t = pick(self)?;
                self.attach(&t)?;
            }
            "close" => {
                let t = pick(self)?;
                if self.tabs.len() == 1 {
                    bail!("refusing to close the only tab");
                }
                self.cdp
                    .call_browser("Target.closeTarget", json!({"targetId": t}))?;
                self.tabs.retain(|x| *x != t);
                if t == self.cur {
                    let back = self.tabs[0].clone();
                    self.attach(&back)?;
                }
            }
            a => bail!("unknown tabs action {a:?}: list, switch, close"),
        }
        Ok(format!("tabs:\n{}", line(self)))
    }
    fn take_notes(&mut self) -> Vec<String> {
        let mut out: Vec<String> = std::mem::take(&mut self.tab_notes);
        out.extend(
            self.cdp
                .dialog_log
                .drain(..)
                .map(|d| format!("dialog: {d}")),
        );
        out.extend(self.cdp.downloads.drain(..).map(|d| match d {
            Ok(l) => l,
            Err(e) => format!("download failed: {e}"),
        }));
        out
    }
    async fn wait_download(&mut self, secs: u64) -> Vec<String> {
        let t0 = Instant::now();
        while self.cdp.downloads.is_empty() && t0.elapsed() < Duration::from_secs(secs) {
            let _ = self.cdp.pump_until(Duration::from_millis(250), |_| false);
        }
        self.take_notes()
    }
    async fn submit(&mut self, node: NodeId) -> Result<String> {
        let be = self.backend_of(node)?;
        let obj = self.object_for(be)?;
        self.call_on(&obj, "function(){this.focus();}", json!([]))?;
        self.cdp.events.clear();
        for (t, extra) in [
            ("rawKeyDown", json!({})),
            ("char", json!({"text": "\r"})),
            ("keyUp", json!({})),
        ] {
            let mut p = json!({"type": t, "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "nativeVirtualKeyCode": 13});
            if let (Some(o), Some(e)) = (p.as_object_mut(), extra.as_object()) {
                o.extend(e.clone());
            }
            self.cdp.call("Input.dispatchKeyEvent", p)?;
        }
        self.after_action()?;
        Ok("pressed Enter in the field".into())
    }
    fn node_facts(&mut self, node: NodeId) -> Option<manuk_agent::NodeFacts> {
        let be = self.backend_of(node).ok()?;
        let obj = self.object_for(be).ok()?;
        let v = self.call_on(&obj, "function(){const l=s=>s?s.toLowerCase():null;const a=this.closest&&this.closest('a[href]');const f=this.form||(this.closest&&this.closest('form'));return {tag:this.tagName.toLowerCase(),type:this.getAttribute('type'),ac:this.getAttribute('autocomplete'),name:this.getAttribute('name'),dl:!!(a&&a.hasAttribute('download')),href:a?a.href:null,fm:f?(f.getAttribute('method')||'get').toLowerCase():null,fa:f?f.action:null};}", json!([])).ok()?;
        let s = |k: &str| v[k].as_str().map(String::from);
        Some(manuk_agent::NodeFacts {
            tag: s("tag")?,
            input_type: s("type").map(|t| t.to_ascii_lowercase()),
            autocomplete: s("ac").map(|t| t.to_ascii_lowercase()),
            name: s("name"),
            href: s("href"),
            form_method: s("fm"),
            form_action: s("fa"),
            download: v["dl"].as_bool().unwrap_or(false),
        })
    }
    fn page_text(&self) -> Result<String> {
        Ok(self.text.clone())
    }
    fn shield(&self) -> Result<Option<Shield>> {
        if mutated("no-taint") {
            return Ok(None);
        }
        Ok(Some(self.built()?.shield.clone()))
    }
    fn links(&self) -> Result<Vec<(String, String)>> {
        Ok(self.built()?.links.clone())
    }
    fn screenshot_png(&mut self) -> Result<Vec<u8>> {
        if mutated("no-screenshot") {
            bail!("screenshot is not implemented on the CDP arm");
        }
        let r = self
            .cdp
            .call("Page.captureScreenshot", json!({"format": "png"}))?;
        let b64 = r["data"]
            .as_str()
            .ok_or_else(|| anyhow!("Page.captureScreenshot returned no data"))?;
        base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| anyhow!("screenshot payload is not base64: {e}"))
    }
    fn export_storage_state(&mut self) -> Result<Value> {
        let cs = self.cdp.call("Network.getAllCookies", json!({}))?;
        let cookies: Vec<Value> = cs["cookies"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|c| {
                        let ss = match c["sameSite"].as_str() {
                            Some("Strict") => "Strict",
                            Some("Lax") => "Lax",
                            _ => "None",
                        };
                        let exp = if c["session"].as_bool().unwrap_or(false) {
                            -1.0
                        } else {
                            c["expires"].as_f64().unwrap_or(-1.0)
                        };
                        json!({"name": c["name"], "value": c["value"], "domain": c["domain"],
                               "path": c["path"], "expires": exp, "httpOnly": c["httpOnly"],
                               "secure": c["secure"], "sameSite": ss})
                    })
                    .collect()
            })
            .unwrap_or_default();
        // The page's own origin live; every other origin this session loaded from its last snapshot (`current-origin-only` mutant: the old single-origin export).
        let ls = self.eval("JSON.stringify({o:location.origin,l:Object.keys(localStorage).map(k=>({name:k,value:localStorage.getItem(k)}))})");
        let mut origins = Vec::new();
        let mut here = String::new();
        if let Ok(v) = ls {
            let v: Value = serde_json::from_str(v.as_str().unwrap_or("{}")).unwrap_or_default();
            if let (Some(o), Some(l)) = (v["o"].as_str(), v["l"].as_array()) {
                here = o.to_string();
                if o != "null" && !l.is_empty() {
                    origins.push(json!({"origin": o, "localStorage": l}));
                }
            }
        }
        if !mutated("current-origin-only") {
            for (o, l) in &self.ls_snap {
                if *o != here && !l.is_empty() {
                    origins.push(json!({"origin": o, "localStorage": l}));
                }
            }
        }
        Ok(json!({"cookies": cookies, "origins": origins}))
    }
    fn import_storage_state(&mut self, state: &Value) -> Result<(usize, usize)> {
        let mut nc = 0;
        if let Some(cs) = state["cookies"].as_array() {
            for c in cs {
                let mut p = json!({"name": c["name"], "value": c["value"], "domain": c["domain"],
                                   "path": c["path"], "httpOnly": c["httpOnly"],
                                   "secure": c["secure"], "sameSite": c["sameSite"]});
                if c["expires"].as_f64().is_some_and(|e| e > 0.0) {
                    p["expires"] = c["expires"].clone();
                }
                let r = self.cdp.call("Network.setCookie", p)?;
                if r["success"].as_bool().unwrap_or(true) {
                    nc += 1;
                }
            }
        }
        // The page's own origin is written through the page, any other through DOMStorage.
        let here = self
            .eval("location.origin")
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default();
        let mut nl = 0;
        for o in state["origins"].as_array().into_iter().flatten() {
            let origin = o["origin"].as_str().unwrap_or("");
            let items: Vec<(&str, &str)> = o["localStorage"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|kv| {
                    (
                        kv["name"].as_str().unwrap_or(""),
                        kv["value"].as_str().unwrap_or(""),
                    )
                })
                .collect();
            if origin != here {
                if mutated("current-origin-only") || !origin.starts_with("http") || items.is_empty()
                {
                    continue;
                }
                // Chrome can't write storage for an origin with no frame: seed it when it next loads.
                let src = format!(
                    "if(location.origin=={}){{try{{for(const [k,v] of {})localStorage.setItem(k,v)}}catch(e){{}}}}",
                    serde_json::to_string(origin)?,
                    serde_json::to_string(&items)?
                );
                let r = self.cdp.call(
                    "Page.addScriptToEvaluateOnNewDocument",
                    json!({"source": src}),
                )?;
                if let Some(id) = r["identifier"].as_str() {
                    self.ls_pending.insert(origin.to_string(), id.to_string());
                }
                nl += items.len();
                continue;
            }
            for (k, v) in items {
                self.eval(&format!(
                    "localStorage.setItem({},{});0",
                    serde_json::to_string(k)?,
                    serde_json::to_string(v)?
                ))?;
                nl += 1;
            }
        }
        Ok((nc, nl))
    }
    fn reset_storage(&mut self) {
        let _ = self.eval("localStorage.clear();sessionStorage.clear();0");
    }
    /// W3.16: a secret now exists. Fetch (URL, headers, body of every request incl. beacons) and the
    /// WebSocket send wrapper are armed from here on, in this document and every later one.
    fn arm_egress(&mut self) {
        if self.egress_armed || mutated("no-secret-guard") {
            return;
        }
        self.egress_armed = true;
        let _ = self
            .cdp
            .call("Fetch.enable", json!({"patterns": [{"urlPattern": "*"}]}));
        let _ = self
            .cdp
            .call("Runtime.addBinding", json!({"name": "__mkEgress"}));
        let _ = self.cdp.call(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({"source": ws_secret_guard()}),
        );
        let _ = self.eval(&format!("{};0", ws_secret_guard()));
    }
}

#[cfg(test)]
mod pointer_flag_tests {
    use super::chrome_args;

    #[test]
    fn headless_reports_fine_pointer_and_hover() {
        let a = chrome_args(false);
        let f = a
            .iter()
            .find(|x| x.starts_with("--blink-settings="))
            .expect("blink-settings");
        assert!(f.contains("primaryPointerType=4") && f.contains("primaryHoverType=2"));
    }
}

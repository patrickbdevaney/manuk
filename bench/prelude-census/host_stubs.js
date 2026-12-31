// FL.D1.1.c: what the host (dom_bindings.rs and the earlier preludes) provides before a prelude runs, so a
// prelude's body executes and what still fails is the engine. Shapes only: nothing here behaves like a DOM.
// Each `//@name` line starts a block that `census.py --drop-stub name` removes.
//@window
globalThis.window = globalThis; globalThis.self = globalThis;
//@interfaces
(function () {
  function iface(name, parent) {
    var C = function () {};
    if (parent) { C.prototype = Object.create(parent.prototype); }
    Object.defineProperty(C.prototype, 'constructor', { value: C, writable: true, configurable: true });
    globalThis[name] = C;
    return C;
  }
  var ET = iface('EventTarget'), N = iface('Node', ET), E = iface('Element', N);
  var H = iface('HTMLElement', E);
  iface('SVGElement', E);
  iface('Document', N); iface('DocumentFragment', N); iface('DocumentType', N); iface('Attr', N);
  var CD = iface('CharacterData', N); iface('Text', CD); iface('Comment', CD);
  iface('HTMLDocument', globalThis.Document); iface('HTMLIFrameElement', H); iface('HTMLInputElement', H);
  iface('HTMLMediaElement', H); iface('HTMLVideoElement', globalThis.HTMLMediaElement); iface('Window', ET);
})();
//@document
globalThis.document = (function () {
  function node(proto, type, name) {
    var n = Object.create(proto);
    n.nodeType = type; n.nodeName = name; n.tagName = name; n.childNodes = []; n.children = []; n.parentNode = null;
    n.style = {}; n.ownerDocument = null;
    n.getAttribute = function () { return null; }; n.setAttribute = function () {}; n.hasAttribute = function () { return false; };
    n.removeAttribute = function () {}; n.getAttributeNames = function () { return []; };
    n.appendChild = function (c) { return c; }; n.removeChild = function (c) { return c; }; n.insertBefore = function (c) { return c; };
    n.addEventListener = function () {}; n.removeEventListener = function () {};
    n.querySelector = function () { return null; }; n.querySelectorAll = function () { return []; };
    n.getElementsByTagName = function () { return []; };
    return n;
  }
  var dp = Object.create(HTMLDocument.prototype);
  var d = node(dp, 9, '#document');
  d.documentElement = node(HTMLElement.prototype, 1, 'HTML');
  d.head = node(HTMLElement.prototype, 1, 'HEAD');
  d.body = node(HTMLElement.prototype, 1, 'BODY');
  d.createElement = function (t) { var e = node(HTMLElement.prototype, 1, String(t).toUpperCase()); e.ownerDocument = d; return e; };
  d.createElementNS = function (ns, t) { return d.createElement(t); };
  d.createTextNode = function (s) { var t = node(Text.prototype, 3, '#text'); t.data = String(s); return t; };
  d.getElementById = function () { return null; };
  d.defaultView = globalThis;
  return d;
})();
//@location
globalThis.location = { href: 'about:blank', protocol: 'about:', host: '', hostname: '', port: '', pathname: 'blank', search: '', hash: '', origin: 'null' };
//@navigator
globalThis.navigator = { userAgent: 'manuk', language: 'en-US', languages: ['en-US'], platform: 'Linux x86_64' };
//@console
globalThis.console = { log: function () {}, warn: function () {}, error: function () {}, info: function () {}, debug: function () {} };
//@wpv
// the per-document values the Rust install step hands the window prelude (dom_bindings.rs `wpv`)
globalThis.__wpv = { ua: 'manuk', platform: 'Linux x86_64', uaver: '1', uafullver: '1.0.0', uachplatform: 'Linux', uaarch: 'x86', url: 'about:blank' };

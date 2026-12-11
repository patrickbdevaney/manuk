// Minimal headless-reader DOM over a handful of natives (W7.T2.a). Intentionally small: the node's point is
// to measure what a reader needs, not to ship a DOM.
var __vnow = 0, __timers = [], __seq = 0, __ls = {};
var window = globalThis, self = globalThis;
var __W = {};
function __wrap(id) {
  if (id < 0) return null;
  if (__W[id]) return __W[id];
  var o = new Node(id); __W[id] = o; return o;
}
function Node(id) { this.__id = id; }
Node.prototype = {
  get textContent() { return __gettext(this.__id); },
  set textContent(s) { __settext(this.__id, String(s)); },
  get id() { return __getattr(this.__id, 'id') || ''; },
  set id(v) { __setattr(this.__id, 'id', String(v)); },
  get className() { return __getattr(this.__id, 'class') || ''; },
  set className(v) { __setattr(this.__id, 'class', String(v)); },
  get tagName() { return __tag(this.__id).toUpperCase(); },
  getAttribute: function (n) { var v = __getattr(this.__id, n); return v === undefined ? null : v; },
  setAttribute: function (n, v) { __setattr(this.__id, String(n), String(v)); },
  appendChild: function (c) { __append(this.__id, c.__id); return c; },
  get children() { var s = __kids(this.__id); return s === '' ? [] : s.split(',').map(function (x) { return __wrap(+x); }); },
  insertRow: function () {
    var tb = null, ks = this.children;
    for (var i = 0; i < ks.length; i++) if (ks[i].tagName === 'TBODY') tb = ks[i];
    if (!tb) { tb = document.createElement('tbody'); this.appendChild(tb); }
    var tr = document.createElement('tr'); tb.appendChild(tr); return tr;
  },
  insertCell: function () { var td = document.createElement('td'); this.appendChild(td); return td; },
  get rows() { var s = __bytag(this.__id, 'tr'); return s === '' ? [] : s.split(',').map(function (x) { return __wrap(+x); }); },
  addEventListener: function () {}
};
var document = {
  getElementById: function (i) { return __wrap(__gid(String(i))); },
  createElement: function (t) { return __wrap(__create(String(t).toLowerCase())); },
  createTextNode: function (t) { return __wrap(__ctext(String(t))); },
  get body() { return __wrap(__first('body')); },
  get documentElement() { return __wrap(__first('html')); },
  addEventListener: function () {}
};
function __timer(fn, ms, rep) { var id = ++__seq; __timers.push({ id: id, at: __vnow + Math.max(0, +ms || 0), fn: fn, n: __seq }); return id; }
function setTimeout(fn, ms) { return __timer(fn, ms); }
function clearTimeout(id) { __timers = __timers.filter(function (t) { return t.id !== id; }); }
function requestAnimationFrame(fn) { return __timer(function () { fn(__vnow); }, 16 - (__vnow % 16)); }
function queueMicrotask(fn) { Promise.resolve().then(fn); }
// Returns true if a timer ran.
function __step() {
  if (!__timers.length) return false;
  __timers.sort(function (a, b) { return a.at - b.at || a.n - b.n; });
  var t = __timers.shift(); if (t.at > __vnow) __vnow = t.at;
  try { t.fn(); } catch (e) { __log('timer error: ' + e); }
  return true;
}
var performance = { now: function () { return __vnow; } };
var navigator = { language: 'en-US', userAgent: 'manuk-boa-reader' };
var localStorage = {
  getItem: function (k) { return k in __ls ? __ls[k] : null; },
  setItem: function (k, v) { __ls[k] = String(v); }
};
function __resp(txt) { return { ok: txt !== null, status: txt === null ? 404 : 200, text: function () { return Promise.resolve(txt); }, json: function () { return Promise.resolve(JSON.parse(txt)); } }; }
function fetch(u) { return Promise.resolve(__resp(__readfile(String(u)))); }
function XMLHttpRequest() {}
XMLHttpRequest.prototype = {
  open: function (m, u) { this.u = u; },
  send: function () { var self = this; var t = __readfile(String(this.u)); __timer(function () { self.responseText = t === null ? '' : t; self.status = t === null ? 404 : 200; if (self.onload) self.onload(); }, 1); }
};

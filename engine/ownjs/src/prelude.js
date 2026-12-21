(function () {
  var G = globalThis;
  function def(o, name, f) { Object.defineProperty(o, name, { value: f, writable: true, enumerable: false, configurable: true }); }
  function defs(o, table) { for (var k in table) { def(o, k, table[k]); } }

  // ---- Array iteration helpers (reduce/reduceRight are native: they must tell "no initial value" apart) ----
  defs(Array.prototype, {
    forEach: function (fn, t) { for (var i = 0; i < this.length; i++) { fn.call(t, this[i], i, this); } },
    map: function (fn, t) { var r = []; for (var i = 0; i < this.length; i++) { r.push(fn.call(t, this[i], i, this)); } return r; },
    filter: function (fn, t) { var r = []; for (var i = 0; i < this.length; i++) { var x = this[i]; if (fn.call(t, x, i, this)) { r.push(x); } } return r; },
    some: function (fn, t) { for (var i = 0; i < this.length; i++) { if (fn.call(t, this[i], i, this)) { return true; } } return false; },
    every: function (fn, t) { for (var i = 0; i < this.length; i++) { if (!fn.call(t, this[i], i, this)) { return false; } } return true; },
    find: function (fn, t) { for (var i = 0; i < this.length; i++) { if (fn.call(t, this[i], i, this)) { return this[i]; } } return undefined; },
    findIndex: function (fn, t) { for (var i = 0; i < this.length; i++) { if (fn.call(t, this[i], i, this)) { return i; } } return -1; },
    fill: function (v) { for (var i = 0; i < this.length; i++) { this[i] = v; } return this; }
  });
  def(Array, 'from', function (x, fn, t) {
    var src;
    if (x === undefined || x === null) { throw new TypeError(x + ' is not iterable'); }
    if (typeof x === 'string') { src = x.split(''); }
    else if (Array.isArray(x)) { src = x.slice(); }
    else if (typeof x._list === 'function') { src = x._list(); }
    else { src = []; var n = x.length | 0; for (var i = 0; i < n; i++) { src.push(x[i]); } }
    return fn ? src.map(fn, t) : src;
  });
  def(Object, 'fromEntries', function (list) {
    var o = {}; var src = Array.isArray(list) ? list : list._list();
    for (var i = 0; i < src.length; i++) { o[src[i][0]] = src[i][1]; }
    return o;
  });

  // ---- Symbol: string-backed (typeof is 'string'; uniqueness holds, property keys work) ----
  var symN = 0;
  var registry = {};
  function Symbol(desc) { symN++; return '@@sym:' + symN + ':' + (desc === undefined ? '' : desc); }
  def(Symbol, 'for', function (k) { if (!(k in registry)) { registry[k] = '@@sym:for:' + k; } return registry[k]; });
  def(Symbol, 'keyFor', function (s) { for (var k in registry) { if (registry[k] === s) { return k; } } return undefined; });
  var wk = ['iterator', 'asyncIterator', 'hasInstance', 'toPrimitive', 'toStringTag', 'species', 'isConcatSpreadable', 'unscopables', 'match', 'replace', 'search', 'split'];
  for (var wi = 0; wi < wk.length; wi++) { def(Symbol, wk[wi], '@@' + wk[wi]); }
  def(G, 'Symbol', Symbol);

  // ---- Map / Set / WeakMap / WeakSet (insertion ordered; primitive keys hashed, object keys scanned) ----
  var TOMB = {};
  function pk(k) { var t = typeof k; return (t === 'object' || t === 'function') ? null : t + ':' + k; }
  function mapInit(m) {
    def(m, '_k', []); def(m, '_v', []); def(m, '_i', Object.create(null)); def(m, '_n', 0); def(m, '_dead', 0);
  }
  function mapFind(m, k) {
    var p = pk(k);
    if (p !== null) { var i = m._i[p]; return i === undefined ? -1 : i; }
    var ks = m._k;
    for (var j = 0; j < ks.length; j++) { if (ks[j] === k) { return j; } }
    return -1;
  }
  function mapCompact(m) {
    var ks = [], vs = [], idx = Object.create(null);
    for (var i = 0; i < m._k.length; i++) {
      if (m._k[i] !== TOMB) {
        var p = pk(m._k[i]);
        if (p !== null) { idx[p] = ks.length; }
        ks.push(m._k[i]); vs.push(m._v[i]);
      }
    }
    m._k = ks; m._v = vs; m._i = idx; m._dead = 0;
  }
  function Map(init) {
    mapInit(this);
    if (init !== undefined && init !== null) {
      var src = Array.isArray(init) ? init : init._list();
      for (var i = 0; i < src.length; i++) { this.set(src[i][0], src[i][1]); }
    }
  }
  defs(Map.prototype, {
    get: function (k) { var i = mapFind(this, k); return i < 0 ? undefined : this._v[i]; },
    has: function (k) { return mapFind(this, k) >= 0; },
    set: function (k, v) {
      if (k === 0) { k = 0; }
      var i = mapFind(this, k);
      if (i >= 0) { this._v[i] = v; return this; }
      var p = pk(k);
      if (p !== null) { this._i[p] = this._k.length; }
      this._k.push(k); this._v.push(v); this._n++;
      return this;
    },
    'delete': function (k) {
      var i = mapFind(this, k);
      if (i < 0) { return false; }
      var p = pk(k);
      if (p !== null) { delete this._i[p]; }
      this._k[i] = TOMB; this._v[i] = undefined; this._n--; this._dead++;
      if (this._dead > 32 && this._dead > this._n) { mapCompact(this); }
      return true;
    },
    clear: function () { mapInit(this); },
    forEach: function (fn, t) {
      for (var i = 0; i < this._k.length; i++) { if (this._k[i] !== TOMB) { fn.call(t, this._v[i], this._k[i], this); } }
    },
    keys: function () { var r = []; for (var i = 0; i < this._k.length; i++) { if (this._k[i] !== TOMB) { r.push(this._k[i]); } } return r; },
    values: function () { var r = []; for (var i = 0; i < this._k.length; i++) { if (this._k[i] !== TOMB) { r.push(this._v[i]); } } return r; },
    entries: function () { var r = []; for (var i = 0; i < this._k.length; i++) { if (this._k[i] !== TOMB) { r.push([this._k[i], this._v[i]]); } } return r; },
    _list: function () { return this.entries(); }
  });
  Object.defineProperty(Map.prototype, 'size', { get: function () { return this._n; }, enumerable: false, configurable: true });
  def(G, 'Map', Map);

  function Set(init) {
    def(this, '_m', new Map());
    if (init !== undefined && init !== null) {
      var src = Array.isArray(init) ? init : (typeof init === 'string' ? init.split('') : init._list());
      for (var i = 0; i < src.length; i++) { this._m.set(src[i], src[i]); }
    }
  }
  defs(Set.prototype, {
    add: function (v) { this._m.set(v, v); return this; },
    has: function (v) { return this._m.has(v); },
    'delete': function (v) { return this._m['delete'](v); },
    clear: function () { this._m.clear(); },
    forEach: function (fn, t) { var s = this; this._m.forEach(function (v, k) { fn.call(t, k, k, s); }); },
    values: function () { return this._m.keys(); },
    keys: function () { return this._m.keys(); },
    entries: function () { var r = this._m.keys(); for (var i = 0; i < r.length; i++) { r[i] = [r[i], r[i]]; } return r; },
    _list: function () { return this._m.keys(); }
  });
  Object.defineProperty(Set.prototype, 'size', { get: function () { return this._m._n; }, enumerable: false, configurable: true });
  def(G, 'Set', Set);

  function checkKey(k) { if (k === null || (typeof k !== 'object' && typeof k !== 'function')) { throw new TypeError('Invalid value used as weak map key'); } }
  function WeakMap() { def(this, '_m', new Map()); }
  defs(WeakMap.prototype, {
    get: function (k) { return this._m.get(k); },
    has: function (k) { return this._m.has(k); },
    set: function (k, v) { checkKey(k); this._m.set(k, v); return this; },
    'delete': function (k) { return this._m['delete'](k); }
  });
  def(G, 'WeakMap', WeakMap);
  function WeakSet() { def(this, '_m', new Map()); }
  defs(WeakSet.prototype, {
    has: function (k) { return this._m.has(k); },
    add: function (k) { checkKey(k); this._m.set(k, true); return this; },
    'delete': function (k) { return this._m['delete'](k); }
  });
  def(G, 'WeakSet', WeakSet);

  // ---- Reflect (Proxy is not implemented: see FL.D1.1.a.e.a) ----
  var Reflect = {};
  defs(Reflect, {
    ownKeys: function (o) { return Object.getOwnPropertyNames(o); },
    has: function (o, k) { return k in o; },
    get: function (o, k) { return o[k]; },
    set: function (o, k, v) { o[k] = v; return true; },
    getPrototypeOf: function (o) { return Object.getPrototypeOf(o); },
    setPrototypeOf: function (o, p) { Object.setPrototypeOf(o, p); return true; },
    defineProperty: function (o, k, d) { try { Object.defineProperty(o, k, d); return true; } catch (e) { return false; } },
    getOwnPropertyDescriptor: function (o, k) { return Object.getOwnPropertyDescriptor(o, k); },
    deleteProperty: function (o, k) { return delete o[k]; },
    apply: function (f, t, a) { return f.apply(t, a); },
    construct: function (F, a) {
      var o = Object.create(F.prototype); var r = F.apply(o, a);
      return (r !== null && (typeof r === 'object' || typeof r === 'function')) ? r : o;
    }
  });
  def(G, 'Reflect', Reflect);
})();

(function () {
  "use strict";
  var G = globalThis;
  function def(o, name, f) { Object.defineProperty(o, name, { value: f, writable: true, enumerable: false, configurable: true }); }
  function defs(o, table) { for (var k in table) { def(o, k, table[k]); } }

  // ---- RegExp (matching is native: regex.rs; %source / %flags are the object's internal slots) ----
  var reCheck = G['%reCheck'], reExec = G['%reExec'], reAll = G['%reAll'], reSplit = G['%reSplit'], reExpand = G['%reExpand'];
  function RegExp(pattern, flags) {
    var src, fl;
    if (pattern instanceof RegExp) {
      if (!(this instanceof RegExp) && flags === undefined) { return pattern; }
      src = pattern['%source']; fl = flags === undefined ? pattern['%flags'] : String(flags);
    } else {
      src = pattern === undefined ? '' : String(pattern); fl = flags === undefined ? '' : String(flags);
    }
    if (!(this instanceof RegExp)) { return new RegExp(src, fl); }
    reCheck(src, fl);
    if (src === '') { src = '(?:)'; }
    else { var parts = src.split('\\/'); for (var i = 0; i < parts.length; i++) { parts[i] = parts[i].split('/').join('\\/').split('\n').join('\\n'); } src = parts.join('\\/'); }
    def(this, '%source', src); def(this, '%flags', fl); def(this, 'lastIndex', 0);
  }
  def(G, 'RegExp', RegExp);
  def(G, '%RegExp', RegExp);
  function has(re, c) { return re['%flags'].indexOf(c) >= 0; }
  function getter(name, get) { Object.defineProperty(RegExp.prototype, name, { get: get, enumerable: false, configurable: true }); }
  getter('source', function () { return this['%source']; });
  getter('flags', function () { var r = ''; var all = 'gimsuy'; for (var i = 0; i < 6; i++) { if (has(this, all.charAt(i))) { r = r + all.charAt(i); } } return r; });
  getter('global', function () { return has(this, 'g'); });
  getter('ignoreCase', function () { return has(this, 'i'); });
  getter('multiline', function () { return has(this, 'm'); });
  getter('dotAll', function () { return has(this, 's'); });
  getter('unicode', function () { return has(this, 'u'); });
  getter('sticky', function () { return has(this, 'y'); });
  function result(row, s) {
    var a = row.slice(2);
    a.index = row[0]; a.input = s; a.groups = undefined;
    return a;
  }
  // returns the raw [index, end, groups...] row and maintains lastIndex
  function step(re, s) {
    if (!(re instanceof RegExp)) { throw new TypeError('RegExp method called on an incompatible receiver'); }
    var moving = has(re, 'g') || has(re, 'y');
    var r = reExec(re['%source'], re['%flags'], s, moving ? re.lastIndex : 0);
    if (moving) { re.lastIndex = r === null ? 0 : r[1]; }
    return r;
  }
  defs(RegExp.prototype, {
    exec: function (str) { var s = String(str); var r = step(this, s); return r === null ? null : result(r, s); },
    test: function (str) { return step(this, String(str)) !== null; },
    toString: function () { return '/' + this['%source'] + '/' + this['%flags']; }
  });
  function allRows(re, s) { re.lastIndex = 0; return reAll(re['%source'], re['%flags'], s); }
  def(G, '%reReplace', function (str, p, rep) {
    var s = String(str);
    if (!(p instanceof RegExp)) { return s.replace(String(p), rep); }
    var fn = typeof rep === 'function';
    var text = fn ? '' : String(rep);
    var rows, tail;
    if (has(p, 'g')) {
      rows = allRows(p, s); tail = rows.pop();
    } else {
      var r = step(p, s);
      if (r === null) { return s; }
      tail = s.slice(r[1]);
      var pre = s.slice(0, r[0]);
      r[1] = pre; rows = [r];
    }
    var out = [];
    for (var i = 0; i < rows.length; i++) {
      var row = rows[i];
      out.push(row[1]);
      if (fn) {
        var args = row.slice(2); args.push(row[0]); args.push(s);
        out.push(String(rep.apply(undefined, args)));
      } else {
        out.push(reExpand(text, row, s));
      }
    }
    out.push(tail);
    return out.join('');
  });
  def(G, '%reSplit', function (str, p, limit) {
    var s = String(str);
    if (!(p instanceof RegExp)) { return s.split(String(p)); }
    return reSplit(p['%source'], p['%flags'], s, limit);
  });
  function toRe(p, flags) { return p instanceof RegExp ? p : new RegExp(p, flags); }
  defs(String.prototype, {
    match: function (p) {
      var s = String(this), re = toRe(p);
      if (!has(re, 'g')) { return re.exec(s); }
      var rows = allRows(re, s); rows.pop();
      if (rows.length === 0) { return null; }
      var out = []; for (var i = 0; i < rows.length; i++) { out.push(rows[i][2]); }
      return out;
    },
    // returns an array's iterator over precomputed rows
    matchAll: function (p) {
      var s = String(this);
      if (p instanceof RegExp && !has(p, 'g')) { throw new TypeError('matchAll must be called with a global RegExp'); }
      var re = toRe(p, 'g');
      var rows = reAll(re['%source'], re['%flags'], s); rows.pop();
      var out = []; for (var i = 0; i < rows.length; i++) { var a = rows[i].slice(2); a.index = rows[i][0]; a.input = s; a.groups = undefined; out.push(a); }
      return out[Symbol.iterator]();
    },
    search: function (p) { var re = toRe(p); var r = reExec(re['%source'], re['%flags'], String(this), 0); return r === null ? -1 : r[0]; },
    replaceAll: function (p, rep) {
      var s = String(this);
      if (p instanceof RegExp) {
        if (!has(p, 'g')) { throw new TypeError('replaceAll must be called with a global RegExp'); }
        return s.replace(p, rep);
      }
      var esc = String(p).replace(/[\\^$.*+?()[\]{}|\/]/g, '\\$&');
      return s.replace(new RegExp(esc, 'g'), rep);
    }
  });

  // ---- Map / Set / WeakMap / WeakSet (insertion ordered; primitive keys hashed, object keys scanned) ----
  var TOMB = {};
  function pk(k) { var t = typeof k; return (t === 'object' || t === 'function' || t === 'symbol') ? null : t + ':' + k; }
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
    forward(m, ks, vs);
    m._k = ks; m._v = vs; m._i = idx; m._dead = 0;
  }
  // live iterators holding the old arrays move to the new ones at the same live position
  function forward(m, ks, vs) { def(m._k, 'forward', ks); def(m._k, 'forwardValues', vs); }
  var iteratorProto = Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]()));
  // the names `with (array)` does not capture
  var unscopables = Object.create(null);
  ['at', 'copyWithin', 'entries', 'fill', 'find', 'findIndex', 'findLast', 'findLastIndex', 'flat', 'flatMap', 'includes',
    'keys', 'toReversed', 'toSorted', 'toSpliced', 'values'].forEach(function (n) { unscopables[n] = true; });
  Object.defineProperty(Array.prototype, Symbol.unscopables, { value: unscopables, configurable: true });
  function tag(o, name) { Object.defineProperty(o, Symbol.toStringTag, { value: name, configurable: true }); }
  // kind 0 = keys, 1 = values, 2 = entries
  function collectionIterator(name) {
    var proto = Object.create(iteratorProto);
    defs(proto, {
      next: function () {
        if (this === null || typeof this !== 'object' || Object.getPrototypeOf(this) !== proto || this === proto) {
          throw new TypeError('next method called on an incompatible receiver');
        }
        var k = this._k;
        if (k === undefined) { return { value: undefined, done: true }; }
        var v = this._v, i = this._at;
        while (k.forward !== undefined) {
          var live = 0;
          for (var j = 0; j < i; j++) { if (k[j] !== TOMB) { live++; } }
          i = live; v = k.forwardValues; k = k.forward;
        }
        while (i < k.length && k[i] === TOMB) { i++; }
        if (i >= k.length) { this._k = undefined; return { value: undefined, done: true }; }
        this._k = k; this._v = v; this._at = i + 1;
        return { value: this._kind === 0 ? k[i] : this._kind === 1 ? v[i] : [k[i], v[i]], done: false };
      }
    });
    tag(proto, name);
    return function (m, kind) {
      var it = Object.create(proto);
      def(it, '_k', m._k); def(it, '_v', m._v); def(it, '_at', 0); def(it, '_kind', kind);
      return it;
    };
  }
  var own = Object.prototype.hasOwnProperty;
  function brand(o, slot) {
    if (o === null || typeof o !== 'object' || !own.call(o, slot)) { throw new TypeError('method called on an incompatible receiver'); }
    return o;
  }
  var mapIterator = collectionIterator('Map Iterator');
  var setIterator = collectionIterator('Set Iterator');
  // AddEntriesFromIterable and friends: a throwing adder closes the iterator (for-of does that)
  function fill(target, init, adderName, entries) {
    if (init === undefined || init === null) { return; }
    var adder = target[adderName];
    if (typeof adder !== 'function') { throw new TypeError(adderName + ' is not a function'); }
    for (var e of init) {
      if (!entries) { adder.call(target, e); continue; }
      if (e === null || (typeof e !== 'object' && typeof e !== 'function')) { throw new TypeError('Iterator value is not an entry object'); }
      adder.call(target, e[0], e[1]);
    }
  }
  function Map(init) {
    mapInit(this);
    fill(this, init, 'set', true);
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
    clear: function () {
      var k = this._k, v = this._v;
      for (var i = 0; i < k.length; i++) { k[i] = TOMB; }
      mapInit(this);
      def(k, 'forward', this._k); def(k, 'forwardValues', this._v);
    },
    forEach: function (fn, t) {
      for (var i = 0; i < this._k.length; i++) { if (this._k[i] !== TOMB) { fn.call(t, this._v[i], this._k[i], this); } }
    },
    keys: function () { return mapIterator(brand(this, '_k'), 0); },
    values: function () { return mapIterator(brand(this, '_k'), 1); },
    entries: function () { return mapIterator(brand(this, '_k'), 2); }
  });
  def(Map.prototype, Symbol.iterator, Map.prototype.entries);
  tag(Map.prototype, 'Map');
  Object.defineProperty(Map.prototype, 'size', { get: function () { return this._n; }, enumerable: false, configurable: true });
  def(G, 'Map', Map);

  function Set(init) {
    def(this, '_m', new Map());
    fill(this, init, 'add', false);
  }
  defs(Set.prototype, {
    add: function (v) { this._m.set(v, v); return this; },
    has: function (v) { return this._m.has(v); },
    'delete': function (v) { return this._m['delete'](v); },
    clear: function () { this._m.clear(); },
    forEach: function (fn, t) { var s = this; this._m.forEach(function (v, k) { fn.call(t, k, k, s); }); },
    values: function () { return setIterator(brand(this, '_m')._m, 0); },
    entries: function () { return setIterator(brand(this, '_m')._m, 2); }
  });
  def(Set.prototype, 'keys', Set.prototype.values);
  def(Set.prototype, Symbol.iterator, Set.prototype.values);
  tag(Set.prototype, 'Set');
  Object.defineProperty(Set.prototype, 'size', { get: function () { return this._m._n; }, enumerable: false, configurable: true });
  def(G, 'Set', Set);

  function checkKey(k) { if (k === null || (typeof k !== 'object' && typeof k !== 'function')) { throw new TypeError('Invalid value used as weak map key'); } }
  function WeakMap(init) { def(this, '_m', new Map()); fill(this, init, 'set', true); }
  defs(WeakMap.prototype, {
    get: function (k) { return this._m.get(k); },
    has: function (k) { return this._m.has(k); },
    set: function (k, v) { checkKey(k); this._m.set(k, v); return this; },
    'delete': function (k) { return this._m['delete'](k); }
  });
  tag(WeakMap.prototype, 'WeakMap');
  def(G, 'WeakMap', WeakMap);
  function WeakSet(init) { def(this, '_m', new Map()); fill(this, init, 'add', false); }
  defs(WeakSet.prototype, {
    has: function (k) { return this._m.has(k); },
    add: function (k) { checkKey(k); this._m.set(k, true); return this; },
    'delete': function (k) { return this._m['delete'](k); }
  });
  tag(WeakSet.prototype, 'WeakSet');
  def(G, 'WeakSet', WeakSet);

  // ---- Reflect ----
  var construct = G['%construct'];
  var Reflect = {};
  defs(Reflect, {
    ownKeys: function (o) { return Object.getOwnPropertyNames(o).concat(Object.getOwnPropertySymbols(o)); },
    has: function (o, k) { return k in o; },
    get: function (o, k) { return o[k]; },
    set: function (o, k, v) { o[k] = v; return true; },
    getPrototypeOf: function (o) { return Object.getPrototypeOf(o); },
    setPrototypeOf: function (o, p) { Object.setPrototypeOf(o, p); return true; },
    defineProperty: function (o, k, d) { try { Object.defineProperty(o, k, d); return true; } catch (e) { return false; } },
    getOwnPropertyDescriptor: function (o, k) { return Object.getOwnPropertyDescriptor(o, k); },
    deleteProperty: function (o, k) { return delete o[k]; },
    apply: function (f, t, a) { return f.apply(t, a); },
    construct: function (F, a, nt) { return construct(F, a, arguments.length > 2 ? nt : F); }
  });
  tag(Reflect, 'Reflect');
  def(G, 'Reflect', Reflect);
})();

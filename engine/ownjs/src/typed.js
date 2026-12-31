// ArrayBuffer and the typed arrays (FL.J1.1). Storage and element access are native (typed.rs).
(function () {
  "use strict";
  var G = globalThis;
  var abInit = G['%abInit'], abLength = G['%abLength'], taInit = G['%taInit'], taInfo = G['%taInfo'];
  function def(o, name, f) { Object.defineProperty(o, name, { value: f, writable: true, enumerable: false, configurable: true }); }
  function getter(o, name, get) { Object.defineProperty(o, name, { get: get, enumerable: false, configurable: true }); }
  function ArrayBuffer(length) {
    if (new.target === undefined) { throw new TypeError("Constructor ArrayBuffer requires 'new'"); }
    return abInit(Reflect.construct(Object, [], new.target), length);
  }
  function abThis(o) { var n = abLength(o); if (n === undefined) { throw new TypeError('not an ArrayBuffer'); } return n; }
  getter(ArrayBuffer.prototype, 'byteLength', function () { return abThis(this); });
  Object.defineProperty(ArrayBuffer.prototype, Symbol.toStringTag, { value: 'ArrayBuffer', configurable: true });
  function rel(v, len, dflt) {
    if (v === undefined) { return dflt; }
    v = Math.trunc(+v) || 0;
    return v < 0 ? Math.max(len + v, 0) : Math.min(v, len);
  }
  def(ArrayBuffer.prototype, 'slice', function slice(begin, end) {
    var len = abThis(this), a = rel(begin, len, 0), b = rel(end, len, len);
    var out = new ArrayBuffer(Math.max(b - a, 0));
    var from = new Uint8Array(this), to = new Uint8Array(out);
    for (var i = a; i < b; i++) { to[i - a] = from[i]; }
    return out;
  });
  def(ArrayBuffer, 'isView', function isView(x) { return taInfo(x) !== undefined; });
  def(G, 'ArrayBuffer', ArrayBuffer);

  function TypedArray() { throw new TypeError('Abstract class TypedArray not directly constructable'); }
  var P = TypedArray.prototype;
  function info(o) { var i = taInfo(o); if (i === undefined) { throw new TypeError('this is not a typed array.'); } return i; }
  var SIZES = [1, 1, 1, 2, 2, 4, 4, 4, 8];
  var NAMES = ['Int8Array', 'Uint8Array', 'Uint8ClampedArray', 'Int16Array', 'Uint16Array', 'Int32Array', 'Uint32Array', 'Float32Array', 'Float64Array'];
  var CTORS = [];
  getter(P, 'length', function () { return info(this)[3]; });
  getter(P, 'byteLength', function () { var i = info(this); return i[3] * SIZES[i[0]]; });
  getter(P, 'byteOffset', function () { return info(this)[2]; });
  getter(P, 'buffer', function () { return info(this)[1]; });
  getter(P, Symbol.toStringTag, function () { var i = taInfo(this); return i === undefined ? undefined : NAMES[i[0]]; });
  var A = Array.prototype;
  var SHARED = ['every', 'some', 'forEach', 'indexOf', 'lastIndexOf', 'includes', 'reduce', 'reduceRight', 'find', 'findIndex', 'findLast', 'findLastIndex', 'join', 'reverse', 'fill', 'keys', 'values', 'entries', 'at', 'copyWithin', 'toLocaleString'];
  for (var s = 0; s < SHARED.length; s++) {
    (function (name) {
      var f = A[name];
      if (typeof f !== 'function') { return; }
      def(P, name, function () { info(this); return f.apply(this, arguments); });
    })(SHARED[s]);
  }
  def(P, Symbol.iterator, P.values);
  def(P, 'toString', A.toString);
  function like(o, n) { return new CTORS[info(o)[0]](n); }
  def(P, 'set', function set(source, offset) {
    var len = info(this)[3], at = offset === undefined ? 0 : Math.trunc(+offset) || 0;
    var src = taInfo(source) !== undefined ? A.slice.call(source) : Object(source);
    var n = src.length >>> 0;
    if (at < 0 || at + n > len) { throw new RangeError('offset is out of bounds'); }
    for (var i = 0; i < n; i++) { this[at + i] = src[i]; }
  });
  def(P, 'subarray', function subarray(begin, end) {
    var i = info(this), a = rel(begin, i[3], 0), b = rel(end, i[3], i[3]);
    return new CTORS[i[0]](i[1], i[2] + a * SIZES[i[0]], Math.max(b - a, 0));
  });
  def(P, 'slice', function slice(begin, end) {
    var len = info(this)[3], a = rel(begin, len, 0), b = rel(end, len, len);
    var out = like(this, Math.max(b - a, 0));
    for (var k = a; k < b; k++) { out[k - a] = this[k]; }
    return out;
  });
  def(P, 'map', function map(f, t) {
    var len = info(this)[3], out = like(this, len);
    for (var k = 0; k < len; k++) { out[k] = f.call(t, this[k], k, this); }
    return out;
  });
  def(P, 'filter', function filter(f, t) {
    var len = info(this)[3], kept = [];
    for (var k = 0; k < len; k++) { var v = this[k]; if (f.call(t, v, k, this)) { kept.push(v); } }
    var out = like(this, kept.length);
    for (var j = 0; j < kept.length; j++) { out[j] = kept[j]; }
    return out;
  });
  def(P, 'sort', function sort(cmp) {
    info(this);
    var v = A.slice.call(this);
    v.sort(cmp === undefined ? function (x, y) { return x !== x ? (y !== y ? 0 : 1) : y !== y ? -1 : x - y; } : cmp);
    for (var i = 0; i < v.length; i++) { this[i] = v[i]; }
    return this;
  });
  function make(kind) {
    var size = SIZES[kind];
    // one constructor body per kind; `name` is set below
    var C = function (a, offset, length) {
      if (new.target === undefined) { throw new TypeError("Constructor " + NAMES[kind] + " requires 'new'"); }
      var o = Reflect.construct(Object, [], new.target);
      if (a !== null && typeof a === 'object') {
        if (abLength(a) !== undefined) { return taInit(o, kind, a, offset === undefined ? 0 : offset, length); }
        var src = taInfo(a) === undefined && a[Symbol.iterator] !== undefined ? Array.from(a) : a;
        var n = src.length >>> 0;
        taInit(o, kind, new ArrayBuffer(n * size), 0, n);
        for (var i = 0; i < n; i++) { o[i] = src[i]; }
        return o;
      }
      var len = a === undefined ? 0 : +a;
      return taInit(o, kind, new ArrayBuffer((Math.trunc(len) || 0) * size), 0, undefined);
    };
    Object.defineProperty(C, 'name', { value: NAMES[kind], configurable: true });
    Object.setPrototypeOf(C, TypedArray);
    Object.setPrototypeOf(C.prototype, P);
    def(C, 'BYTES_PER_ELEMENT', size);
    def(C.prototype, 'BYTES_PER_ELEMENT', size);
    return C;
  }
  def(TypedArray, 'from', function from(src, f, t) {
    var v = Array.from(src, f, t), out = new this(v.length);
    for (var i = 0; i < v.length; i++) { out[i] = v[i]; }
    return out;
  });
  def(TypedArray, 'of', function of() {
    var out = new this(arguments.length);
    for (var i = 0; i < arguments.length; i++) { out[i] = arguments[i]; }
    return out;
  });
  for (var k = 0; k < 9; k++) { CTORS.push(make(k)); def(G, NAMES[k], CTORS[k]); }
  var Uint8Array = CTORS[1];
})();

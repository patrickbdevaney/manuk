// Date (FL.J1.1). The zone is always UTC: the browser pins TZ=UTC in deterministic mode. `%clock` is the host
// clock in ms. Parsing covers the ISO format and what `toString`/`toUTCString` print; other text is NaN.
(function () {
  "use strict";
  var G = globalThis, clock = G['%clock'];
  var DAY = 86400000, WD = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
  var MO = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
  function def(o, name, f) { Object.defineProperty(o, name, { value: f, writable: true, enumerable: false, configurable: true }); }
  function num(x) { return +x; }
  function int(x) { return x === 0 ? 0 : Math.trunc(x); }
  function daysFromCivil(y, m, d) {
    y -= m <= 2 ? 1 : 0;
    var era = Math.floor(y / 400), yoe = y - era * 400;
    var doy = Math.floor((153 * (m > 2 ? m - 3 : m + 9) + 2) / 5) + d - 1;
    var doe = yoe * 365 + Math.floor(yoe / 4) - Math.floor(yoe / 100) + doy;
    return era * 146097 + doe - 719468;
  }
  function civil(z) {
    z += 719468;
    var era = Math.floor(z / 146097), doe = z - era * 146097;
    var yoe = Math.floor((doe - Math.floor(doe / 1460) + Math.floor(doe / 36524) - Math.floor(doe / 146096)) / 365);
    var doy = doe - (365 * yoe + Math.floor(yoe / 4) - Math.floor(yoe / 100));
    var mp = Math.floor((5 * doy + 2) / 153), m = mp < 10 ? mp + 3 : mp - 9;
    return [yoe + era * 400 + (m <= 2 ? 1 : 0), m, doy - Math.floor((153 * mp + 2) / 5) + 1];
  }
  function makeTime(h, m, s, ms) {
    if (!isFinite(h) || !isFinite(m) || !isFinite(s) || !isFinite(ms)) { return NaN; }
    return int(h) * 3600000 + int(m) * 60000 + int(s) * 1000 + int(ms);
  }
  function makeDay(y, m, d) {
    if (!isFinite(y) || !isFinite(m) || !isFinite(d)) { return NaN; }
    var mi = int(m), ym = int(y) + Math.floor(mi / 12);
    if (Math.abs(ym) > 1e6) { return NaN; }
    return daysFromCivil(ym, ((mi % 12) + 12) % 12 + 1, 1) + int(d) - 1;
  }
  function clip(t) { return (!isFinite(t) || Math.abs(t) > 8.64e15) ? NaN : int(t) + 0; }
  function fromArgs(a) {
    var v = [NaN, 0, 1, 0, 0, 0, 0];
    for (var i = 0; i < a.length && i < 7; i++) { v[i] = num(a[i]); }
    var y = v[0];
    if (y === y && int(y) >= 0 && int(y) <= 99) { y = 1900 + int(y); }
    return makeDay(y, v[1], v[2]) * DAY + makeTime(v[3], v[4], v[5], v[6]);
  }
  var ISO = /^([+-]\d{6}|\d{4})(?:-(\d\d)(?:-(\d\d))?)?(?:[T ](\d\d):(\d\d)(?::(\d\d)(?:\.(\d+))?)?)?(Z|[+-]\d\d:?\d\d)?$/;
  var TEXT = /^(?:[A-Za-z]{3},? )?(?:(\d{1,2}) ([A-Za-z]{3})|([A-Za-z]{3}) (\d{1,2}),?) (-?\d{4,6})(?: (\d\d):(\d\d)(?::(\d\d))?)?(?: ?(?:GMT|UTC)?([+-]\d{4})?)?(?: \(.*\))?$/;
  function offset(z) {
    if (!z || z === 'Z') { return 0; }
    var d = z.replace(':', '');
    return (d.charAt(0) === '-' ? -1 : 1) * (Number(d.slice(1, 3)) * 60 + Number(d.slice(3, 5))) * 60000;
  }
  function parse(s) {
    s = String(s);
    var r = ISO.exec(s);
    if (r !== null) {
      if (r[1] === '-000000') { return NaN; }
      var mo = r[2] ? +r[2] : 1, d = r[3] ? +r[3] : 1, h = r[4] ? +r[4] : 0, mi = r[5] ? +r[5] : 0, sec = r[6] ? +r[6] : 0;
      if (mo < 1 || mo > 12 || d < 1 || d > 31 || h > 24 || mi > 59 || sec > 59) { return NaN; }
      var ms = r[7] ? Number((r[7] + '00').slice(0, 3)) : 0;
      return clip(makeDay(+r[1], mo - 1, d) * DAY + makeTime(h, mi, sec, ms) - offset(r[8]));
    }
    r = TEXT.exec(s);
    if (r !== null) {
      var m = MO.indexOf(r[2] || r[3]);
      if (m < 0) { return NaN; }
      return clip(makeDay(+r[5], m, +(r[1] || r[4])) * DAY + makeTime(+(r[6] || 0), +(r[7] || 0), +(r[8] || 0), 0) - offset(r[9]));
    }
    return NaN;
  }
  var own = Object.prototype.hasOwnProperty;
  function time(o) {
    if (o === null || typeof o !== 'object' || !own.call(o, '%time')) { throw new TypeError('this is not a Date object.'); }
    return o['%time'];
  }
  function Date(y, mo, d, h, mi, s, ms) {
    if (new.target === undefined) { return text(clock()); }
    var t;
    if (arguments.length === 0) { t = clock(); }
    else if (arguments.length === 1) {
      var v = y;
      if (v !== null && typeof v === 'object' && own.call(v, '%time')) { t = v['%time']; }
      else {
        if (v !== null && (typeof v === 'object' || typeof v === 'function')) { v = v + ''; }
        t = typeof v === 'string' ? parse(v) : clip(num(v));
      }
    } else { t = clip(fromArgs(arguments)); }
    var o = Reflect.construct(Object, [], new.target);
    def(o, '%time', t);
    return o;
  }
  def(Date, 'now', function now() { return clock(); });
  def(Date, 'parse', function (s) { return parse(s); });
  def(Date, 'UTC', function UTC(y, mo, d, h, mi, s, ms) { return clip(fromArgs(arguments)); });
  var P = Date.prototype;
  function pad(n, w) { var s = String(Math.abs(n)); while (s.length < w) { s = '0' + s; } return (n < 0 ? '-' : '') + s; }
  function parts(t) {
    var day = Math.floor(t / DAY), ms = t - day * DAY, c = civil(day);
    return [c[0], c[1] - 1, c[2], Math.floor(ms / 3600000), Math.floor(ms / 60000) % 60, Math.floor(ms / 1000) % 60, ms % 1000, (((day + 4) % 7) + 7) % 7];
  }
  function dateText(p) { return WD[p[7]] + ' ' + MO[p[1]] + ' ' + pad(p[2], 2) + ' ' + pad(p[0], 4); }
  function timeText(p) { return pad(p[3], 2) + ':' + pad(p[4], 2) + ':' + pad(p[5], 2) + ' GMT+0000 (Coordinated Universal Time)'; }
  function text(t) { if (t !== t) { return 'Invalid Date'; } var p = parts(t); return dateText(p) + ' ' + timeText(p); }
  var FIELDS = ['FullYear', 'Month', 'Date', 'Hours', 'Minutes', 'Seconds', 'Milliseconds', 'Day'];
  function getter(i) { return function () { var t = time(this); return t !== t ? NaN : parts(t)[i]; }; }
  for (var i = 0; i < 8; i++) { def(P, 'get' + FIELDS[i], getter(i)); def(P, 'getUTC' + FIELDS[i], getter(i)); }
  // set<field>(v, ...): the given values replace consecutive fields starting at `first`
  function setter(first, max) {
    return function (a) {
      var t = time(this), vals = [];
      for (var j = 0; j < arguments.length && j < max; j++) { vals.push(num(arguments[j])); }
      if (vals.length === 0) { vals.push(NaN); }
      if (t !== t) { if (first !== 0) { return NaN; } t = 0; }
      var p = parts(t);
      for (var k = 0; k < vals.length; k++) { p[first + k] = vals[k]; }
      var n = clip(makeDay(p[0], p[1], p[2]) * DAY + makeTime(p[3], p[4], p[5], p[6]));
      this['%time'] = n;
      return n;
    };
  }
  var SETS = [[0, 3], [1, 2], [2, 1], [3, 4], [4, 3], [5, 2], [6, 1]];
  for (var j = 0; j < SETS.length; j++) {
    var f = setter(SETS[j][0], SETS[j][1]);
    def(P, 'set' + FIELDS[j], f); def(P, 'setUTC' + FIELDS[j], f);
  }
  def(P, 'setTime', function (v) { time(this); var n = clip(num(v)); this['%time'] = n; return n; });
  def(P, 'getTime', function getTime() { return time(this); });
  def(P, 'valueOf', function valueOf() { return time(this); });
  def(P, 'getTimezoneOffset', function () { var t = time(this); return t !== t ? NaN : 0; });
  def(P, 'getYear', function () { var t = time(this); return t !== t ? NaN : parts(t)[0] - 1900; });
  function year(y) { return y >= 0 && y <= 9999 ? pad(y, 4) : (y < 0 ? '-' : '+') + pad(Math.abs(y), 6); }
  def(P, 'toISOString', function toISOString() {
    var t = time(this);
    if (t !== t) { throw new RangeError('Invalid time value'); }
    var p = parts(t);
    return year(p[0]) + '-' + pad(p[1] + 1, 2) + '-' + pad(p[2], 2) + 'T' + pad(p[3], 2) + ':' + pad(p[4], 2) + ':' + pad(p[5], 2) + '.' + pad(p[6], 3) + 'Z';
  });
  def(P, 'toJSON', function toJSON(key) {
    var o = Object(this), v = o.valueOf();
    if (typeof v === 'number' && !isFinite(v)) { return null; }
    return o.toISOString();
  });
  def(P, 'toString', function toString() { return text(time(this)); });
  def(P, 'toDateString', function () { var t = time(this); return t !== t ? 'Invalid Date' : dateText(parts(t)); });
  def(P, 'toTimeString', function () { var t = time(this); return t !== t ? 'Invalid Date' : timeText(parts(t)); });
  def(P, 'toUTCString', function () {
    var t = time(this);
    if (t !== t) { return 'Invalid Date'; }
    var p = parts(t);
    return WD[p[7]] + ', ' + pad(p[2], 2) + ' ' + MO[p[1]] + ' ' + pad(p[0], 4) + ' ' + pad(p[3], 2) + ':' + pad(p[4], 2) + ':' + pad(p[5], 2) + ' GMT';
  });
  def(P, 'toGMTString', P.toUTCString);
  function localeDate(p) { return (p[1] + 1) + '/' + p[2] + '/' + p[0]; }
  function localeTime(p) { return (p[3] % 12 || 12) + ':' + pad(p[4], 2) + ':' + pad(p[5], 2) + (p[3] < 12 ? ' AM' : ' PM'); }
  function locale(f) { return function () { var t = time(this); return t !== t ? 'Invalid Date' : f(parts(t)); }; }
  def(P, 'toLocaleDateString', locale(localeDate));
  def(P, 'toLocaleTimeString', locale(localeTime));
  def(P, 'toLocaleString', locale(function (p) { return localeDate(p) + ', ' + localeTime(p); }));
  def(P, Symbol.toPrimitive, function (hint) {
    if (this === null || (typeof this !== 'object' && typeof this !== 'function')) { throw new TypeError('Date.prototype[Symbol.toPrimitive] called on a non-object'); }
    if (hint !== 'string' && hint !== 'number' && hint !== 'default') { throw new TypeError('Invalid hint'); }
    var order = hint === 'number' ? ['valueOf', 'toString'] : ['toString', 'valueOf'];
    for (var k = 0; k < 2; k++) {
      var m = this[order[k]];
      if (typeof m === 'function') { var r = m.call(this); if (r === null || (typeof r !== 'object' && typeof r !== 'function')) { return r; } }
    }
    throw new TypeError('Cannot convert object to primitive value');
  });
  def(G, 'Date', Date);
})();

// Promise and the microtask queue (FL.J1.1). `Vm::eval` drains the queue after the script through
// `%drainJobs`. No async/await.
(function () {
  "use strict";
  var G = globalThis, jobs = [], head = 0;
  function def(o, name, f) { Object.defineProperty(o, name, { value: f, writable: true, enumerable: false, configurable: true }); }
  function enqueue(f) { jobs.push(f); }
  def(G, '%drainJobs', function () {
    var first;
    while (head < jobs.length) {
      var f = jobs[head]; jobs[head] = undefined; head++;
      try { f(); } catch (e) { if (first === undefined) { first = e; } }
    }
    jobs = []; head = 0;
    if (first !== undefined) { throw first; }
  });
  def(G, 'queueMicrotask', function queueMicrotask(f) {
    if (typeof f !== 'function') { throw new TypeError('queueMicrotask requires a function'); }
    enqueue(f);
  });
  function isObj(x) { return x !== null && (typeof x === 'object' || typeof x === 'function'); }
  function settle(p, state, v) {
    var list = p['%then'];
    p['%state'] = state; p['%value'] = v; p['%then'] = [];
    for (var i = 0; i < list.length; i++) { react(list[i], state, v); }
  }
  function react(r, state, v) {
    enqueue(function () {
      var h = state === 1 ? r.ok : r.bad;
      if (typeof h !== 'function') { (state === 1 ? r.resolve : r.reject)(v); return; }
      var out;
      try { out = h(v); } catch (e) { r.reject(e); return; }
      r.resolve(out);
    });
  }
  function resolvers(p) {
    var done = false;
    function reject(e) { if (done) { return; } done = true; settle(p, 2, e); }
    function resolve(x) {
      if (done) { return; }
      done = true;
      if (x === p) { settle(p, 2, new TypeError('Chaining cycle detected for promise')); return; }
      if (!isObj(x)) { settle(p, 1, x); return; }
      var then;
      try { then = x.then; } catch (e) { settle(p, 2, e); return; }
      if (typeof then !== 'function') { settle(p, 1, x); return; }
      enqueue(function () {
        var r = resolvers(p);
        try { then.call(x, r.resolve, r.reject); } catch (e) { r.reject(e); }
      });
    }
    return { resolve: resolve, reject: reject };
  }
  function Promise(executor) {
    if (new.target === undefined) { throw new TypeError('Promise constructor cannot be invoked without \'new\''); }
    if (typeof executor !== 'function') { throw new TypeError('Promise resolver is not a function'); }
    var p = Reflect.construct(Object, [], new.target);
    def(p, '%state', 0); def(p, '%value', undefined); def(p, '%then', []);
    var r = resolvers(p);
    try { executor(r.resolve, r.reject); } catch (e) { r.reject(e); }
    return p;
  }
  function capability(C) {
    var c = {};
    c.promise = new C(function (res, rej) { c.resolve = res; c.reject = rej; });
    if (typeof c.resolve !== 'function' || typeof c.reject !== 'function') { throw new TypeError('Promise resolve or reject function is not callable'); }
    return c;
  }
  var P = Promise.prototype;
  def(P, 'then', function then(ok, bad) {
    if (!isObj(this) || this['%state'] === undefined) { throw new TypeError('Promise.prototype.then called on a non-promise'); }
    var C = this.constructor === undefined ? Promise : this.constructor;
    var c = capability(C);
    var r = { ok: ok, bad: bad, resolve: c.resolve, reject: c.reject };
    if (this['%state'] === 0) { this['%then'].push(r); } else { react(r, this['%state'], this['%value']); }
    return c.promise;
  });
  def(P, 'catch', function (bad) { return this.then(undefined, bad); });
  def(P, 'finally', function (f) {
    if (typeof f !== 'function') { return this.then(f, f); }
    var C = this.constructor === undefined ? Promise : this.constructor;
    return this.then(
      function (v) { return C.resolve(f()).then(function () { return v; }); },
      function (e) { return C.resolve(f()).then(function () { throw e; }); });
  });
  Object.defineProperty(P, Symbol.toStringTag, { value: 'Promise', configurable: true });
  def(Promise, 'resolve', function resolve(x) {
    if (isObj(x) && x['%state'] !== undefined && x.constructor === this) { return x; }
    var c = capability(this); c.resolve(x); return c.promise;
  });
  def(Promise, 'reject', function reject(e) { var c = capability(this); c.reject(e); return c.promise; });
  // all / allSettled / any share one loop: `each` says what a fulfilment or rejection of entry i does
  function combine(C, iterable, each, empty) {
    var c = capability(C);
    try {
      var out = [], left = 1, i = 0;
      var done = function () { if (--left === 0) { empty(c, out); } };
      for (var item of iterable) {
        out.push(undefined); left++;
        each(C.resolve(item), i++, c, out, done);
      }
      done();
    } catch (e) { c.reject(e); }
    return c.promise;
  }
  def(Promise, 'all', function all(it) {
    return combine(this, it, function (p, i, c, out, done) {
      p.then(function (v) { out[i] = v; done(); }, c.reject);
    }, function (c, out) { c.resolve(out); });
  });
  def(Promise, 'allSettled', function allSettled(it) {
    return combine(this, it, function (p, i, c, out, done) {
      p.then(function (v) { out[i] = { status: 'fulfilled', value: v }; done(); },
             function (e) { out[i] = { status: 'rejected', reason: e }; done(); });
    }, function (c, out) { c.resolve(out); });
  });
  def(Promise, 'any', function any(it) {
    return combine(this, it, function (p, i, c, out, done) {
      p.then(c.resolve, function (e) { out[i] = e; done(); });
    }, function (c, out) { var e = new Error('All promises were rejected'); e.name = 'AggregateError'; e.errors = out; c.reject(e); });
  });
  def(Promise, 'race', function race(it) {
    var c = capability(this);
    try { for (var item of it) { this.resolve(item).then(c.resolve, c.reject); } } catch (e) { c.reject(e); }
    return c.promise;
  });
  def(G, 'Promise', Promise);
})();

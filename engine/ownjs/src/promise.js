// Promise and the microtask queue (FL.J1.1), and the async drivers (FL.J1.d.h). `Vm::eval` drains the queue
// after the script through `%drainJobs`.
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
  // ----- async functions and generators (FL.J1.d.h). `%genResume` runs a suspended frame and reports how it
  // left: [0 returned | 1 yielded | 2 awaiting, value]. Completions: 0 next, 1 return, 2 throw. -----
  var resume = G['%genResume'], state = G['%genState'], close = G['%genClose'];
  var create = Object.create, apply = Reflect.apply;
  function newPromise() {
    var p = create(P);
    def(p, '%state', 0); def(p, '%value', undefined); def(p, '%then', []);
    return p;
  }
  /* the built-in capability: no user code can see it */
  function pending() { var p = newPromise(), r = resolvers(p); return { promise: p, resolve: r.resolve, reject: r.reject }; }
  function ignore() {}
  /* PerformPromiseThen without looking up `then` */
  function observe(p, ok, bad) {
    var r = { ok: ok, bad: bad, resolve: ignore, reject: ignore };
    if (p['%state'] === 0) { p['%then'].push(r); } else { react(r, p['%state'], p['%value']); }
  }
  function promiseFor(x) {
    if (isObj(x) && x['%state'] !== undefined && x.constructor === Promise) { return x; }
    var c = pending(); c.resolve(x); return c.promise;
  }
  /* `await v`: one microtask for a native promise */
  function wait(v, ok, bad) {
    var p;
    try { p = promiseFor(v); } catch (e) { bad(e); return; }
    observe(p, ok, bad);
  }
  def(G, '%asyncRun', function (frame) {
    var c = pending();
    function step(mode, v) {
      var r;
      try { r = resume(frame, mode, v); } catch (e) { c.reject(e); return; }
      if (r[0] === 0) { c.resolve(r[1]); return; }
      wait(r[1], next, fail);
    }
    function next(v) { step(0, v); }
    function fail(e) { step(2, e); }
    step(0, undefined);
    return c.promise;
  });
  var AG = G['%AsyncGeneratorPrototype%'];
  function result(value, done) { return { value: value, done: done }; }
  /* run queued requests until one has to wait */
  function drain(gen) {
    var q = gen['%queue'];
    while (!gen['%busy'] && q.head < q.length) {
      var req = q[q.head], s = state(gen);
      if (s === 0 && req.mode !== 0) { close(gen); s = 3; }
      if (s !== 3) { gen['%busy'] = true; agStep(gen, req.mode, req.v); return; }
      if (req.mode === 1) { agFinishReturn(gen, req); return; }
      take(q);
      if (req.mode === 2) { req.c.reject(req.v); } else { req.c.resolve(result(undefined, true)); }
    }
  }
  function take(q) {
    var req = q[q.head]; q[q.head] = undefined; q.head++;
    if (q.head === q.length) { q.length = 0; q.head = 0; }
    return req;
  }
  /* `return(v)` on a finished generator awaits v */
  function agFinishReturn(gen, req) {
    gen['%busy'] = true;
    function done(settle, x) { take(gen['%queue']); gen['%busy'] = false; settle(x); drain(gen); }
    wait(req.v, function (v) { done(req.c.resolve, result(v, true)); }, function (e) { done(req.c.reject, e); });
  }
  function agStep(gen, mode, v) {
    var q = gen['%queue'], r;
    try { r = resume(gen, mode, v); } catch (e) {
      var bad = take(q); gen['%busy'] = false; bad.c.reject(e); drain(gen); return;
    }
    if (r[0] === 2) {
      wait(r[1], function (x) { agStep(gen, 0, x); }, function (e) { agStep(gen, 2, e); });
      return;
    }
    var req = take(q);
    gen['%busy'] = false;
    req.c.resolve(result(r[1], r[0] === 0));
    drain(gen);
  }
  function request(gen, mode, v) {
    var c = pending();
    if (state(gen) < 0) { c.reject(new TypeError('not an async generator object')); return c.promise; }
    if (gen['%queue'] === undefined) { var q = []; q.head = 0; def(gen, '%queue', q); def(gen, '%busy', false); }
    gen['%queue'].push({ mode: mode, v: v, c: c });
    drain(gen);
    return c.promise;
  }
  def(AG, 'next', { next(v) { return request(this, 0, v); } }.next);
  def(AG, 'return', { 'return'(v) { return request(this, 1, v); } }['return']);
  def(AG, 'throw', { 'throw'(v) { return request(this, 2, v); } }['throw']);
  /* CreateAsyncFromSyncIterator */
  function closeSync(it) { var f = it['return']; if (f !== undefined && f !== null) { apply(f, it, []); } }
  function unwrap(c, r, it, closeOnReject) {
    if (!isObj(r)) { throw new TypeError('Iterator result is not an object'); }
    var done = !!r.done, value = r.value, p;
    function failed(e) {
      if (!done && closeOnReject) { try { closeSync(it); } catch (ignored) {} }
      c.reject(e);
    }
    try { p = promiseFor(value); } catch (e) { failed(e); return; }
    observe(p, function (v) { c.resolve(result(v, done)); }, failed);
  }
  def(G, '%asyncFromSync', function (it, next) {
    return {
      next(...args) {
        var c = pending();
        try { unwrap(c, apply(next, it, args), it, true); } catch (e) { c.reject(e); }
        return c.promise;
      },
      'return'(...args) {
        var c = pending();
        try {
          var f = it['return'];
          if (f === undefined || f === null) { c.resolve(result(args[0], true)); }
          else { unwrap(c, apply(f, it, args), it, false); }
        } catch (e) { c.reject(e); }
        return c.promise;
      },
      'throw'(...args) {
        var c = pending();
        try {
          var f = it['throw'];
          if (f === undefined || f === null) {
            closeSync(it);
            throw new TypeError('The iterator does not provide a throw method');
          }
          unwrap(c, apply(f, it, args), it, true);
        } catch (e) { c.reject(e); }
        return c.promise;
      }
    };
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

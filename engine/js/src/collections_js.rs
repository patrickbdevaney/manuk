//! **Live `HTMLCollection` / `NodeList`** — and the infinite loop that a dead one causes.
//!
//! `element.children` and `getElementsByTagName()` returned **plain arrays**: a snapshot, taken once.
//! Append a child and the collection's `length` did not move. `dom/collections` scored **3/48**.
//!
//! That is not merely a conformance gap. It is a **Bar 0 hang**, hiding in the most common DOM idiom
//! there is:
//!
//! ```js
//! while (el.children.length) { el.removeChild(el.firstChild); }   // "empty this element"
//! ```
//!
//! With a *live* collection this terminates: each removal shortens it. With a **dead** one, `length` is
//! frozen at its initial value, the condition is true forever, and **the tab locks up.** Every
//! `while (list.length)` on the web is this shape. A dead collection does not fail loudly — it *spins*.
//!
//! The inverse trap is just as real and just as common:
//!
//! ```js
//! const items = document.getElementsByTagName('li');
//! for (let i = 0; i < items.length; i++) { items[i].remove(); }   // skips every other item, correctly
//! ```
//!
//! …which is *supposed* to skip, because the list shrinks under the loop. Code in the wild is written
//! against that behaviour, and a snapshot silently changes what it does.
//!
//! ## How it is done, and why it is cheap
//!
//! A `Proxy` whose traps **recompute** the underlying node list on every access. `length` is a getter, not
//! a stored number; `coll[3]` resolves against the tree as it is *now*.
//!
//! It lands cheaply for one reason: **tick 64 gave the DOM real prototypes.** `children` is an accessor on
//! `Element.prototype`, so it can be *wrapped* — take the original getter, and return a live view over it.
//! Before that tick the accessor was an own-property of every element and patching the prototype did
//! nothing at all, silently. This is the second capability to land almost for free on the back of that
//! one, and it is the argument for fixing foundations rather than symptoms.
//!
//! **The cost, stated honestly:** recomputing per access makes `for (i = 0; i < c.length; i++) c[i]`
//! quadratic in the collection's size. For the collections real pages hold (tens of nodes) that is
//! nothing. For a `getElementsByTagName('div')` over a huge document inside a hot loop it would not be —
//! and the fix, when it is needed, is a DOM mutation counter to invalidate a cache, not a return to
//! snapshots. Correct and occasionally slow beats fast and wrong, and *fast and wrong here means a locked
//! tab.*

/// Live collections, installed into the global. See the module docs for the hang a dead one causes.
pub const COLLECTIONS_JS: &str = r#"
(function () {
  'use strict';
  if (typeof document === 'undefined' || typeof Proxy !== 'function') { return; }

  function HTMLCollection() {}
  function NodeList() {}
  globalThis.HTMLCollection = HTMLCollection;
  globalThis.NodeList = NodeList;

  // `item()` for the static collections, which are native Arrays — see `define_node_list_item`.
  Object.defineProperty(globalThis, '__nodeListItem', {
    value: function item(i) { i = i >>> 0; return i < this.length ? this[i] : null; },
  });

  // A live view over `compute()`, which re-reads the tree EVERY time. That is the whole point: a
  // collection whose length is a stored number is a snapshot, and a snapshot turns
  // `while (el.children.length) el.removeChild(el.firstChild)` into an infinite loop.
  var HTML_NS = 'http://www.w3.org/1999/xhtml';
  function isIndex(k) { return typeof k === 'string' && /^(0|[1-9]\d*)$/.test(k); }
  function hasOwn(o, k) { return Object.prototype.hasOwnProperty.call(o, k); }

  function live(compute, proto) {
    var target = Object.create(proto.prototype);
    // Only HTMLCollection is a legacy platform object with NAMED properties (id / HTML `name`).
    // NodeList (childNodes) is indexed-only — exposing names on it would invent properties the spec
    // does not have and break `Object.getOwnPropertyNames(node.childNodes)`.
    var hasNamed = (proto === HTMLCollection);

    // The HTMLCollection "supported property names": the `id` of every element, plus the `name` of
    // every HTML-namespace element, in tree order, no empty strings, deduped (HTML §HTMLCollection).
    function supportedNames(a) {
      var names = [], seen = Object.create(null);
      for (var i = 0; i < a.length; i++) {
        var el = a[i];
        if (!el.getAttribute) continue;
        var id = el.getAttribute('id');
        if (id && !seen[id]) { seen[id] = 1; names.push(id); }
        if (el.namespaceURI === HTML_NS) {
          var nm = el.getAttribute('name');
          if (nm && !seen[nm]) { seen[nm] = 1; names.push(nm); }
        }
      }
      return names;
    }
    // The named property for `key`, or null. `key` is coerced to a string first (so `namedItem(-2)`
    // finds `id="-2"`), and the empty string is never a supported name.
    function namedProp(key) {
      if (!hasNamed || key == null) return null;
      key = String(key);
      if (key === '') return null;
      var a = compute();
      for (var i = 0; i < a.length; i++) {
        var el = a[i];
        if (!el.getAttribute) continue;
        if (el.getAttribute('id') === key) return el;
        if (el.namespaceURI === HTML_NS && el.getAttribute('name') === key) return el;
      }
      return null;
    }

    var methods = {
      item: function (i) {
        var a = compute();
        i = i | 0;
        return (i >= 0 && i < a.length) ? a[i] : null;
      },
    };
    if (hasNamed) {
      // HTMLCollection is NOT declared `iterable<>` — it has `item`/`namedItem` and a default
      // `@@iterator` (from the get trap), but NOT `values`/`entries`/`keys`/`forEach`
      // (dom/collections/HTMLCollection-iterator asserts `"values" in coll === false`).
      methods.namedItem = function (name) { return namedProp(name); };
    } else {
      // NodeList IS `iterable<Node>` — it carries the four generated iterable methods.
      methods.forEach = function (fn, thisArg) {
        var a = compute();
        for (var i = 0; i < a.length; i++) { fn.call(thisArg, a[i], i, this); }
      };
      methods.entries = function () { return compute().map(function (v, i) { return [i, v]; })[Symbol.iterator](); };
      methods.keys = function () { return compute().map(function (_, i) { return i; })[Symbol.iterator](); };
      methods.values = function () { return compute()[Symbol.iterator](); };
    }

    // The legacy-platform-object surface (named properties, expando-shadowing, unenumerable names) is
    // HTMLCollection-only. NodeList (`childNodes`) is the engine's HOTTEST proxy — kept byte-for-byte on
    // its original trap bodies so this tick adds ZERO heap churn to that path. (An earlier version routed
    // NodeList through the richer traps; the extra allocation shifted the shared-batch-runtime heap enough
    // to surface the tracked cross-file UAF on unrelated ranges/traversal files — see docs/wiki/js-engine.md.)
    if (!hasNamed) {
      return new Proxy(target, {
        get: function (t, k, recv) {
          if (k === 'length') return compute().length;
          if (k === Symbol.iterator) return function () { return compute()[Symbol.iterator](); };
          if (isIndex(k)) {
            var a = compute();
            return (+k < a.length) ? a[+k] : undefined;
          }
          if (methods[k]) return methods[k];
          return t[k];
        },
        has: function (t, k) {
          if (k === 'length' || methods[k]) return true;
          if (isIndex(k)) return +k < compute().length;
          return k in t;
        },
        ownKeys: function () {
          var a = compute(), keys = [];
          for (var i = 0; i < a.length; i++) keys.push(String(i));
          keys.push('length');
          return keys;
        },
        getOwnPropertyDescriptor: function (t, k) {
          if (k === 'length') {
            return { value: compute().length, writable: false, enumerable: false, configurable: true };
          }
          if (isIndex(k)) {
            var a = compute();
            if (+k < a.length) {
              return { value: a[+k], writable: false, enumerable: true, configurable: true };
            }
          }
          return Object.getOwnPropertyDescriptor(t, k);
        },
      });
    }

    var proxy = new Proxy(target, {
      get: function (t, k, recv) {
        // `length` is an IDL attribute with a brand check: reading it on an object that merely
        // INHERITS from the collection (`Object.create(coll).length`) is a TypeError, not the count.
        if (k === 'length') {
          if (recv !== proxy) throw new TypeError("'length' called on an object that is not an HTMLCollection");
          return compute().length;
        }
        if (k === Symbol.iterator) return function () { return compute()[Symbol.iterator](); };
        if (isIndex(k)) {
          var a = compute();
          return (+k < a.length) ? a[+k] : undefined;
        }
        if (methods[k]) return methods[k];
        // An own expando shadows a named property (WebIDL named-property visibility), so it wins here.
        if (typeof k === 'string' && hasOwn(t, k)) return t[k];
        // A NAMED property: `form.username` and `collection.someId` both work on a real collection.
        // The named getter is exotic — it resolves for any receiver (so an inheriting object sees it).
        if (typeof k === 'string' && k !== 'constructor') {
          var named = namedProp(k);
          if (named) return named;
        }
        return t[k];
      },
      has: function (t, k) {
        if (k === 'length' || k === Symbol.iterator || methods[k]) return true;
        if (isIndex(k)) return +k < compute().length;
        if (typeof k === 'string' && hasOwn(t, k)) return true;
        if (typeof k === 'string' && namedProp(k)) return true;
        return k in t;
      },
      set: function (t, k, v, receiver) {
        // Assigning through an object that only INHERITS from the collection must land as an ordinary
        // own property on that receiver — WebIDL's [[Set]] passes `ownDesc = undefined` in this case,
        // so the read-only index/named descriptors never block it (dom/collections as-prototype).
        if (receiver !== proxy) {
          var ex = Object.getOwnPropertyDescriptor(receiver, k);
          if (ex) {
            if ('value' in ex) { if (!ex.writable) return false; Object.defineProperty(receiver, k, { value: v }); return true; }
            if (ex.set) { ex.set.call(receiver, v); return true; }
            return false;
          }
          Object.defineProperty(receiver, k, { value: v, writable: true, enumerable: true, configurable: true });
          return true;
        }
        // Read-only index / named property: an expando may not shadow it. Reject → silent in sloppy
        // mode, TypeError in strict.
        if (isIndex(k) && +k < compute().length) return false;
        if (typeof k === 'string' && !hasOwn(t, k) && namedProp(k)) return false;
        t[k] = v;
        return true;
      },
      defineProperty: function (t, k, desc) {
        if (isIndex(k) && +k < compute().length) return false;
        if (typeof k === 'string' && !hasOwn(t, k) && namedProp(k)) return false;
        return Reflect.defineProperty(t, k, desc);
      },
      deleteProperty: function (t, k) {
        if (isIndex(k) && +k < compute().length) return false;
        if (typeof k === 'string' && !hasOwn(t, k) && namedProp(k)) return false;
        return Reflect.deleteProperty(t, k);
      },
      ownKeys: function (t) {
        var a = compute(), keys = [];
        for (var i = 0; i < a.length; i++) keys.push(String(i));
        var names = supportedNames(a);
        for (var j = 0; j < names.length; j++) {
          if (keys.indexOf(names[j]) === -1) keys.push(names[j]);
        }
        // Expando own string keys, then own symbols — `length` lives on the prototype, so it is
        // deliberately NOT an own key (matching Object.getOwnPropertyNames in real browsers).
        var own = Reflect.ownKeys(t);
        for (var m = 0; m < own.length; m++) {
          if (typeof own[m] === 'string' && keys.indexOf(own[m]) === -1) keys.push(own[m]);
        }
        for (var s = 0; s < own.length; s++) {
          if (typeof own[s] === 'symbol') keys.push(own[s]);
        }
        return keys;
      },
      getOwnPropertyDescriptor: function (t, k) {
        if (isIndex(k)) {
          var a = compute();
          if (+k < a.length) {
            return { value: a[+k], writable: false, enumerable: true, configurable: true };
          }
        }
        if (typeof k === 'string' && hasOwn(t, k)) {
          return Reflect.getOwnPropertyDescriptor(t, k);
        }
        // Named properties are [LegacyUnenumerableNamedProperties]: present but NOT enumerable.
        if (typeof k === 'string') {
          var named = namedProp(k);
          if (named) return { value: named, writable: false, enumerable: false, configurable: true };
        }
        return Reflect.getOwnPropertyDescriptor(t, k);
      },
    });
    return proxy;
  }

  function asArray(v) {
    if (!v) return [];
    if (Array.isArray(v)) return v;
    var out = [];
    for (var i = 0; i < v.length; i++) out.push(v[i]);
    return out;
  }

  // ── Wrap the EXISTING accessors rather than reimplementing them.
  //
  // This works only because the DOM has real prototypes (tick 64). Before that, `children` was an
  // own-property of every element, and patching the prototype did nothing — silently. Two capabilities
  // have now landed almost free on the back of that one fix.
  // Find the prototype that actually OWNS `name`, walking up the chain.
  //
  // This matters because of tick 64's stated limit: every DOM member is an own-property of
  // `Node.prototype`, and `Element.prototype` is an empty link in the chain that merely *inherits* them.
  // So `getOwnPropertyDescriptor(Element.prototype, 'children')` is `undefined`, and wrapping there
  // silently does nothing — which is exactly what the first version of this did.
  function ownerOf(start, name) {
    for (var p = start; p; p = Object.getPrototypeOf(p)) {
      var d = Object.getOwnPropertyDescriptor(p, name);
      if (d) return p;
    }
    return null;
  }

  function wrapAccessor(start, name, kind) {
    if (!start) return;
    var proto = ownerOf(start, name);
    if (!proto) return;
    var d = Object.getOwnPropertyDescriptor(proto, name);
    if (!d || typeof d.get !== 'function') return;
    var orig = d.get;
    Object.defineProperty(proto, name, {
      configurable: true,
      enumerable: d.enumerable,
      get: function () {
        var el = this;
        return live(function () { return snap(el, name, orig); }, kind);
      },
    });
  }

  // Per-(element, accessor) snapshot of the native list, keyed by the arena's child-list sequence
  // (`__treeSeq`, bumped on every link/unlink). Every .length / [i] on a live view used to rebuild the
  // whole array — one native wrapper per child — which was 42% of twitch's microtask. The cached array
  // is only ever read by the traps (never handed to pages), so sharing it is safe.
  var snapCache = (typeof WeakMap === 'function' && typeof __treeSeq === 'function') ? new WeakMap() : null;
  function snap(el, name, orig) {
    if (!snapCache || (typeof el !== 'object' && typeof el !== 'function') || el === null) return asArray(orig.call(el));
    var seq = __treeSeq(el);
    var e = snapCache.get(el);
    if (e && seq >= 0 && e.seq === seq && e[name]) return e[name];
    if (!e || e.seq !== seq) { e = { seq: seq }; snapCache.set(el, e); }
    var a = asArray(orig.call(el));
    if (seq >= 0) e[name] = a;
    return a;
  }

  function wrapMethod(start, name, kind) {
    if (!start || typeof start[name] !== 'function') return;
    var obj = ownerOf(start, name) || start;
    var orig = obj[name];
    obj[name] = function () {
      var self = this, args = arguments;
      if (name === 'getElementsByTagName' || name === 'getElementsByTagNameNS') {
        // Tag/namespace matching depends only on tree structure, so the child-list sequence is a sound key.
        var key = name + '\u0001' + Array.prototype.join.call(args, '\u0001');
        return live(function () { return snap(self, key, function () { return orig.apply(self, args); }); }, kind);
      }
      return live(function () { return asArray(orig.apply(self, args)); }, kind);
    };
  }

  var EP = (typeof Element !== 'undefined' && Element.prototype) || null;
  var NP = (typeof Node !== 'undefined' && Node.prototype) || null;

  wrapAccessor(EP, 'children', HTMLCollection);
  wrapAccessor(NP, 'childNodes', NodeList);

  wrapMethod(EP, 'getElementsByTagName', HTMLCollection);
  wrapMethod(EP, 'getElementsByTagNameNS', HTMLCollection);
  wrapMethod(EP, 'getElementsByClassName', HTMLCollection);
  wrapMethod(document, 'getElementsByTagName', HTMLCollection);
  wrapMethod(document, 'getElementsByTagNameNS', HTMLCollection);
  wrapMethod(document, 'getElementsByClassName', HTMLCollection);

  // ── Custom-element `attributeChangedCallback` on a LIVE attribute mutation.
  //
  // The upgrade path fires `attributeChangedCallback` for observed attributes PRESENT at upgrade time,
  // but a subsequent `el.setAttribute('checked','')` / `removeAttribute` / `toggleAttribute` — the
  // reactive-attribute idiom every design-system web component is built on (`<my-toggle checked>`
  // flipping from script, `aria-expanded` driving open/closed state, Lit's own attribute→property
  // reflection) — wrote the attribute into the DOM and never told the element, so a component's rendered
  // state froze at whatever it was at boot. `record_mutation` (the MutationObserver feed) fires BEFORE
  // the attribute is written and carries no new value, and the reaction must be SYNCHRONOUS anyway (the
  // component has re-rendered by the next line of script), so it cannot ride that async microtask.
  //
  // Wrap the three attribute-mutating methods where they actually live (Node.prototype — Element.prototype
  // is an empty link, see `ownerOf`) and, AFTER the native call has written the attribute, invoke
  // `attributeChangedCallback(localName, old, new)` when `this` is an UPGRADED custom element observing
  // that attribute. The `__ceUpgraded` fast-path keeps the two `getAttribute` reads off every plain
  // element's set-attribute path (identity-cached reflectors mean the expando is always visible).
  function fireACC(el, name, oldV, newV) {
    if (typeof el.attributeChangedCallback !== 'function') return;
    var ctor = el.constructor, obs = ctor && ctor.observedAttributes;
    if (!obs || obs.length === undefined) return;
    var ln = String(name).toLowerCase(), watched = false;
    for (var i = 0; i < obs.length; i++) {
      if (String(obs[i]).toLowerCase() === ln) { watched = true; break; }
    }
    if (!watched) return;
    try { el.attributeChangedCallback(ln, oldV, newV); }
    catch (e) { try { globalThis.__hostLog('warn', 'attributeChangedCallback: ' + e); } catch (x) {} }
  }
  function wrapAttrMutator(name, always) {
    if (!EP) return;
    var owner = ownerOf(EP, name);
    if (!owner) return;
    var orig = owner[name];
    if (typeof orig !== 'function') return;
    owner[name] = function () {
      var el = this, isCE = el && el.__ceUpgraded, attr = arguments[0];
      var before = isCE ? el.getAttribute(attr) : null;
      var ret = orig.apply(el, arguments);
      if (isCE) {
        var after = el.getAttribute(attr);
        // `setAttribute` reacts on every call (even to the same value, per the CE spec); `removeAttribute`
        // / `toggleAttribute` only when the attribute's presence or value actually changed.
        if (always || before !== after) fireACC(el, attr, before, after);
      }
      return ret;
    };
  }
  wrapAttrMutator('setAttribute', true);
  wrapAttrMutator('removeAttribute', false);
  wrapAttrMutator('toggleAttribute', false);

  // ── Custom-element reactions on tree mutation (W7.H4.b.a.a): upgrade / connectedCallback /
  // disconnectedCallback run before the mutating call returns. The reaction bodies live beside
  // `customElements`; a page that defines no element pays one property read per call.
  function ceActive() { return globalThis.__ceActive === true; }
  function ceUpgrade(n) { globalThis.__ceWalk(n, globalThis.__ceReactUpgrade); }
  function ceDisconnect(n) { globalThis.__ceWalk(n, globalThis.__ceReactDisconnect); }
  // The nodes an argument will move: a fragment is emptied by insertion, so list its children first.
  function ceMoved(args) {
    var out = [];
    for (var i = 0; i < args.length; i++) {
      var n = args[i];
      if (!n || typeof n.nodeType !== 'number') continue;
      if (n.nodeType === 11) { for (var c = n.firstChild; c; c = c.nextSibling) out.push(c); }
      else out.push(n);
    }
    return out;
  }
  function ceChildren(n) {
    var out = [];
    for (var c = n && n.firstChild; c; c = c.nextSibling) out.push(c);
    return out;
  }
  // `which(self, args)` -> [nodes leaving the tree, nodes arriving in it].
  function wrapReaction(start, name, which) {
    var owner = start && ownerOf(start, name);
    if (!owner) return;
    var orig = owner[name];
    if (typeof orig !== 'function') return;
    owner[name] = function () {
      if (!ceActive()) return orig.apply(this, arguments);
      var plan = which(this, arguments);
      var ret = orig.apply(this, arguments);
      plan[0].forEach(ceDisconnect);
      plan[1].forEach(ceUpgrade);
      return ret;
    };
  }
  // A moved node that was connected is disconnected and reconnected, as the spec says.
  function moving(nodes, also) {
    nodes.forEach(function (n) {
      globalThis.__ceWalk(n, function (el) {
        if (el.__ceConnected) {
          el.__ceConnected = false;
          if (typeof el.disconnectedCallback === 'function') {
            try { el.disconnectedCallback(); }
            catch (e) { try { globalThis.__hostLog('warn', 'custom element disconnectedCallback: ' + e); } catch (x) {} }
          }
        }
      });
    });
    return [also || [], nodes];
  }
  var DF = globalThis.__protoDocumentFragment;
  [NP, DF].forEach(function (P) {
    if (!P) return;
    // `DocumentFragment` / `ShadowRoot` may own their copies; wrap each owner once.
    ['appendChild', 'insertBefore'].forEach(function (m) {
      wrapOnce(P, m, function (self, a) { return moving(ceMoved([a[0]])); });
    });
    wrapOnce(P, 'replaceChild', function (self, a) { return moving(ceMoved([a[0]]), [a[1]]); });
    wrapOnce(P, 'removeChild', function (self, a) { return [[a[0]], []]; });
    wrapOnce(P, 'remove', function (self) { return [[self], []]; });
    ['append', 'prepend', 'before', 'after'].forEach(function (m) {
      wrapOnce(P, m, function (self, a) { return moving(ceMoved(a)); });
    });
    wrapOnce(P, 'replaceWith', function (self, a) { return moving(ceMoved(a), [self]); });
    wrapOnce(P, 'replaceChildren', function (self, a) { return moving(ceMoved(a), ceChildren(self)); });
    wrapOnce(P, 'insertAdjacentElement', function (self, a) { return moving(ceMoved([a[1]])); });
  });
  function wrapOnce(start, name, which) {
    var owner = ownerOf(start, name);
    if (!owner || typeof owner[name] !== 'function' || owner[name].__ceWrapped) return;
    wrapReaction(start, name, which);
    owner[name].__ceWrapped = true;
  }
  var adjacentOwner = NP && ownerOf(NP, 'insertAdjacentHTML');
  if (adjacentOwner) {
    var origAdjacent = adjacentOwner.insertAdjacentHTML;
    adjacentOwner.insertAdjacentHTML = function () {
      var ret = origAdjacent.apply(this, arguments);
      if (ceActive()) ceUpgrade(this.parentNode || this);
      return ret;
    };
  }
  [NP, DF].forEach(function (P) {
    var owner = P && ownerOf(P, 'innerHTML');
    if (!owner) return;
    var d = Object.getOwnPropertyDescriptor(owner, 'innerHTML');
    if (!d || typeof d.set !== 'function' || d.set.__ceWrapped || !d.configurable) return;
    var set = function (v) {
      if (!ceActive()) { d.set.call(this, v); return; }
      var old = ceChildren(this);
      d.set.call(this, v);
      old.forEach(ceDisconnect);
      ceChildren(this).forEach(ceUpgrade);
    };
    set.__ceWrapped = true;
    Object.defineProperty(owner, 'innerHTML', { configurable: true, enumerable: d.enumerable, get: d.get, set: set });
  });
  // `createElement` of a defined name, and `importNode`, hand back upgraded elements.
  ['createElement', 'importNode'].forEach(function (m) {
    var orig = document[m];
    if (typeof orig !== 'function') return;
    if (m === 'createElement') globalThis.__ceRawCreate = orig;
    var owner = ownerOf(document, m) || document;
    owner[m] = function () {
      var ret = orig.apply(this, arguments);
      if (ceActive() && this === document) ceUpgrade(ret);
      return ret;
    };
  });

  // `querySelectorAll` returns a STATIC NodeList — and that is the spec, not an oversight. Code relies on
  // it not moving under a loop, which is exactly why it exists alongside the live ones. Left alone.

  // ── `form.elements` — the HTMLFormControlsCollection, and the RadioNodeList a radio group needs.
  //
  // `form.elements` was `undefined` ENTIRELY: `for (var i=0;i<form.elements.length;i++)` — the shape
  // every form-serialization and validation library uses — threw `can't access property "length",
  // form.elements is undefined`, and `form.elements['fieldname']` / `.namedItem('fieldname')` were the
  // same throw. It is a legacy platform object like `HTMLCollection`, but with two differences that
  // matter and are the reason it gets its own builder rather than routing through `live()` (which is the
  // hot childNodes/children proxy — deliberately left untouched, see the UAF note above):
  //   * its members are the LISTED elements in tree order — button / fieldset / input (EXCEPT
  //     `type=image`, which is a submit button the collection omits) / object / output / select /
  //     textarea — not every descendant.
  //   * its NAMED getter returns a `RadioNodeList` (not a single element) when more than one control
  //     shares a name. That is exactly a radio group: `form.elements['plan']` must yield a list whose
  //     `.value` is the CHECKED radio's value, or code that reads `form.elements.plan.value` silently
  //     gets the first radio instead of the selected one.
  //
  // KNOWN LIMIT, stated honestly: association is by SUBTREE (a control the form contains), not by the
  // `form=` attribute reassociating a control that lives elsewhere in the document. That is the ~99%
  // case; the reassociation edge is a separate follow-on.
  function HTMLFormControlsCollection() {}
  function RadioNodeList() {}
  globalThis.HTMLFormControlsCollection = HTMLFormControlsCollection;
  globalThis.RadioNodeList = RadioNodeList;

  function isRadio(el) {
    return el.tagName === 'INPUT' && (el.getAttribute('type') || '').toLowerCase() === 'radio';
  }
  // The form's (or fieldset's) listed controls, in tree order, minus image inputs.
  function listedControls(form) {
    var all = form.querySelectorAll('button,fieldset,input,object,output,select,textarea'), out = [];
    for (var i = 0; i < all.length; i++) {
      var el = all[i];
      if (el.tagName === 'INPUT' && (el.getAttribute('type') || '').toLowerCase() === 'image') continue;
      out.push(el);
    }
    return out;
  }

  // A RadioNodeList over `compute()` (the same-named controls). `.value` reads/writes the checked radio.
  function radioNodeList(compute) {
    var target = Object.create(RadioNodeList.prototype);
    function get(k) {
      var a = compute();
      if (k === 'length') return a.length;
      if (k === Symbol.iterator) return function () { return compute()[Symbol.iterator](); };
      if (k === 'item') return function (i) { i = i | 0; return (i >= 0 && i < a.length) ? a[i] : null; };
      if (k === 'value') {
        for (var i = 0; i < a.length; i++) { if (isRadio(a[i]) && a[i].checked) return a[i].value; }
        return '';
      }
      if (isIndex(k)) return (+k < a.length) ? a[+k] : undefined;
      return undefined;
    }
    return new Proxy(target, {
      get: function (t, k) { var v = get(k); return v === undefined ? t[k] : v; },
      set: function (t, k, v) {
        if (k === 'value') {
          var a = compute(), s = String(v);
          for (var i = 0; i < a.length; i++) { if (isRadio(a[i]) && a[i].value === s) a[i].checked = true; }
          return true;
        }
        t[k] = v; return true;
      },
      has: function (t, k) {
        if (k === 'length' || k === 'value' || k === 'item' || k === Symbol.iterator) return true;
        if (isIndex(k)) return +k < compute().length;
        return k in t;
      },
    });
  }

  // The controls collection for one form/fieldset. Named lookup by `name` (HTML ns) then `id`; a single
  // match returns the element, multiple returns a RadioNodeList (HTMLFormControlsCollection §named).
  function controlsCollection(form) {
    var target = Object.create(HTMLFormControlsCollection.prototype);
    function compute() { return listedControls(form); }
    function matches(key) {
      if (key == null) return [];
      key = String(key); if (key === '') return [];
      var a = compute(), out = [];
      for (var i = 0; i < a.length; i++) {
        var el = a[i];
        if (!el.getAttribute) continue;
        if (el.namespaceURI === HTML_NS && el.getAttribute('name') === key) { out.push(el); continue; }
        if (el.getAttribute('id') === key) out.push(el);
      }
      return out;
    }
    function named(key) {
      var m = matches(key);
      if (m.length === 0) return null;
      if (m.length === 1) return m[0];
      return radioNodeList(function () { return matches(key); });
    }
    var methods = {
      item: function (i) { var a = compute(); i = i | 0; return (i >= 0 && i < a.length) ? a[i] : null; },
      namedItem: function (n) { return named(n); },
    };
    return new Proxy(target, {
      get: function (t, k) {
        if (k === 'length') return compute().length;
        if (k === Symbol.iterator) return function () { return compute()[Symbol.iterator](); };
        if (isIndex(k)) { var a = compute(); return (+k < a.length) ? a[+k] : undefined; }
        if (methods[k]) return methods[k];
        if (typeof k === 'string' && hasOwn(t, k)) return t[k];
        if (typeof k === 'string' && k !== 'constructor') { var nm = named(k); if (nm) return nm; }
        return t[k];
      },
      has: function (t, k) {
        if (k === 'length' || k === Symbol.iterator || methods[k]) return true;
        if (isIndex(k)) return +k < compute().length;
        if (typeof k === 'string' && hasOwn(t, k)) return true;
        if (typeof k === 'string' && matches(k).length) return true;
        return k in t;
      },
      ownKeys: function (t) {
        var a = compute(), keys = [], seen = Object.create(null), names = [];
        for (var i = 0; i < a.length; i++) keys.push(String(i));
        for (var j = 0; j < a.length; j++) {
          var el = a[j]; if (!el.getAttribute) continue;
          var id = el.getAttribute('id'); if (id && !seen[id]) { seen[id] = 1; names.push(id); }
          if (el.namespaceURI === HTML_NS) { var nm = el.getAttribute('name'); if (nm && !seen[nm]) { seen[nm] = 1; names.push(nm); } }
        }
        for (var n = 0; n < names.length; n++) { if (keys.indexOf(names[n]) === -1) keys.push(names[n]); }
        return keys;
      },
      getOwnPropertyDescriptor: function (t, k) {
        if (isIndex(k)) { var a = compute(); if (+k < a.length) return { value: a[+k], writable: false, enumerable: true, configurable: true }; }
        if (typeof k === 'string' && matches(k).length) return { value: named(k), writable: false, enumerable: false, configurable: true };
        return Reflect.getOwnPropertyDescriptor(t, k);
      },
    });
  }

  // The accessor lives on the shared element prototype with a tag guard — the same device the form
  // methods (`requestSubmit`, `checkValidity`) already use, since forms have no distinct reflector
  // prototype here. A non-form element reads `undefined`, exactly as it has no such property.
  if (EP) {
    Object.defineProperty(EP, 'elements', {
      configurable: true,
      enumerable: false,
      get: function () {
        return (this.tagName === 'FORM' || this.tagName === 'FIELDSET') ? controlsCollection(this) : undefined;
      },
    });
  }

  // ── `control.labels` and `label.control` — the label⇄control association a11y needs.
  //
  // Both were `undefined`. `input.labels` is how every accessibility helper and form library finds the
  // text that names a control (`input.labels[0].textContent`), and `label.control` is the inverse. A
  // `<label for=x>` with no live `.control`, and an `<input>` with no `.labels`, means a screen-reader
  // shim or a "focus the field when its label is clicked" handler has nothing to walk.
  var LABELABLE = { BUTTON: 1, INPUT: 1, METER: 1, OUTPUT: 1, PROGRESS: 1, SELECT: 1, TEXTAREA: 1 };
  function isLabelable(el) {
    if (!el || !LABELABLE[el.tagName]) return false;
    // A hidden input is NOT labelable (HTML §labelable elements).
    if (el.tagName === 'INPUT' && (el.getAttribute('type') || '').toLowerCase() === 'hidden') return false;
    return true;
  }
  // `label.control`: the `for=` target if it is labelable, else the FIRST labelable descendant.
  function labelControl(label) {
    var f = label.getAttribute ? label.getAttribute('for') : null;
    if (f !== null && f !== undefined) {
      var doc = label.ownerDocument || (typeof document !== 'undefined' ? document : null);
      var t = doc && doc.getElementById ? doc.getElementById(f) : null;
      return (t && isLabelable(t)) ? t : null;
    }
    var desc = label.querySelectorAll ? label.querySelectorAll('button,input,meter,output,progress,select,textarea') : [];
    for (var i = 0; i < desc.length; i++) { if (isLabelable(desc[i])) return desc[i]; }
    return null;
  }
  // The labels associated with `el`, in tree order: every `<label>` whose `.control` resolves to `el`.
  function labelsFor(el) {
    var doc = el.ownerDocument || (typeof document !== 'undefined' ? document : null);
    var all = (doc && doc.getElementsByTagName) ? doc.getElementsByTagName('label') : [];
    var out = [];
    for (var i = 0; i < all.length; i++) { if (labelControl(all[i]) === el) out.push(all[i]); }
    return out;
  }
  // A STATIC NodeList — deliberately NOT routed through `live()` (the hot childNodes proxy whose heap
  // sensitivity is documented above); `.labels` is read far too rarely to earn a proxy per access.
  function staticNodeList(arr) {
    var nl = Object.create(NodeList.prototype);
    for (var i = 0; i < arr.length; i++) { nl[i] = arr[i]; }
    Object.defineProperty(nl, 'length', { value: arr.length, enumerable: false, configurable: true });
    nl.item = function (i) { i = i | 0; return (i >= 0 && i < arr.length) ? arr[i] : null; };
    nl.forEach = function (fn, t) { for (var j = 0; j < arr.length; j++) { fn.call(t, arr[j], j, this); } };
    nl[Symbol.iterator] = function () { return arr[Symbol.iterator](); };
    return nl;
  }
  if (EP) {
    Object.defineProperty(EP, 'labels', {
      configurable: true,
      enumerable: false,
      get: function () {
        if (isLabelable(this)) { return staticNodeList(labelsFor(this)); }
        // A labelable-in-general element that is currently non-labelable (a hidden input) → null,
        // per HTMLInputElement.labels. Everything else simply has no such property.
        return (this.tagName === 'INPUT') ? null : undefined;
      },
    });
    Object.defineProperty(EP, 'control', {
      configurable: true,
      enumerable: false,
      get: function () { return this.tagName === 'LABEL' ? labelControl(this) : undefined; },
    });
  }

  // ── The `<table>` DOM: `table.rows`/`tBodies`/`tHead`/`tFoot`, section `.rows`, `tr.cells`,
  //    `tr.rowIndex`/`sectionRowIndex`, `td.cellIndex`.
  //
  // The whole read surface was `undefined` — `table.rows` and `tr.cells` are how a data-grid library, a
  // sortable-table widget, and every accessibility "what row/column is this cell in" walk read a table,
  // and `rowIndex`/`cellIndex` are the coordinates they report. `table.rows` is NOT document order: it is
  // **thead rows, then tbody + direct `<tr>` rows in tree order, then tfoot rows** — a sort widget that
  // reads document order silently mis-numbers a table whose `<tfoot>` is written before its `<tbody>`.
  function childRowsOf(section) {
    var out = [], c = section.children;
    for (var i = 0; i < c.length; i++) { if (c[i].tagName === 'TR') out.push(c[i]); }
    return out;
  }
  function tableRows(table) {
    var head = [], body = [], foot = [], c = table.children;
    for (var i = 0; i < c.length; i++) {
      var ch = c[i], tn = ch.tagName;
      if (tn === 'THEAD') { head = head.concat(childRowsOf(ch)); }
      else if (tn === 'TFOOT') { foot = foot.concat(childRowsOf(ch)); }
      else if (tn === 'TBODY') { body = body.concat(childRowsOf(ch)); }
      else if (tn === 'TR') { body.push(ch); }
    }
    return head.concat(body, foot);
  }
  function rowCells(tr) {
    var out = [], c = tr.children;
    for (var i = 0; i < c.length; i++) { var tn = c[i].tagName; if (tn === 'TD' || tn === 'TH') out.push(c[i]); }
    return out;
  }
  function ancestorTag(el, tag) {
    for (var p = el.parentNode; p; p = p.parentNode) { if (p.tagName === tag) return p; }
    return null;
  }
  function firstChildTag(el, tag) {
    var c = el.children;
    for (var i = 0; i < c.length; i++) { if (c[i].tagName === tag) return c[i]; }
    return null;
  }
  if (EP) {
    Object.defineProperty(EP, 'rows', {
      configurable: true, enumerable: false,
      get: function () {
        var t = this.tagName, self = this;
        if (t === 'TABLE') { return live(function () { return tableRows(self); }, HTMLCollection); }
        if (t === 'THEAD' || t === 'TBODY' || t === 'TFOOT') { return live(function () { return childRowsOf(self); }, HTMLCollection); }
        return undefined;
      },
    });
    Object.defineProperty(EP, 'tBodies', {
      configurable: true, enumerable: false,
      get: function () {
        if (this.tagName !== 'TABLE') return undefined;
        var self = this;
        return live(function () {
          var out = [], c = self.children;
          for (var i = 0; i < c.length; i++) { if (c[i].tagName === 'TBODY') out.push(c[i]); }
          return out;
        }, HTMLCollection);
      },
    });
    Object.defineProperty(EP, 'tHead', {
      configurable: true, enumerable: false,
      get: function () { return this.tagName === 'TABLE' ? firstChildTag(this, 'THEAD') : undefined; },
    });
    Object.defineProperty(EP, 'tFoot', {
      configurable: true, enumerable: false,
      get: function () { return this.tagName === 'TABLE' ? firstChildTag(this, 'TFOOT') : undefined; },
    });
    Object.defineProperty(EP, 'cells', {
      configurable: true, enumerable: false,
      get: function () { var self = this; return this.tagName === 'TR' ? live(function () { return rowCells(self); }, HTMLCollection) : undefined; },
    });
    Object.defineProperty(EP, 'rowIndex', {
      configurable: true, enumerable: false,
      get: function () {
        if (this.tagName !== 'TR') return undefined;
        var table = ancestorTag(this, 'TABLE');
        if (!table) return -1;
        var rows = tableRows(table);
        for (var i = 0; i < rows.length; i++) { if (rows[i] === this) return i; }
        return -1;
      },
    });
    Object.defineProperty(EP, 'sectionRowIndex', {
      configurable: true, enumerable: false,
      get: function () {
        if (this.tagName !== 'TR') return undefined;
        var section = this.parentNode;
        if (!section) return -1;
        var st = section.tagName;
        // A `<tr>` that is a direct child of `<table>` belongs to the implicit tbody — its siblings are
        // the table's direct `<tr>` children, which `childRowsOf` returns for a TABLE just as for a section.
        var rows = (st === 'THEAD' || st === 'TBODY' || st === 'TFOOT' || st === 'TABLE') ? childRowsOf(section) : [];
        for (var i = 0; i < rows.length; i++) { if (rows[i] === this) return i; }
        return -1;
      },
    });
    Object.defineProperty(EP, 'cellIndex', {
      configurable: true, enumerable: false,
      get: function () {
        if (this.tagName !== 'TD' && this.tagName !== 'TH') return undefined;
        var tr = this.parentNode;
        if (!tr || tr.tagName !== 'TR') return -1;
        var cells = rowCells(tr);
        for (var i = 0; i < cells.length; i++) { if (cells[i] === this) return i; }
        return -1;
      },
    });
  }

  // ── The `<table>` WRITE API — insertRow/deleteRow/insertCell/deleteCell + the section/caption
  //    convenience methods a data-grid library uses to BUILD a table programmatically.
  //
  // `table.insertRow()` and `tr.insertCell()` were `undefined`, so any code that constructs rows in JS
  // (the classic non-framework pattern, and what many grid/spreadsheet widgets still emit) threw. The
  // index rules are the spec's and they are exact: an out-of-range index is an IndexSizeError (not a
  // clamp — code branches on the throw), `-1` means "at the end", and inserting into an empty table
  // MATERIALISES a `<tbody>` rather than dropping a bare `<tr>` into the table.
  function indexSizeError(msg) {
    var e = new Error(msg || 'Index or size is negative or greater than the allowed amount');
    e.name = 'IndexSizeError';
    return e;
  }
  function ownerDoc(el) { return el.ownerDocument || (typeof document !== 'undefined' ? document : null); }
  function lastChildTag(el, tag) {
    var c = el.children, found = null;
    for (var i = 0; i < c.length; i++) { if (c[i].tagName === tag) found = c[i]; }
    return found;
  }
  if (EP) {
    EP.insertRow = function (index) {
      if (this.tagName !== 'TABLE' && this.tagName !== 'THEAD' && this.tagName !== 'TBODY' && this.tagName !== 'TFOOT') {
        return undefined;
      }
      if (index === undefined) index = -1;
      index = index | 0;
      var isTable = this.tagName === 'TABLE';
      var rows = isTable ? tableRows(this) : childRowsOf(this);
      if (index < -1 || index > rows.length) { throw indexSizeError(); }
      var doc = ownerDoc(this), tr = doc.createElement('tr');
      if (!isTable) {
        if (index === -1 || index === rows.length) { this.appendChild(tr); }
        else { this.insertBefore(tr, rows[index]); }
        return tr;
      }
      if (rows.length === 0) {
        var tbody = lastChildTag(this, 'TBODY');
        if (!tbody) { tbody = doc.createElement('tbody'); this.appendChild(tbody); }
        tbody.appendChild(tr);
      } else if (index === -1 || index === rows.length) {
        var lastRow = rows[rows.length - 1];
        lastRow.parentNode.appendChild(tr);
      } else {
        var ref = rows[index];
        ref.parentNode.insertBefore(tr, ref);
      }
      return tr;
    };
    EP.deleteRow = function (index) {
      if (this.tagName !== 'TABLE' && this.tagName !== 'THEAD' && this.tagName !== 'TBODY' && this.tagName !== 'TFOOT') {
        return undefined;
      }
      index = index | 0;
      var isTable = this.tagName === 'TABLE';
      var rows = isTable ? tableRows(this) : childRowsOf(this);
      if (index === -1) { index = rows.length - 1; }
      if (index < 0 || index >= rows.length) { throw indexSizeError(); }
      var row = rows[index];
      row.parentNode.removeChild(row);
    };
    EP.insertCell = function (index) {
      if (this.tagName !== 'TR') { return undefined; }
      if (index === undefined) index = -1;
      index = index | 0;
      var cells = rowCells(this);
      if (index < -1 || index > cells.length) { throw indexSizeError(); }
      var td = ownerDoc(this).createElement('td');
      if (index === -1 || index === cells.length) { this.appendChild(td); }
      else { this.insertBefore(td, cells[index]); }
      return td;
    };
    EP.deleteCell = function (index) {
      if (this.tagName !== 'TR') { return undefined; }
      index = index | 0;
      var cells = rowCells(this);
      if (index === -1) { index = cells.length - 1; }
      if (index < 0 || index >= cells.length) { throw indexSizeError(); }
      this.removeChild(cells[index]);
    };
    // createTHead/createTFoot REUSE an existing section; createTBody always makes a new one;
    // createCaption reuses. thead is inserted before the first tbody/tfoot/tr; tfoot and tbody append.
    function createOrGetSection(table, tag) {
      var existing = firstChildTag(table, tag);
      if (existing) return existing;
      var doc = ownerDoc(table), sec = doc.createElement(tag.toLowerCase());
      if (tag === 'THEAD') {
        var before = null, c = table.children;
        for (var i = 0; i < c.length; i++) {
          var tn = c[i].tagName;
          if (tn === 'TBODY' || tn === 'TFOOT' || tn === 'TR') { before = c[i]; break; }
        }
        if (before) { table.insertBefore(sec, before); } else { table.appendChild(sec); }
      } else {
        table.appendChild(sec);
      }
      return sec;
    }
    EP.createTHead = function () { return this.tagName === 'TABLE' ? createOrGetSection(this, 'THEAD') : undefined; };
    EP.createTFoot = function () { return this.tagName === 'TABLE' ? createOrGetSection(this, 'TFOOT') : undefined; };
    EP.createTBody = function () {
      if (this.tagName !== 'TABLE') return undefined;
      var doc = ownerDoc(this), tb = doc.createElement('tbody'), last = lastChildTag(this, 'TBODY');
      if (last && last.nextSibling) { this.insertBefore(tb, last.nextSibling); }
      else { this.appendChild(tb); }
      return tb;
    };
    EP.createCaption = function () {
      if (this.tagName !== 'TABLE') return undefined;
      var existing = firstChildTag(this, 'CAPTION');
      if (existing) return existing;
      var doc = ownerDoc(this), cap = doc.createElement('caption');
      if (this.firstChild) { this.insertBefore(cap, this.firstChild); } else { this.appendChild(cap); }
      return cap;
    };
    function deleteFirstSection(table, tag) {
      if (table.tagName !== 'TABLE') return undefined;
      var s = firstChildTag(table, tag);
      if (s) { table.removeChild(s); }
    }
    EP.deleteTHead = function () { return deleteFirstSection(this, 'THEAD'); };
    EP.deleteTFoot = function () { return deleteFirstSection(this, 'TFOOT'); };
    EP.deleteCaption = function () { return deleteFirstSection(this, 'CAPTION'); };
  }

  // ── Typed numeric input values — `input.valueAsNumber` (get/set) + `stepUp`/`stepDown`.
  //
  // Every numeric spinner, range slider, quantity stepper and form-validation library reads/writes the
  // NUMBER behind a control, not its string: `input.valueAsNumber` was `undefined` and `stepUp`/`stepDown`
  // threw (not a function), so a "+"/"−" quantity button or a `valueAsNumber = total` assignment did
  // nothing. This covers `type=number` and `type=range` (the two that carry a live number in the value);
  // date/time typed values are a separate, epoch-arithmetic follow-on.
  function numericInputType(el) {
    if (!el || el.tagName !== 'INPUT') return null;
    var t = (el.getAttribute('type') || 'text').toLowerCase();
    return (t === 'number' || t === 'range') ? t : null;
  }
  function inputNumber(el) {
    var v = el.value;
    if (v === '' || v == null) return NaN;
    var n = Number(v);
    return n; // Number('') is 0, but we already excluded '' — an invalid string gives NaN, as the spec wants
  }
  // ── Date/time typed values — every date picker reads `input.valueAsDate` / `valueAsNumber` for a real
  // Date / epoch and writes `valueAsDate = d` to set the control. All arithmetic is UTC (a date control
  // has no timezone, per spec), so a `type=date` round-trips regardless of the host timezone.
  function inputType(el) {
    return (el && el.tagName === 'INPUT') ? (el.getAttribute('type') || 'text').toLowerCase() : null;
  }
  function pad(n, w) { n = '' + n; while (n.length < w) n = '0' + n; return n; }
  function parseDate(s) { // YYYY-MM-DD → [y,m,d] (1-based month), or null
    var m = /^(\d{4,})-(\d{2})-(\d{2})$/.exec(s || '');
    if (!m) return null;
    var y = +m[1], mo = +m[2], d = +m[3];
    return (mo >= 1 && mo <= 12 && d >= 1 && d <= 31) ? [y, mo, d] : null;
  }
  function parseMonth(s) { // YYYY-MM → [y,m]
    var m = /^(\d{4,})-(\d{2})$/.exec(s || '');
    if (!m) return null;
    var mo = +m[2];
    return (mo >= 1 && mo <= 12) ? [+m[1], mo] : null;
  }
  function parseTime(s) { // HH:MM[:SS[.mmm]] → ms since midnight, or null
    var m = /^(\d{2}):(\d{2})(?::(\d{2})(?:\.(\d{1,3}))?)?$/.exec(s || '');
    if (!m) return null;
    var hh = +m[1], mm = +m[2], ss = m[3] ? +m[3] : 0, ms = m[4] ? +(m[4] + '00').slice(0, 3) : 0;
    if (hh > 23 || mm > 59 || ss > 59) return null;
    return ((hh * 60 + mm) * 60 + ss) * 1000 + ms;
  }
  function parseDateTimeLocal(s) { // YYYY-MM-DDTHH:MM[:SS[.mmm]] → UTC ms (local time read AS-IF UTC), or NaN
    var m = /^(\d{4,})-(\d{2})-(\d{2})[T ](\d{2}):(\d{2})(?::(\d{2})(?:\.(\d{1,3}))?)?$/.exec(s || '');
    if (!m) return NaN;
    var y = +m[1], mo = +m[2], d = +m[3], hh = +m[4], mm = +m[5],
      ss = m[6] ? +m[6] : 0, ms = m[7] ? +(m[7] + '00').slice(0, 3) : 0;
    if (mo < 1 || mo > 12 || d < 1 || d > 31 || hh > 23 || mm > 59 || ss > 59) return NaN;
    return Date.UTC(y, mo - 1, d, hh, mm, ss, ms);
  }
  function parseWeek(s) { // YYYY-Www → [isoYear, week] or null
    var m = /^(\d{4,})-W(\d{2})$/.exec(s || '');
    if (!m) return null;
    var w = +m[2];
    return (w >= 1 && w <= 53) ? [+m[1], w] : null;
  }
  // ISO 8601 week arithmetic (weeks start Monday; week 1 contains the year's first Thursday / Jan 4).
  function isoWeekStartMs(y, w) { // UTC ms of the Monday 00:00 that starts week `w` of ISO year `y`
    var jan4 = Date.UTC(y, 0, 4);
    var jan4Day = new Date(jan4).getUTCDay() || 7; // Mon=1..Sun=7
    var week1Mon = jan4 - (jan4Day - 1) * 86400000;
    return week1Mon + (w - 1) * 7 * 86400000;
  }
  function isoWeekOf(dt) { // Date → [isoYear, week] of the ISO week containing dt (UTC)
    var d = new Date(Date.UTC(dt.getUTCFullYear(), dt.getUTCMonth(), dt.getUTCDate()));
    var dayNum = d.getUTCDay() || 7;
    d.setUTCDate(d.getUTCDate() + 4 - dayNum); // step to the Thursday of this week — its year is the ISO year
    var yearStart = Date.UTC(d.getUTCFullYear(), 0, 1);
    var weekNo = Math.ceil(((d.getTime() - yearStart) / 86400000 + 1) / 7);
    return [d.getUTCFullYear(), weekNo];
  }
  function typedNumber(el) {
    var t = inputType(el);
    if (t === 'number' || t === 'range') return inputNumber(el);
    if (t === 'date') { var d = parseDate(el.value); return d ? Date.UTC(d[0], d[1] - 1, d[2]) : NaN; }
    if (t === 'month') { var mo = parseMonth(el.value); return mo ? (mo[0] - 1970) * 12 + (mo[1] - 1) : NaN; }
    if (t === 'time') { var ms = parseTime(el.value); return ms === null ? NaN : ms; }
    if (t === 'datetime-local') { return parseDateTimeLocal(el.value); } // UTC ms of the local datetime
    if (t === 'week') { var wk = parseWeek(el.value); return wk ? isoWeekStartMs(wk[0], wk[1]) : NaN; }
    return NaN;
  }
  function typedDate(el) {
    var t = inputType(el);
    if (t === 'date') { var d = parseDate(el.value); return d ? new Date(Date.UTC(d[0], d[1] - 1, d[2])) : null; }
    if (t === 'month') { var mo = parseMonth(el.value); return mo ? new Date(Date.UTC(mo[0], mo[1] - 1, 1)) : null; }
    if (t === 'time') { var ms = parseTime(el.value); return ms === null ? null : new Date(ms); }
    if (t === 'week') { var wk = parseWeek(el.value); return wk ? new Date(isoWeekStartMs(wk[0], wk[1])) : null; }
    return null; // number/range/datetime-local: valueAsDate does not apply (datetime-local carries valueAsNumber only)
  }
  function formatTyped(t, dt) {
    if (dt === null || dt === undefined || isNaN(+dt)) return '';
    if (t === 'date') return pad(dt.getUTCFullYear(), 4) + '-' + pad(dt.getUTCMonth() + 1, 2) + '-' + pad(dt.getUTCDate(), 2);
    if (t === 'month') return pad(dt.getUTCFullYear(), 4) + '-' + pad(dt.getUTCMonth() + 1, 2);
    if (t === 'time') {
      var s = pad(dt.getUTCHours(), 2) + ':' + pad(dt.getUTCMinutes(), 2);
      if (dt.getUTCSeconds() || dt.getUTCMilliseconds()) s += ':' + pad(dt.getUTCSeconds(), 2);
      if (dt.getUTCMilliseconds()) s += '.' + pad(dt.getUTCMilliseconds(), 3);
      return s;
    }
    if (t === 'datetime-local') {
      var s = pad(dt.getUTCFullYear(), 4) + '-' + pad(dt.getUTCMonth() + 1, 2) + '-' + pad(dt.getUTCDate(), 2) +
        'T' + pad(dt.getUTCHours(), 2) + ':' + pad(dt.getUTCMinutes(), 2);
      if (dt.getUTCSeconds() || dt.getUTCMilliseconds()) s += ':' + pad(dt.getUTCSeconds(), 2);
      if (dt.getUTCMilliseconds()) s += '.' + pad(dt.getUTCMilliseconds(), 3);
      return s;
    }
    if (t === 'week') { var wk = isoWeekOf(dt); return pad(wk[0], 4) + '-W' + pad(wk[1], 2); }
    return '';
  }
  function numAttr(el, name) {
    var a = el.getAttribute(name);
    if (a === null || a === undefined || a === '') return null;
    var n = Number(a);
    return isFinite(n) ? n : null;
  }
  function stepBy(el, n) {
    var type = numericInputType(el);
    if (!type) return; // stepUp/stepDown only apply to stepped controls
    var step = numAttr(el, 'step');
    if (step === null || step <= 0) step = 1; // default step is 1 for number and range
    var min = numAttr(el, 'min');
    var max = numAttr(el, 'max');
    var cur = inputNumber(el);
    if (isNaN(cur)) cur = min !== null ? min : 0; // an empty control steps from its min (or 0)
    var next = cur + n * step;
    if (min !== null && next < min) next = min;
    if (max !== null && next > max) next = max;
    // Trim floating-point fuzz from repeated additions (0.1 + 0.2 …) without disturbing integers.
    next = Math.round(next * 1e6) / 1e6;
    el.value = String(next);
  }
  if (EP) {
    Object.defineProperty(EP, 'valueAsNumber', {
      configurable: true, enumerable: false,
      get: function () {
        if (this.tagName !== 'INPUT') return undefined;
        return typedNumber(this);
      },
      set: function (v) {
        var t = inputType(this);
        if (!t) return;
        var n = Number(v);
        if (t === 'number' || t === 'range') { this.value = isFinite(n) ? String(n) : ''; return; }
        // A date/time type takes the number as the same epoch the getter produced; reformat it back.
        if (t === 'date' || t === 'month' || t === 'time' || t === 'datetime-local' || t === 'week') {
          this.value = isFinite(n) ? formatTyped(t, t === 'month' ? new Date(Date.UTC(1970, n, 1)) : new Date(n)) : '';
        }
      },
    });
    // `input.valueAsDate` — the Date behind a date/time control (null when empty/invalid or N/A); the
    // setter writes the control's string from a Date (or clears it for null).
    Object.defineProperty(EP, 'valueAsDate', {
      configurable: true, enumerable: false,
      get: function () {
        if (this.tagName !== 'INPUT') return undefined;
        return typedDate(this);
      },
      set: function (d) {
        var t = inputType(this);
        if (t !== 'date' && t !== 'month' && t !== 'time' && t !== 'week') return;
        this.value = (d === null || d === undefined) ? '' : formatTyped(t, d);
      },
    });
    EP.stepUp = function (n) { stepBy(this, n === undefined ? 1 : (n | 0)); };
    EP.stepDown = function (n) { stepBy(this, -(n === undefined ? 1 : (n | 0))); };
    // `progress.position` — the completion fraction a progress bar's script reads (value/max in [0,1]),
    // or -1 when the bar is INDETERMINATE (no `value` attribute). It was `undefined`, so a script driving
    // an upload/download bar off `position` got nothing.
    Object.defineProperty(EP, 'position', {
      configurable: true, enumerable: false,
      get: function () {
        if (this.tagName !== 'PROGRESS') return undefined;
        if (!this.hasAttribute('value')) return -1; // indeterminate
        var max = numAttr(this, 'max');
        if (max === null || max <= 0) max = 1; // default max is 1
        var val = numAttr(this, 'value');
        if (val === null || val < 0) val = 0;
        if (val > max) val = max;
        return val / max;
      },
    });
  }

  // ── `element.form` — the FORM OWNER of a form-associated element.
  //
  // `input.form` was `undefined`, so every form library that groups controls by their owning form
  // (`input.form === thisForm`), and every framework that reads `el.form` to find where to submit, got
  // nothing — including the `form=` REASSOCIATION case, where a control lives OUTSIDE the `<form>` and
  // names it by id. This also silently broke `ElementInternals.form`, which delegates to `host.form`.
  //
  // The owner is: if the element carries a `form=` attribute, the element with that id **iff it is a
  // `<form>`** (an id pointing at a non-form yields NO owner, per spec — not the nearest ancestor); else
  // the nearest ancestor `<form>`. An `<option>` reports its `<select>`'s owner; a `<label>` reports its
  // labeled control's owner.
  var FORM_ASSOCIATED = { INPUT: 1, SELECT: 1, TEXTAREA: 1, BUTTON: 1, FIELDSET: 1, OBJECT: 1, OUTPUT: 1 };
  function formOwner(el) {
    var fa = el.getAttribute ? el.getAttribute('form') : null;
    if (fa !== null && fa !== undefined) {
      var doc = ownerDoc(el);
      var f = (doc && doc.getElementById) ? doc.getElementById(fa) : null;
      return (f && f.tagName === 'FORM') ? f : null;
    }
    return ancestorTag(el, 'FORM');
  }
  if (EP) {
    Object.defineProperty(EP, 'form', {
      configurable: true,
      enumerable: false,
      get: function () {
        var t = this.tagName;
        if (FORM_ASSOCIATED[t]) { return formOwner(this); }
        if (t === 'OPTION') { var sel = ancestorTag(this, 'SELECT'); return sel ? formOwner(sel) : null; }
        if (t === 'LABEL') { var c = this.control; return c ? formOwner(c) : null; }
        return undefined; // not a form-associated element — no such property
      },
    });
  }

  // ── The `<select>` WRITE API — add/remove options, the way every non-framework dropdown builder does.
  //
  // Two silent wrongs, both in the everyday JS-driven `<select>` population path (country pickers,
  // dependent/cascading dropdowns, "add another" rows):
  //   * `select.add()` was `undefined` — so the primary method for inserting an option threw.
  //   * `select.remove(0)` DETACHED THE WHOLE SELECT. With no own `remove(index)`, the call fell through
  //     to the inherited `ChildNode.remove()`, which ignores the argument and tears the control out of the
  //     form. `sel.remove(0)` means "remove option 0", not "delete the select" — this was data corruption
  //     dressed as a working method.
  //
  // The spec overloads `remove`: `select.remove(index)` removes `options[index]`; `select.remove()` with
  // no argument keeps the legacy `ChildNode.remove` (detach-self) behaviour. We must preserve that for
  // every OTHER element, so the wrapper delegates to the original `remove` on the no-index path.
  function selectAdd(select, element, before) {
    if (before === undefined || before === null) { select.appendChild(element); return; }
    if (typeof before === 'number') {
      var opts = select.options, b = before | 0;
      if (b >= 0 && b < opts.length) { var ref = opts[b]; ref.parentNode.insertBefore(element, ref); }
      else { select.appendChild(element); }
      return;
    }
    // `before` is an element: insert immediately before it, in its OWN parent (which may be an
    // `<optgroup>` inside the select) — but only if it actually lives inside this select; otherwise append.
    var p = before;
    while (p && p !== select) { p = p.parentNode; }
    if (p === select && before.parentNode) { before.parentNode.insertBefore(element, before); }
    else { select.appendChild(element); }
  }
  // `HTMLOptionsCollection` methods, hung on the (fresh) array the native `options` getter returns.
  function decorateOptions(select, arr) {
    if (!arr) return arr;
    arr.namedItem = function (name) {
      for (var i = 0; i < arr.length; i++) {
        var o = arr[i];
        if (o.id === name || (o.getAttribute && o.getAttribute('name') === name)) return o;
      }
      return null;
    };
    arr.add = function (element, before) { selectAdd(select, element, before); };
    arr.remove = function (index) {
      index = index | 0;
      if (index >= 0 && index < arr.length) { var o = arr[index]; o.parentNode.removeChild(o); }
    };
    // The `.length` SETTER — the old-school "clear the dropdown" idiom `select.options.length = 0`
    // (and the resize `= n`). On a bare Array this truncated the SNAPSHOT the getter had just handed
    // back and left the DOM untouched — a dead expando: the `<option>`s stayed, and the very next
    // `select.options` read them right back. HTMLOptionsCollection.length is a LIVE, writable accessor
    // over the select's option list, so wrap the (decorated) array in a Proxy whose `length` reads the
    // live option count and whose `length =` routes to the already-correct native `select.length`
    // setter (`el_set_select_length`: truncate removes trailing options from their own parents, grow
    // appends bare `<option>`s). Everything else — indexed access, iteration, `namedItem`/`add`/
    // `remove`, and the Array methods pages call on the snapshot — passes straight through to `arr`,
    // so no existing use regresses; `Array.isArray`/`instanceof Array`/spread all see the array target.
    return new Proxy(arr, {
      get: function (t, k) {
        if (k === 'length') return select.length; // live option count, not the frozen snapshot's
        return t[k];
      },
      set: function (t, k, v) {
        if (k === 'length') { select.length = v; return true; } // truncate/grow the LIVE DOM
        t[k] = v;
        return true;
      },
    });
  }
  if (EP) {
    // `select.add(element[, before])` — only selects have it (a `<div>.add` stays undefined, as in Chrome).
    Object.defineProperty(EP, 'add', {
      configurable: true, enumerable: false,
      get: function () {
        if (this.tagName !== 'SELECT') return undefined;
        var self = this;
        return function (element, before) { selectAdd(self, element, before); };
      },
    });
    // Override `remove` for the whole element prototype, but delegate to the original for every case
    // except `select.remove(<index>)` — so `div.remove()` / `select.remove()` still detach the node.
    var origRemove = EP.remove;
    if (typeof origRemove === 'function') {
      EP.remove = function (index) {
        if (this.tagName === 'SELECT' && arguments.length > 0 && index !== undefined && index !== null) {
          var i = index | 0, opts = this.options;
          if (i >= 0 && i < opts.length) { var o = opts[i]; o.parentNode.removeChild(o); }
          return undefined;
        }
        return origRemove.apply(this, arguments);
      };
    }
    // `.text` — a small family of elements expose their text content under `.text`, and all were dead
    // expandos. `<option>.text` is the LABEL with ASCII-whitespace runs collapsed and trimmed (the single
    // most common way a page recovers the chosen option). `<a>.text`, `<script>.text` and `<title>.text`
    // are the RAW text content (link label / inline script source / page title) — read AND settable. On any
    // OTHER element the getter is `undefined` and the setter preserves the ordinary expando (`div.text = x`)
    // by materialising an own data property, so nothing that assigned `.text` to a plain element regresses.
    var RAW_TEXT_TAGS = { A: 1, SCRIPT: 1, TITLE: 1 };
    Object.defineProperty(EP, 'text', {
      configurable: true, enumerable: false,
      get: function () {
        var t = this.tagName;
        if (t === 'OPTION') {
          var s = this.textContent || '';
          return s.replace(/[ \t\n\f\r]+/g, ' ').replace(/^ | $/g, '');
        }
        if (RAW_TEXT_TAGS[t]) return this.textContent || '';
        return undefined;
      },
      set: function (v) {
        var t = this.tagName;
        if (t === 'OPTION' || RAW_TEXT_TAGS[t]) { this.textContent = v == null ? '' : String(v); return; }
        Object.defineProperty(this, 'text', { value: v, writable: true, enumerable: true, configurable: true });
      },
    });
    // Decorate the native `options` array with the HTMLOptionsCollection write methods.
    var optsProto = ownerOf(EP, 'options');
    if (optsProto) {
      var od = Object.getOwnPropertyDescriptor(optsProto, 'options');
      if (od && typeof od.get === 'function') {
        var origOptions = od.get;
        Object.defineProperty(optsProto, 'options', {
          configurable: true, enumerable: od.enumerable,
          get: function () {
            var el = this, arr = origOptions.call(el);
            return (el.tagName === 'SELECT' && arr) ? decorateOptions(el, arr) : arr;
          },
        });
      }
    }
  }
})();
"#;

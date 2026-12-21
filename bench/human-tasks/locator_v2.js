// H2 v2 locator (pre-registered in README.md "v2"). Same script in both arms (manuk MANUK_RENDER_EVAL, Chrome Runtime.evaluate).
// Differences from locator.js (v1, kept unchanged so the v1 row stays reproducible):
//   * `consent`: the first visible button/link in the FIRST viewport whose visible text is an exact accept label.
//   * band candidates: when no candidate is in the first viewport, a candidate whose centre lies in document y
//     [H, 1.9H) is returned with below=1 (y is its document y, i.e. the viewport y at scroll 0). The arm scrolls one PageDown.
//   * docH: document height, so the arm can bound a PageDown on short pages.
// Prints one JSON object (string) of viewport-relative boxes at scroll 0.
(function () {
  var W = 1024, H = 692;
  var ACCEPT = ['accept', 'accept all', 'accept all cookies', 'accept cookies', 'i accept', 'i agree', 'agree',
                'allow all', 'allow cookies', 'got it', 'i understand'];
  function geo(e, band) {
    var r = e.getBoundingClientRect();
    if (r.width < 8 || r.height < 8) return null;
    var cx = r.left + r.width / 2, cy = r.top + r.height / 2;
    if (cx < 0 || cx >= W) return null;
    if (band) { if (cy < H || cy >= 1.9 * H) return null; }
    else if (cy < 0 || cy >= H) return null;
    var s = getComputedStyle(e);
    if (s.visibility === 'hidden' || s.display === 'none' || s.opacity === '0') return null;
    return { x: Math.round(cx), y: Math.round(cy), l: Math.round(r.left), t: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height), below: band ? 1 : 0 };
  }
  // first viewport first; the band only when nothing in the viewport matches
  function firstOf(sels, ok) {
    for (var pass = 0; pass < 2; pass++) {
      for (var i = 0; i < sels.length; i++) {
        var els = document.querySelectorAll(sels[i]);
        for (var j = 0; j < els.length; j++) {
          if (ok && !ok(els[j])) continue;
          var b = geo(els[j], pass === 1);
          if (b) return b;
        }
      }
    }
    return null;
  }
  var textual = function (e) { var t = (e.getAttribute('type') || 'text').toLowerCase(); return ['text', 'search', 'email', 'tel', 'url', ''].indexOf(t) >= 0 && !e.disabled && !e.readOnly; };
  var out = {};
  out.docH = Math.max(document.documentElement.scrollHeight, document.body ? document.body.scrollHeight : 0);
  out.consent = null;
  var cs = document.querySelectorAll('button, a, [role=button], input[type=button], input[type=submit]');
  for (var c = 0; c < cs.length && !out.consent; c++) {
    var el = cs[c];
    var txt = ((el.innerText || el.value || el.getAttribute('aria-label') || '') + '').trim().toLowerCase().replace(/\s+/g, ' ');
    if (ACCEPT.indexOf(txt) < 0) continue;
    var cb = geo(el, false); if (cb) out.consent = cb;
  }
  out.search = firstOf(['input[type=search]', '[role=searchbox]', 'input[name=q]', 'input[name=search]', 'input[name=query]', 'input[name=text]', 'input[name=wd]', 'input[type=text]', 'input:not([type])', '[role=combobox]'], function (e) { return e.tagName !== 'INPUT' || textual(e); });
  out.form = firstOf(['input[type=email]', 'input[name=username]', 'input[name=login]', 'input[type=text]', 'input:not([type])', 'input[type=tel]', 'input[type=search]'], textual);
  out.menu = firstOf(['[aria-haspopup]:not([aria-haspopup=false])', '[aria-expanded=false]', 'summary', 'button[aria-controls]', 'button[class*=menu i]', '[class*=hamburger i]', 'button[aria-label*=menu i]', 'button']);
  out.video = firstOf(['video'], function (e) { return e.getBoundingClientRect().width >= 100; }) ||
    firstOf(['[aria-label*=play i]', 'button[class*=play i]', '[class*=play-button i]', 'iframe[src*=youtube]', 'iframe[src*=vimeo]']);
  out.links = [];
  var seen = {}, as = document.querySelectorAll('a[href]');
  for (var pass = 0; pass < 2 && out.links.length < 3; pass++) {
    for (var i = 0; i < as.length && out.links.length < 3; i++) {
      var a = as[i], h = a.getAttribute('href') || '';
      if (!h || h.charAt(0) === '#' || /^(javascript|mailto|tel):/i.test(h)) continue;
      if (a.href === location.href || seen[a.href]) continue;
      if (a.getAttribute('target') === '_blank') continue;
      var b = geo(a, pass === 1); if (!b) continue;
      seen[a.href] = 1; b.href = a.href; out.links.push(b);
    }
  }
  return JSON.stringify(out);
})()

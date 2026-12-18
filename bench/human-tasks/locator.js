// H2 locator: the same script runs in manuk (MANUK_RENDER_EVAL) and in Chrome (Runtime.evaluate).
// Viewport is fixed at 1024x692 in both arms. Prints/returns one JSON object of viewport-relative boxes.
(function () {
  var W = 1024, H = 692;
  function box(e) {
    var r = e.getBoundingClientRect();
    if (r.width < 8 || r.height < 8) return null;
    var cx = r.left + r.width / 2, cy = r.top + r.height / 2;
    if (cx < 0 || cy < 0 || cx >= W || cy >= H) return null;
    var s = getComputedStyle(e);
    if (s.visibility === 'hidden' || s.display === 'none' || s.opacity === '0') return null;
    return { x: Math.round(cx), y: Math.round(cy), l: Math.round(r.left), t: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height) };
  }
  function firstOf(sels, ok) {
    for (var i = 0; i < sels.length; i++) {
      var els = document.querySelectorAll(sels[i]);
      for (var j = 0; j < els.length; j++) {
        if (ok && !ok(els[j])) continue;
        var b = box(els[j]);
        if (b) return b;
      }
    }
    return null;
  }
  var textual = function (e) { var t = (e.getAttribute('type') || 'text').toLowerCase(); return ['text', 'search', 'email', 'tel', 'url', ''].indexOf(t) >= 0 && !e.disabled && !e.readOnly; };
  var out = {};
  out.search = firstOf(['input[type=search]', '[role=searchbox]', 'input[name=q]', 'input[name=search]', 'input[name=query]', 'input[name=text]', 'input[name=wd]', 'input[type=text]', 'input:not([type])', '[role=combobox]'], function (e) { return e.tagName !== 'INPUT' || textual(e); });
  out.form = firstOf(['input[type=email]', 'input[name=username]', 'input[name=login]', 'input[type=text]', 'input:not([type])', 'input[type=tel]', 'input[type=search]'], textual);
  out.menu = firstOf(['[aria-haspopup]:not([aria-haspopup=false])', '[aria-expanded=false]', 'summary', 'button[aria-controls]', 'button[class*=menu i]', '[class*=hamburger i]', 'button[aria-label*=menu i]', 'button']);
  out.video = firstOf(['video'], function (e) { return e.getBoundingClientRect().width >= 100; }) ||
    firstOf(['[aria-label*=play i]', 'button[class*=play i]', '[class*=play-button i]', 'iframe[src*=youtube]', 'iframe[src*=vimeo]']);
  out.links = [];
  var seen = {}, as = document.querySelectorAll('a[href]');
  for (var i = 0; i < as.length && out.links.length < 3; i++) {
    var a = as[i], h = a.getAttribute('href') || '';
    if (!h || h.charAt(0) === '#' || /^(javascript|mailto|tel):/i.test(h)) continue;
    if (a.href === location.href || seen[a.href]) continue;
    if (a.getAttribute('target') === '_blank') continue;
    var b = box(a); if (!b) continue;
    seen[a.href] = 1; b.href = a.href; out.links.push(b);
  }
  return JSON.stringify(out);
})()

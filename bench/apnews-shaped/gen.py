#!/usr/bin/env python3
"""Deterministic offline stand-in for the apnews.com cascade shape (USABLE.1.b.a.a.a.b.b.a.a.a).

Why: live apnews.com returns a Cloudflare "Just a moment..." 403 to plain clients (2026-12-25), so the
real page cannot be captured. This generator reproduces the SHAPE that the :has() and pseudo cascade
paths care about: ~26k elements, ~30 stylesheets, ~9k rules with :has() subjects in every position,
::before/::after on many classes, and attribute/sibling selectors. It is NOT apnews and no number taken
on it may be reported as an apnews number.

Usage: python3 gen.py [out_dir]   (default: ./out, not committed; output is byte-identical per run)
"""
import os
import random
import sys

SEED = 20261225
SECTIONS = 180          # top-level <section class="Page-block">
CARDS_PER_SECTION = 6   # each card ~ 24 elements
SHEETS = 30
RULES_PER_SHEET = 300
ROUNDS = 30             # script rounds, each flips classes then forces a reflow

out_dir = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), "out")
os.makedirs(out_dir, exist_ok=True)
rng = random.Random(SEED)

WORDS = ["Page", "PageList", "Card", "Media", "Headline", "Byline", "Lead", "Ad", "Nav", "Tile",
         "Caption", "Meta", "Tag", "Promo", "Grid", "Row", "Col", "Badge", "Stack", "Wrap", "Inner",
         "Icon", "Label", "Hero", "Rail", "Footer", "Header", "Body", "Item", "Link", "Title", "Date"]
CLASSES = [f"{w}-{s}" for w in WORDS for s in ["a", "b", "c", "main", "alt", "sticky", "x", "y"]]  # 264
TAGS = ["div", "span", "a", "li", "p", "h2", "figure", "img", "button", "ul"]


def cls(k=2):
    return " ".join(rng.sample(CLASSES, rng.randint(1, k)))


# ---- stylesheets -------------------------------------------------------------------------------
def selector():
    r = rng.random()
    c = rng.choice(CLASSES)
    d = rng.choice(CLASSES)
    if r < 0.22:
        return f".{c} > .{d}:has(> .{rng.choice(CLASSES)})"
    if r < 0.36:
        return f".{c}:has(.{d}) .{rng.choice(CLASSES)}"
    if r < 0.44:
        return f"section.{c} *:has(img) > .{d}"
    if r < 0.52:
        return f".{c}::before"
    if r < 0.58:
        return f".{c}::after"
    if r < 0.66:
        return f".{c} ~ .{d} .{rng.choice(CLASSES)}"
    if r < 0.72:
        return f"[data-{rng.choice(['pos', 'kind', 'slot'])}=\"{rng.randint(1, 9)}\"] .{c}"
    if r < 0.80:
        return f".{c} + .{d}"
    if r < 0.90:
        return f".{c}.{d}"
    return f".{c} .{d} .{rng.choice(CLASSES)}"


def decls():
    props = ["margin: 0 4px", "padding: 2px 6px", "color: #223", "font-size: 14px", "display: block",
             "width: 100%", "line-height: 1.4", "flex-grow: 1", "position: relative", "gap: 8px"]
    return "; ".join(rng.sample(props, rng.randint(1, 3)))


sheets = []
for i in range(SHEETS):
    lines = [f"/* sheet {i} */"]
    for _ in range(RULES_PER_SHEET):
        lines.append(f"{selector()} {{ {decls()} }}")
    sheets.append("\n".join(lines))
    with open(os.path.join(out_dir, f"sheet-{i:02d}.css"), "w") as f:
        f.write(sheets[-1] + "\n")

# ---- document ----------------------------------------------------------------------------------
def card():
    parts = [f'<div class="{cls()}"><figure class="{cls()}"><img alt="" src="x.jpg" width="300" height="200"></figure>']
    parts.append(f'<div class="{cls()}"><h2 class="{cls()}"><a class="{cls()}" href="#">Headline text here</a></h2>')
    parts.append(f'<p class="{cls()}">Lead paragraph text for the card with some words in it. </p>')
    parts.append(f'<ul class="{cls()}">' + "".join(
        f'<li class="{cls()}"><span class="{cls()}">Item {k}</span><button class="{cls()}">b</button></li>'
        for k in range(3)) + "</ul></div>")
    parts.append(f'<span class="{cls()}" data-slot="{rng.randint(1, 9)}">meta</span></div>')
    return "".join(parts)


body = []
for s in range(SECTIONS):
    body.append(f'<section class="Page-block {rng.choice(CLASSES)}" data-kind="{rng.randint(1, 9)}">')
    body.append(f'<header class="{cls()}"><h1 class="{cls()}">Section {s}</h1><nav class="{cls()}">'
                + "".join(f'<a class="{cls()}" href="#">n{k}</a>' for k in range(4)) + "</nav></header>")
    body.append(f'<div class="{cls()}">' + "".join(card() for _ in range(CARDS_PER_SECTION)) + "</div>")
    body.append("</section>")

links = "".join(f'<link rel="stylesheet" href="sheet-{i:02d}.css">' for i in range(SHEETS))
# Script-driven restyles, as on the live page (USABLE1b.md: 30 forced reflows from geometry reads in
# script rounds, each one a restyle): every round flips a class on a slice of cards, then reads layout.
script = """<script>
(function () {
  var cards = document.querySelectorAll('.Page-block div');
  for (var round = 0; round < __ROUNDS__; round++) {
    for (var i = round % 7; i < cards.length; i += 7) {
      cards[i].classList.toggle('Card-alt');
    }
    var h = document.body.offsetHeight;   // forced reflow -> cascade + layout, once per round
  }
})();
</script>""".replace("__ROUNDS__", str(ROUNDS))
html = ("<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>apnews-shaped fixture</title>"
        + links + "</head><body>" + "".join(body) + script + "</body></html>\n")
with open(os.path.join(out_dir, "index.html"), "w") as f:
    f.write(html)
print(f"wrote {out_dir}: {html.count('<')} '<' chars, {SHEETS} sheets x {RULES_PER_SHEET} rules")

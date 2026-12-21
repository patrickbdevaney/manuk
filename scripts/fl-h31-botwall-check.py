#!/usr/bin/env python3
"""FL.H3.1 gate: a bot-wall verdict must match what headless Chrome (pinned) actually got.

Reads docs/sprint/fl/botwall/<id>.chrome.html.gz (the Chrome --dump-dom of one paired run) and the
expected verdict for each site. A Chrome capture counts as walled iff it is a challenge shell:
challenge-vendor markers present AND under 60 visible words. verdict 'noref' requires walled; 'engine-fix'
requires NOT walled. Exit 1 on any mismatch.
usage: python3 -I scripts/fl-h31-botwall-check.py [--force-verdict ID=VERDICT ...]   (red-proof: forced mismatch)
"""
import gzip, html, re, sys, os

BASE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "docs", "sprint", "fl", "botwall")
CHROME_VER = "145.0.7632.116"
# id, url, expected verdict (pre-registered from the census; a mismatch is a finding, not a rubric edit)
SITES = [
    ("h10", "https://apnews.com/", "noref"),
    ("h20", "https://www.amazon.com/", "noref"),
    ("h22", "https://www.etsy.com/", "noref"),
    ("h36", "https://stackoverflow.com/", "noref"),
    ("h43", "https://www.paypal.com/signin", "noref"),
    ("h14", "https://www.twitch.tv/", "engine-fix"),
]
VENDOR_RE = re.compile(r"cf-chl|challenge-platform|Just a moment|captcha-delivery|datadome|awsWafCookieDomainList|gokuProps|x-kpsdk", re.I)

def visible(s):
    t = re.sub(r"(?is)<(script|style|noscript)[^>]*>.*?</\1>", " ", s)
    return html.unescape(re.sub(r"<[^>]+>", " ", t)).split()

def main():
    force = dict(a.split("=", 1) for a in sys.argv[1:] if "=" in a)
    bad = 0
    print("id\turl\tvendor_markers\tvisible_words\tchrome_walled\tverdict\tchrome_ver")
    for sid, url, expect in SITES:
        s = gzip.open(os.path.join(BASE, sid + ".chrome.html.gz"), "rt", encoding="utf-8", errors="replace").read()
        markers = sorted(set(m.lower() for m in VENDOR_RE.findall(s)))
        words = len(visible(s))
        walled = bool(markers) and words < 60
        verdict = force.get(sid, expect)
        ok = (verdict == "noref") == walled
        bad += (not ok)
        print(f"{sid}\t{url}\t{','.join(markers) or '-'}\t{words}\t{'yes' if walled else 'no'}\t{verdict}\t{CHROME_VER}" + ("" if ok else "\tMISMATCH"))
    print(f"mismatches={bad}")
    sys.exit(1 if bad else 0)

if __name__ == "__main__":
    main()

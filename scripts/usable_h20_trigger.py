#!/usr/bin/env python3
"""USABLE.0.b.a: name the trigger of the amazon h20 interstitial, from recorded evidence.

Usage: usable_h20_trigger.py --check [--body FILE]
Checks (exit 0 only if all hold):
  1. The recorded engine-header probe (docs/sprint/w7/USABLE0ba-probe.tsv, row engine-default-headers)
     has http_status 202 and bytes equal to the fixture's size.
  2. The fixture body (or --body FILE) classifies as 'aws-waf-js-challenge': status 202 AND the body
     carries the AWS WAF integration marker AND a challenge.js from an awswaf.com host.
  3. Discrimination: the same body with the marker removed does NOT classify as the challenge.
--body FILE is the red-proof hook: any non-WAF body must make --check exit 1.
"""
import csv, os, re, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
FIXTURE = os.path.join(ROOT, "docs/sprint/w7/USABLE0ba-amazon-waf-202.html")
PROBE = os.path.join(ROOT, "docs/sprint/w7/USABLE0ba-probe.tsv")
MARKER = "awsWafCookieDomainList"
CHALLENGE_JS = re.compile(r'<script[^>]+src="https://[^"]*\.awswaf\.com/[^"]*challenge\.js"')

def classify(status, body):
    if status == 202 and MARKER in body and CHALLENGE_JS.search(body):
        return "aws-waf-js-challenge"
    return "other"

def main(argv):
    if "--check" not in argv:
        print(__doc__); return 2
    body_path = FIXTURE
    if "--body" in argv:
        body_path = argv[argv.index("--body") + 1]
    with open(body_path, encoding="utf-8", errors="replace") as f:
        body = f.read()
    with open(PROBE, newline="", encoding="utf-8") as f:
        rows = {r["probe"]: r for r in csv.DictReader(f, delimiter="\t")}
    probe = rows.get("engine-default-headers")
    fails = []
    if not probe or probe["http_status"] != "202":
        fails.append("probe row engine-default-headers missing or status != 202")
    elif probe["bytes"] != str(os.path.getsize(FIXTURE)):
        fails.append(f"probe bytes {probe['bytes']} != fixture size {os.path.getsize(FIXTURE)}")
    got = classify(202, body)
    if got != "aws-waf-js-challenge":
        fails.append(f"body classified as {got!r}, expected aws-waf-js-challenge")
    if classify(202, body.replace(MARKER, "x")) == "aws-waf-js-challenge":
        fails.append("discrimination failed: marker removal still classifies as challenge")
    for m in fails:
        print("FAIL:", m)
    if fails:
        return 1
    print(f"OK: engine default headers -> 202 {len(body)} B, classified aws-waf-js-challenge; "
          f"marker-stripped control is 'other'")
    return 0

if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

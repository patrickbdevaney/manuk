#!/usr/bin/env bash
# W7.R3.b gate: the fidelity harness must settle OUR page to the oracle's T+3s DOM horizon.
#   (no args)   offline reduced case: a late-fetched script's timer prepends a <div> to <body>; must be SCORED.
#   --live      the real site (network): https://www.kuechenmomente.de/ must be SCORED.
#   --mutate    with either: MANUK_FIDELITY_NO_SETTLE=1 (the fix reverted); must exit 1.
set -u
cd "$(dirname "$0")/.."
live=
for a in "$@"; do case $a in
  --live) live=1 ;;
  --mutate) export MANUK_FIDELITY_NO_SETTLE=1 ;;
esac; done
d=$(mktemp -d); srv=
trap '[ -n "$srv" ] && kill $srv 2>/dev/null; rm -rf "$d"' EXIT
if [ -n "$live" ]; then
  u=https://www.kuechenmomente.de/
else
  mkdir "$d/www"
  python3 - "$d/www" <<'P'
import sys
w = sys.argv[1]
body = "".join(f"<div><h2>Section {i}</h2><p>Text of section {i}</p><p><a href='#{i}'>link {i}</a></p></div>" for i in range(60))
# The 5.9s timer runs our load clock to its 6s horizon; late.js then arms a timer past it.
open(w + "/a.html", "w").write("<!doctype html><title>t</title><body><div>" + body + """</div><script>
setTimeout(function(){},5900);
var s=document.createElement('script');s.async=true;s.src='late.js';document.body.appendChild(s);</script></body>""")
open(w + "/late.js", "w").write("""setTimeout(function(){var d=document.createElement('div');d.id='cmpwrapper';
d.style.cssText='position:absolute;width:1px;height:1px';document.body.insertBefore(d,document.body.firstChild)},500)""")
P
  port=$(python3 -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1])')
  python3 -m http.server "$port" --bind 127.0.0.1 --directory "$d/www" >/dev/null 2>&1 & srv=$!
  for _ in $(seq 50); do curl -sf -o /dev/null "http://127.0.0.1:$port/a.html" && break; read -rt 0.1 <> <(:); done
  u=http://127.0.0.1:$port/a.html
fi
echo "$u" > "$d/urls"
log=$(timeout 300 "${MANUK_WPT:-./target/release/manuk-wpt}" fidelity --urls-file "$d/urls" --out "$d/out" 2>&1)
echo "$log" | grep -aE "UNMEASURABLE \[|sites [0-9]+ · scored" | cut -c1-160 | sort -u
echo "$log" | grep -aq "sites 1 · scored 1" && echo "GATE GREEN" && exit 0
echo "GATE RED"; exit 1

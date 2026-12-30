#!/usr/bin/env bash
# FL.H3.1 paired capture: manuk render title+height vs headless Chrome (pinned) dump-dom title, same host, same minute.
# usage: botwall.sh OUTDIR   (run from repo root)
set -u
OUT=${1:?outdir}; mkdir -p "$OUT"
PIN=${MANUK_CHROME_PIN:-145.0.7632.116}
CH=$HOME/.local/chrome-cft/$PIN/chrome-linux64/chrome
BIN=target/release/manuk
SITES=${SITES:-"h10:https://apnews.com/ h20:https://www.amazon.com/ h22:https://www.etsy.com/ h36:https://stackoverflow.com/ h43:https://www.paypal.com/signin h14:https://www.twitch.tv/"}
for s in $SITES; do
  id=${s%%:*}; url=${s#*:}
  touch .git/sprint-working 2>/dev/null
  timeout 150 $BIN render "$url" -o "$OUT/$id.png" --width 1280 --height 720 ${RENDER_FLAGS:-} > "$OUT/$id.manuk.txt" 2>"$OUT/$id.manuk.err"
  mt=$(sed -n 's/^Rendered: //p' "$OUT/$id.manuk.txt" | head -1)
  mh=$(sed -n 's/.*content height \([0-9]*\)px.*/\1/p' "$OUT/$id.manuk.txt" | head -1)
  timeout 90 $CH --headless=new --no-sandbox --disable-gpu --incognito --dump-dom "$url" > "$OUT/$id.chrome.html" 2>"$OUT/$id.chrome.err"
  ct=$(grep -o -i '<title[^>]*>[^<]*</title>' "$OUT/$id.chrome.html" | head -1 | sed -E 's/<[^>]*>//g')
  hdr=$(timeout 30 curl -sSI -A "Mozilla/5.0" "$url" | tr -d '\r' | grep -i -E '^(server|cf-mitigated|x-datadome|x-kpsdk|x-akamai|set-cookie: *_px|p3p|x-amz-cf|cf-ray):' | tr '\n' ' ')
  vend=$(grep -o -i -E 'cf-chl|challenge-platform|Just a moment|kpsdk|x-kpsdk|datadome|captcha-delivery|perimeterx|px-captcha|_abck|continue shopping|Robot or human|Verify you are human|are you a robot|Access Denied' "$OUT/$id.chrome.html" | sort | uniq -c | tr -s ' ' | tr '\n' ';')
  printf '%s\t%s\tmanuk_title=%s\tmanuk_height=%s\tchrome_title=%s\tchrome_html_bytes=%s\tchrome_markers=%s\theaders=%s\n' "$id" "$url" "$mt" "${mh:-NA}" "$ct" "$(wc -c < "$OUT/$id.chrome.html")" "${vend:-none}" "${hdr:-none}"
done

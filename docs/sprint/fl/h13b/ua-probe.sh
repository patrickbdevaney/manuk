#!/usr/bin/env bash
# Which page each User-Agent is served: the final URL of google.com/travel/ and the login bundle of
# login.live.com. Plain HTTP (no JS runs), one fresh cookie jar per request.
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
printf 'run\tvariant\ttravel_final_url\tlogin_bundle\n'
for run in 1 2 3; do
  while IFS=$'\t' read -r name ua; do
    t=$(curl -sL -c "$tmp/t.$name.$run" -b "$tmp/t.$name.$run" -A "$ua" -H 'Accept-Language: en-US,en;q=0.9' -o /dev/null -w '%{url_effective}' https://www.google.com/travel/)
    b=$(curl -sL -c "$tmp/l.$name.$run" -b "$tmp/l.$name.$run" -A "$ua" https://login.live.com/ | grep -oE 'shared/[0-9]/js/login[a-zA-Z0-9-]*_v2' | head -1)
    printf '%s\t%s\t%s\t%s\n' "$run" "$name" "${t%%\?*}" "${b##*/}"
  done < "$here/ua-variants.tsv"
done

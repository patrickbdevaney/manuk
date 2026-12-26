f=$1
base=$(grep "HS base" $f | head -1 | sed 's/HS base \([0-9a-f]*\)-.*/\1/')
# sites of the last dump, only top 12 printed by shim (>=20MB)
start=$(grep -n "^HS rss" $f | tail -1 | cut -d: -f1)
tail -n +$start $f | grep "^HS site" | while read -r _ _ live n _ rest; do
  s=""; i=0; for pc in $rest; do off=$(printf '%x' $(( 0x${pc#0x} - 0x$base ))); fn=$(addr2line -f -C -e /tmp/hs/manuk.sym 0x$off 2>/dev/null | head -1 | sed 's/<alloc::sync::Arc<manuk_css::ComputedStyle>>::make_mut/make_mut/'); s="$s <- $fn"; i=$((i+1)); [ $i -ge 5 ] && break; done
  echo "${live#live=} ${n#n=} $s"
done

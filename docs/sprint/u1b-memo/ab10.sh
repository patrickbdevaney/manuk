#!/bin/bash
# Interleaved wall A/B: memo-on vs memo-off, apnews render, 3 valid rounds. Waits for loadavg1<4 and PSI some10<5 before
# each run. A run counts only if it rendered the real AP article (apnews serves a "Just a moment" challenge page sometimes).
cd /home/patrickd/manuk/target/u1b-prof/b2
export MANUK_STATE=/tmp/u1b-state-ab VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent
OUT=ab10.tsv; echo -e "round\tarm\twall_s\tuser_s\tsys_s\tmajflt\tload1\tpsi_some10\tchrome_ver\tap_article\tvisible_words\trc" > $OUT
valid=0; attempt=0
while [ $valid -lt 10 ]; do
  attempt=$((attempt+1)); [ $attempt -gt 40 ] && { echo "gave up" >> $OUT; exit 1; }
  for arm in on off; do
    bin=/tmp/u1b-manuk-memo-$arm
    while :; do
      touch /home/patrickd/manuk/.git/sprint-working
      l=$(cut -d' ' -f1 /proc/loadavg); p=$(awk '/^some/{sub("avg10=","",$2); print $2}' /proc/pressure/memory)
      if awk "BEGIN{exit !($l<4 && $p<5)}"; then break; fi
      sleep 20
    done
    log=/tmp/u1b-ab-$arm-$attempt.log
    systemd-run --user --scope --slice=backseat.slice -p MemoryMax=8G -q -- /usr/bin/time -f "%e %U %S %F" -o /tmp/u1b-time-$arm.txt $bin render https://apnews.com/ --gui-path 0 -o /tmp/u1b-ab-$arm.png > $log 2>&1; rc=$?
    read w u s f < /tmp/u1b-time-$arm.txt
    ap=$(grep -c "Rendered: Associated Press" $log); vw=$(grep -o "visible_words=[0-9]*" $log | head -1 | cut -d= -f2)
    echo -e "$((valid+1))\t$arm\t$w\t$u\t$s\t$f\t$l\t$p\t$MANUK_CHROME_PIN\t$ap\t$vw\t$rc" >> $OUT
    if [ "$ap" = "0" ]; then echo "non-article page on $arm attempt $attempt" >> $OUT; break; fi
    if [ "$arm" = "off" ]; then valid=$((valid+1)); fi
  done
  # a round is valid only if both arms in it rendered the article; rows of a broken round stay in ab.tsv, marked by ap_article=0
  if [ $valid -lt 3 ] && grep -q "non-article" <(tail -1 $OUT); then valid=$valid; fi
done
echo done >> $OUT

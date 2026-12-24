cd /home/patrickd/manuk; D=docs/sprint/fl/a7baaaa-a
export MANUK_ALLOW_STYLO_MCP=1 A6_MODEL=openai/gpt-oss-20b A6_REASONING_EFFORT=low
A6_RETRY_400=reorder python3 -I $D/run.py $D/with > $D/with.log 2>&1
python3 -I $D/run.py $D/without > $D/without.log 2>&1
echo done > $D/done

cd /home/patrickd/manuk; D=docs/sprint/fl/a7baaaa-a3
export MANUK_ALLOW_STYLO_MCP=1 A6_MODEL=openai/gpt-oss-20b A6_REASONING_EFFORT=low
python3 -I $D/run.py $D/out2 > $D/run2.log 2>&1
echo done > $D/done2

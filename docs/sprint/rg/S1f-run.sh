#!/usr/bin/env bash
# RG.S1 closing re-measure at HEAD: priced SHARED tasks (manuk + cdp-layer), AHEAD guard (manuk), own suite (manuk). All x3.
# Resumable: real_run.py skips (arm,task,run) rows already in --out. Run from the repo root; needs MANUK_CHROME_PIN.
set -u
set -a; . <(grep -E '^REAL_JUDGE_(BASE_URL|API_KEY|MODEL)=' .env); set +a
PRICED=dashdish-11,dashdish-2,dashdish-7,fly-unified-6,gocalendar-1,opendining-10
AHEAD=gomail-8,networkin-2,networkin-3,networkin-4,opendining-2,opendining-7,opendining-8
D=docs/sprint/rg; T=$HOME/.cache/manuk-real/S1f
python3 -I bench/agent-tasks/real_run.py run --arm manuk --runs 3 --judge --jobs 3 --tasks $PRICED,$AHEAD --out $D/S1f-real-manuk.tsv --transcripts $T &
python3 -I bench/agent-tasks/real_run.py run --arm cdp-layer --runs 3 --judge --jobs 2 --tasks $PRICED --out $D/S1f-real-cdp.tsv --transcripts $T &
wait
python3 -I bench/agent-tasks/run_arm.py --arm manuk --suite own --runs 3 --out $D/S1f-own-manuk.tsv
echo S1F-DONE

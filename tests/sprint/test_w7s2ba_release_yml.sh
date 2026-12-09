#!/usr/bin/env bash
# W7.S2.b.a gate: release.yml's build job must run scripts/release-path-check.sh with --bin target/<triple>/release/manuk
# and --sbom shell/<name>-sbom.json BEFORE the artifact is staged/uploaded, and install cargo-audit.
# Red on: step removed, step moved after upload, --sbom dropped.
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
check() { python3 -I - "$1" <<'PY'
import sys,yaml
w=yaml.safe_load(open(sys.argv[1])); steps=w["jobs"]["build"]["steps"]
names=[s.get("name","") for s in steps]
idx=[i for i,s in enumerate(steps) if "release-path-check.sh" in s.get("run","")]
if not idx: sys.exit("no release-path-check step")
r=steps[idx[0]]["run"]
for need in ("--bin","target/${{ matrix.target }}/release/manuk","--sbom","shell/${{ matrix.name }}-sbom.json"):
    if need not in r: sys.exit("step lacks "+need)
up=[i for i,s in enumerate(steps) if str(s.get("uses","")).startswith("actions/upload-artifact")]
if not up or idx[0]>min(up): sys.exit("step not before upload")
st=[i for i,n in enumerate(names) if n=="stage the artifact"]
if st and idx[0]>st[0]: sys.exit("step not before staging")
tools=" ".join(str(s.get("with",{}).get("tool","")) for s in steps)
if "cargo-audit" not in tools.replace("cargo-auditable",""): sys.exit("cargo-audit not installed")
PY
}
F="$ROOT/.github/workflows/release.yml"; T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT; P=0; X=0
exp() { local n="$1" w="$2" f="$3"; check "$f" >/dev/null 2>&1; rc=$?
  if { [ $w = 0 ] && [ $rc = 0 ]; } || { [ $w = nz ] && [ $rc != 0 ]; }; then echo "  ok   $n"; P=$((P+1)); else echo "  FAIL $n"; X=$((X+1)); fi; }
exp "real release.yml" 0 "$F"
sed 's/release-path-check.sh/true-check.sh/' "$F" > "$T/a.yml"; exp "mutant: step removed" nz "$T/a.yml"
sed 's/ --sbom "shell/ "shell/' "$F" > "$T/b.yml"; exp "mutant: --sbom dropped" nz "$T/b.yml"
sed 's/,cargo-audit$//' "$F" > "$T/c.yml"; exp "mutant: cargo-audit not installed" nz "$T/c.yml"
python3 -I - "$F" "$T/d.yml" <<'PY'
import sys,re
t=open(sys.argv[1]).read()
i=t.index("      # W7.S2.b.a: gate"); j=t.index("      - name: stage the artifact")
blk=t[i:j]; t=t[:i]+t[j:]
k=t.index("      - uses: actions/upload-artifact@v4"); t=t[:k]+blk+t[k:]
open(sys.argv[2],"w").write(t)
PY
exp "mutant: step after staging/upload" nz "$T/d.yml"
echo "$P passed $X failed"; [ $X = 0 ]

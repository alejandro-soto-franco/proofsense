#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
out="${1:-$root/core-receipt}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cp -R "$root/lean/ProofsenseLean" "$work/"
cp "$root/certification/CoreFixture.lean" "$work/CoreFixture.lean"
cat > "$work/lakefile.toml" <<'EOF'
name = "proofsense-lean-core-test"
defaultTargets = ["proofsense-lean", "CoreFixture"]
[[lean_lib]]
name = "ProofsenseLean"
globs = ["ProofsenseLean.+"]
[[lean_lib]]
name = "CoreFixture"
[[lean_exe]]
name = "proofsense-lean"
root = "ProofsenseLean.Main"
supportInterpreter = true
EOF
cd "$work"
lean --version > "$out/lean-version.txt"
lake build
for n in identity usedHypothesis simpleAnd outer inner separates mixed usesAxiom usesSorry; do
    lake exe proofsense-lean --decl "CoreFixture.$n" --imports CoreFixture > "$out/$n.json"
done
python - "$out" <<'PY'
import json,sys
from pathlib import Path
p=Path(sys.argv[1])
def get(name):
    d=json.loads((p/(name+".json")).read_text())
    assert d["decl"]=="CoreFixture."+name and d["type_pp"] and d["type_english"]
    return d
for n in ("identity","usedHypothesis","simpleAnd","outer","inner","separates","mixed"):
    d=get(n);assert d["sorry_free"] and "sorryAx" not in d["axioms"]
used=get("usedHypothesis")
assert used["type_english"]=="for all P : Prop, for all h : P, h equals h"
assert get("identity")["type_english"]=="for all n : Nat, n equals n"
assert get("simpleAnd")["type_english"]=="for all P : Prop, for all Q : Prop, (if (P and Q), then P)"
outer,inner=get("outer"),get("inner")
assert outer["type_pp"] != inner["type_pp"]
assert outer["type_english"] != inner["type_english"]
assert outer["type_english"].endswith("then ((if P, then Q) and R))")
assert inner["type_english"].endswith("then (if P, then (Q and R)))")
assert "((P or Q) and R) if and only if ((P or Q) and R)" in get("mixed")["type_english"]
assert not get("separates")["axioms"]
ax=get("usesAxiom")
assert ax["sorry_free"] and "CoreFixture.unwarranted" in ax["axioms"]
bad=get("usesSorry")
assert not bad["sorry_free"] and "sorryAx" in bad["axioms"]
print("Lean core bridge: nine actual declarations, bound dependent hypothesis, custom axiom and sorryAx detected.")
PY
if lake exe proofsense-lean --decl CoreFixture.doesNotExist --imports CoreFixture > "$out/missing.log" 2>&1; then
    echo "missing declaration unexpectedly accepted"; exit 1
fi
grep 'declaration not found' "$out/missing.log"

if [[ -n "${PROOFSENSE_BIN:-}" ]]; then
    cat > "$work/source.md" <<'EOF'
1.1 Synthetic identity
For every natural number, that number equals itself.
2.1 Another synthetic section
Another fixture.
EOF
    cat > "$work/warrant.json" <<'EOF'
{"subject_imports":["CoreFixture"],"sources":[{"id":"synthetic","content_list":"source.md"}],"warrants":[{"decl":"CoreFixture.identity","source_id":"synthetic","locator":"1.1","claim":"formalises"}]}
EOF
    "$PROOFSENSE_BIN" check "$work/warrant.json" --stub --lean-dir "$work" --json-only > "$out/rust-live-report.json"
    python - "$out/rust-live-report.json" "$out/identity.json" <<'PYTEST'
import json,sys,hashlib
r=json.load(open(sys.argv[1]));info=json.load(open(sys.argv[2]));v=r["verdicts"][0]
assert r["schema"]=="proofsense.report/2"
assert r["run"]["decl_info_origin"]=="live_lean" and r["judge"]["kind"]=="stub" and r["run"]["judge_checks"]==1
assert v["relation"]=="undetermined" and v["trust_rung"]=="warrant:targeted" and "defect" not in v
assert v["decl"]==info["decl"] and v["machine_english"]==info["type_english"] and v["lean_type_pp"]==info["type_pp"]
canonical={k:info[k] for k in ("decl","type_pp","type_english","axioms","sorry_free")}
assert v["decl_info_sha256"]==hashlib.sha256(json.dumps(canonical,ensure_ascii=False,separators=(",",":")).encode()).hexdigest()
print("Rust CLI exercised real Lean-core bridge, with fixture-free provenance and diagnostic-only evidence.")
PYTEST
fi

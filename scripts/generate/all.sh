#!/usr/bin/env bash
# The repo's generation umbrella (PLAYBOOK §4).
#
#   scripts/generate/all.sh          regenerate every generated file
#   scripts/generate/all.sh --check  write nothing; fail if any is stale
#
# emits: [spec/isa/DEFS.bend, spec/isa/DEFS_PROOF.bend, crates/recant-sim/src/presets_asap7.rs, crates/recant-sim/src/presets_tgate.rs, crates/recant-baseline/firmware/link.x, crates/recant-syntax/src/grammar.rs, spec/lang/DIAGNOSTICS.md, spec/lang/laws.json, spec/engine/MODEL.md, spec/engine/APPS.md, spec/engine/BATTERY.md, crates/recant-energy/model/bank_eta.tsv, crates/recant-energy/params/stage2_10mhz.params, crates/recant-energy/params/stage2_1mhz.params, crates/recant-energy/params/stage2_10mhz_ss125.params, crates/recant-energy/params/stage2_10mhz_ff_m40.params, crates/recant-layout/rules/asap7_r.rules, energy.lock, certs.lock, crates/recant-lift-kernels/ir32/kernels.ll, crates/recant-lift-kernels/ir32/suite.ll, crates/recant-lift-kernels/ir32/gaps.ll, crates/recant-lift-kernels/ir32/outputs.ll, crates/recant-lift/tests/data/clang_c99/kernels_rv32im.ll, crates/recant-lift/tests/data/clang_c99/refused_rv32im.ll, crates/recant-lift/tests/data/clang_c99/refused_rv32imf.ll, crates/recant-lift/tests/data/clang_c99/refused_dbg.ll, crates/recant-lift/tests/data/clang_c99/refused_x86_64.ll, crates/recant-lift/tests/data/clang_c99/arrays_rv32im.ll, crates/recant-lift/tests/data/clang_c99/arrays_refused_rv32im.ll, crates/recant-lift/tests/data/clang_c99/structs_rv32im.ll, crates/recant-lift/tests/data/clang_c99/structs_refused_rv32im.ll, crates/recant-lift/tests/data/clang_c99/tables_rv32im.ll, crates/recant-lift/tests/data/clang_c99/tables_refused_rv32im.ll, crates/recant-lift/tests/data/clang_c99/loops_rv32im.ll, crates/recant-lift/tests/data/clang_c99/loops_refused_rv32im.ll, crates/recant-lift/tests/data/clang_c99/scalars_rv32im.ll, crates/recant-lift/tests/data/clang_c99/scalars_refused_rv32im.ll, crates/recant-lift/tests/data/clang_c99/arrays_golden.tsv, crates/recant-lift/tests/data/clang_c99/structs_golden.tsv, crates/recant-lift/tests/data/clang_c99/tables_golden.tsv, crates/recant-lift/tests/data/clang_c99/loops_golden.tsv, crates/recant-lift/tests/data/clang_c99/scalars_golden.tsv, SKILL.md, llms.txt]
set -euo pipefail
cd "$(dirname "$0")/../.."

# Run every generator so --check reports every stale file.
# In --check mode nothing is written, so one `cargo build` compiles all 14
# generator binaries (with `recant-spice` already at opt-level=2 in dev, so
# `recant-bank` finishes in ~7 s without building a separate release tree) and
# every binary runs directly in parallel with zero Cargo lock contention.
# In write mode, run in dependency order so rewritten Rust sources
# (presets_asap7.rs, presets_tgate.rs, grammar.rs) and upstream artifacts
# (bank_eta.tsv, stage2_*.params) finish before downstream crates build.
status=0
if [ "${1:-}" = "--check" ]; then
  t_start=$(date +%s%3N)
  bin_dir=$(
    cargo build --quiet --locked --message-format=json \
      --bin recant-lawgen \
      --bin recant-presets \
      --bin recant-tau \
      --bin recant-link-script \
      --bin recant-grammar \
      --bin recant-codes \
      --bin recant-engine-report \
      --bin recant-battery-report \
      --bin recant-bank \
      --bin recant-calibrate \
      --bin recant-pex-r \
      --bin recant-energy-lock \
      --bin recant-certs-lock \
      --bin recant-ir32 \
      --bin recant-clang-ir \
      --bin recant-agent-docs | python3 -c '
import json, pathlib, sys
dirs = set()
for line in sys.stdin:
    if not line.startswith("{"):
        continue
    msg = json.loads(line)
    if msg.get("reason") == "compiler-message":
        rendered = (msg.get("message") or {}).get("rendered")
        if rendered:
            sys.stderr.write(rendered)
    elif msg.get("reason") == "compiler-artifact" and msg.get("executable"):
        dirs.add(str(pathlib.Path(msg["executable"]).parent))
if len(dirs) != 1:
    sys.stderr.write(f"all.sh: expected 1 generator bin dir, got {sorted(dirs)}\n")
    sys.exit(1)
print(next(iter(dirs)))
'
  )
  t_run0=$(date +%s%3N)
  timing_dir=$(mktemp -d)
  trap 'rm -rf "$timing_dir"' EXIT
  pids=()
  run_bg() {
    local name slot="${#pids[@]}"
    name=$(basename "$1")
    case "${2:-}" in --*) name="$name $2" ;; esac
    (
      local t0 t1 rc=0
      t0=$(date +%s%3N)
      "$@" || rc=$?
      t1=$(date +%s%3N)
      printf '%d %s\n' "$((t1 - t0))" "$name" >"$timing_dir/$slot.ms"
      exit "$rc"
    ) &
    pids+=("$!")
  }
  run_bg "$bin_dir/recant-lawgen" spec/isa/isa.bend spec/isa/DEFS.bend spec/isa/DEFS_PROOF.bend "$@"
  run_bg "$bin_dir/recant-presets" crates/recant-spice/tests/data/invx1_lvt_tt.lib crates/recant-sim/src/presets_asap7.rs "$@"
  run_bg "$bin_dir/recant-tau" crates/recant-spice/tests/data/tgate_tau.tsv crates/recant-spice/tests/data/wire_nets.tsv crates/recant-spice/tests/data/cmos_caps.tsv crates/recant-sim/src/presets_tgate.rs "$@"
  run_bg "$bin_dir/recant-link-script" crates/recant-baseline/firmware/link.x "$@"
  run_bg "$bin_dir/recant-grammar" spec/lang/grammar.ebnf crates/recant-syntax/src/grammar.rs "$@"
  run_bg "$bin_dir/recant-codes" spec/lang/DIAGNOSTICS.md "$@"
  run_bg "$bin_dir/recant-codes" --laws spec/lang/laws.json "$@"
  run_bg "$bin_dir/recant-engine-report" spec/engine/MODEL.md "$@"
  run_bg "$bin_dir/recant-engine-report" --apps spec/engine/APPS.md "$@"
  run_bg "$bin_dir/recant-battery-report" spec/engine/BATTERY.md "$@"
  # recant-bank: the frozen traces of bank_traces.tsv (#798), not the suite.
  run_bg "$bin_dir/recant-bank" --tsv crates/recant-energy/model/bank_eta.tsv "$@"
  run_bg "$bin_dir/recant-calibrate" crates/recant-energy "$@"
  run_bg "$bin_dir/recant-pex-r" crates/recant-layout/tests/data/pex_r_sram.tsv crates/recant-layout/rules/asap7_r.rules "$@"
  run_bg "$bin_dir/recant-energy-lock" energy.lock "$@"
  run_bg "$bin_dir/recant-certs-lock" certs.lock "$@"
  run_bg "$bin_dir/recant-ir32" crates/recant-lift-kernels/ir32 "$@"
  run_bg "$bin_dir/recant-clang-ir" crates/recant-lift/tests/data/clang_c99 "$@"
  run_bg "$bin_dir/recant-agent-docs" SKILL.md llms.txt "$@"
  for pid in "${pids[@]}"; do
    wait "$pid" || status=1
  done
  t_run1=$(date +%s%3N)
  python3 -c '
import glob, pathlib, sys
items = []
for p in glob.glob(sys.argv[1] + "/*.ms"):
    parts = pathlib.Path(p).read_text(encoding="utf-8").strip().split(None, 1)
    if len(parts) == 2:
        items.append((int(parts[0]), parts[1]))
items.sort(reverse=True)
top = " ".join(f"{name}={ms / 1000:.1f}s" for ms, name in items[:5])
build_s = int(sys.argv[2]) / 1000
run_s = int(sys.argv[3]) / 1000
print(f"all.sh: slowest generators: {top} (build={build_s:.1f}s, run={run_s:.1f}s)")
' "$timing_dir" "$((t_run0 - t_start))" "$((t_run1 - t_run0))" >&2
else
  cargo run --quiet --locked -p recant-lawgen -- spec/isa/isa.bend spec/isa/DEFS.bend spec/isa/DEFS_PROOF.bend "$@" || status=1
  cargo run --quiet --locked -p recant-spice --bin recant-presets -- crates/recant-spice/tests/data/invx1_lvt_tt.lib crates/recant-sim/src/presets_asap7.rs "$@" || status=1
  cargo run --quiet --locked -p recant-spice --bin recant-tau -- crates/recant-spice/tests/data/tgate_tau.tsv crates/recant-spice/tests/data/wire_nets.tsv crates/recant-spice/tests/data/cmos_caps.tsv crates/recant-sim/src/presets_tgate.rs "$@" || status=1
  cargo run --quiet --locked -p recant-baseline --bin recant-link-script -- crates/recant-baseline/firmware/link.x "$@" || status=1
  cargo run --quiet --locked -p recant-syntax --bin recant-grammar -- spec/lang/grammar.ebnf crates/recant-syntax/src/grammar.rs "$@" || status=1
  cargo run --quiet --locked -p recant-syntax --bin recant-codes -- spec/lang/DIAGNOSTICS.md "$@" || status=1
  cargo run --quiet --locked -p recant-syntax --bin recant-codes -- --laws spec/lang/laws.json "$@" || status=1
  # recant-spice is compiled at opt-level=2 in [profile.dev.package.recant-spice],
  # so dev recant-bank finishes in ~7 s without building a separate release tree.
  # recant-bank reads the frozen traces of
  # crates/recant-spice/tests/data/bank_traces.tsv (#798), not the live suite.
  cargo run --quiet --locked -p recant-cli --bin recant-bank -- --tsv crates/recant-energy/model/bank_eta.tsv "$@" || status=1
  cargo run --quiet --locked -p recant-energy --bin recant-calibrate -- crates/recant-energy "$@" || status=1
  # recant-engine-report and recant-battery-report price with bank_eta.tsv and the
  # stage-2 composition: after both.
  cargo run --quiet --locked -p recant-engine --bin recant-engine-report -- spec/engine/MODEL.md "$@" || status=1
  cargo run --quiet --locked -p recant-engine --bin recant-engine-report -- --apps spec/engine/APPS.md "$@" || status=1
  cargo run --quiet --locked -p recant-cli --bin recant-battery-report -- spec/engine/BATTERY.md "$@" || status=1
  cargo run --quiet --locked -p recant-layout --bin recant-pex-r -- crates/recant-layout/tests/data/pex_r_sram.tsv crates/recant-layout/rules/asap7_r.rules "$@" || status=1
  cargo run --quiet --locked -p recant-cli --bin recant-energy-lock -- energy.lock "$@" || status=1
  cargo run --quiet --locked -p recant-smt --bin recant-certs-lock -- certs.lock "$@" || status=1
  cargo run --quiet --locked -p recant-lift --bin recant-ir32 -- crates/recant-lift-kernels/ir32 "$@" || status=1
  cargo run --quiet --locked -p recant-lift --bin recant-clang-ir -- crates/recant-lift/tests/data/clang_c99 "$@" || status=1
  cargo run --quiet --locked -p recant-cli --bin recant-agent-docs -- SKILL.md llms.txt "$@" || status=1
fi

exit "$status"

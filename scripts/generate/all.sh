#!/usr/bin/env bash
# The repo's generation umbrella (PLAYBOOK §4).
#
#   scripts/generate/all.sh          regenerate every generated file
#   scripts/generate/all.sh --check  write nothing; fail if any is stale
#
# emits: [spec/isa/DEFS.bend, spec/isa/DEFS_PROOF.bend, crates/recant-sim/src/presets_asap7.rs, crates/recant-sim/src/presets_tgate.rs, crates/recant-baseline/firmware/link.x, crates/recant-syntax/src/grammar.rs, spec/lang/DIAGNOSTICS.md, spec/engine/MODEL.md, crates/recant-energy/model/bank_eta.tsv, crates/recant-energy/params/stage2_10mhz.params, crates/recant-energy/params/stage2_1mhz.params, crates/recant-layout/rules/asap7_r.rules, energy.lock, certs.lock, crates/recant-lift-kernels/ir32/kernels.ll, crates/recant-lift-kernels/ir32/suite.ll, crates/recant-lift-kernels/ir32/gaps.ll, crates/recant-lift-kernels/ir32/outputs.ll]
set -euo pipefail
cd "$(dirname "$0")/../.."

# Run every generator so --check reports every stale file.
# In --check mode nothing is written, so all 13 generators overlap safely.
# In write mode, run in dependency order so rewritten Rust sources
# (presets_asap7.rs, presets_tgate.rs, grammar.rs) and upstream artifacts
# (bank_eta.tsv, stage2_*.params) finish before downstream crates build.
status=0
if [ "${1:-}" = "--check" ]; then
  pids=()
  run_bg() {
    "$@" &
    pids+=("$!")
  }
  run_bg cargo run --quiet --locked -p recant-lawgen -- spec/isa/isa.bend spec/isa/DEFS.bend spec/isa/DEFS_PROOF.bend "$@"
  run_bg cargo run --quiet --locked -p recant-spice --bin recant-presets -- crates/recant-spice/tests/data/invx1_lvt_tt.lib crates/recant-sim/src/presets_asap7.rs "$@"
  run_bg cargo run --quiet --locked -p recant-spice --bin recant-tau -- crates/recant-spice/tests/data/tgate_tau.tsv crates/recant-spice/tests/data/wire_nets.tsv crates/recant-spice/tests/data/cmos_caps.tsv crates/recant-sim/src/presets_tgate.rs "$@"
  run_bg cargo run --quiet --locked -p recant-baseline --bin recant-link-script -- crates/recant-baseline/firmware/link.x "$@"
  run_bg cargo run --quiet --locked -p recant-syntax --bin recant-grammar -- spec/lang/grammar.ebnf crates/recant-syntax/src/grammar.rs "$@"
  run_bg cargo run --quiet --locked -p recant-syntax --bin recant-codes -- spec/lang/DIAGNOSTICS.md "$@"
  run_bg cargo run --quiet --locked -p recant-engine --bin recant-engine-report -- spec/engine/MODEL.md "$@"
  run_bg cargo run --quiet --release --locked -p recant-cli --bin recant-bank -- --tsv crates/recant-energy/model/bank_eta.tsv "$@"
  run_bg cargo run --quiet --locked -p recant-energy --bin recant-calibrate -- crates/recant-energy "$@"
  run_bg cargo run --quiet --locked -p recant-layout --bin recant-pex-r -- crates/recant-layout/tests/data/pex_r_sram.tsv crates/recant-layout/rules/asap7_r.rules "$@"
  run_bg cargo run --quiet --locked -p recant-cli --bin recant-energy-lock -- energy.lock "$@"
  run_bg cargo run --quiet --locked -p recant-smt --bin recant-certs-lock -- certs.lock "$@"
  run_bg cargo run --quiet --locked -p recant-lift --bin recant-ir32 -- crates/recant-lift-kernels/ir32 "$@"
  for pid in "${pids[@]}"; do
    wait "$pid" || status=1
  done
else
  cargo run --quiet --locked -p recant-lawgen -- spec/isa/isa.bend spec/isa/DEFS.bend spec/isa/DEFS_PROOF.bend "$@" || status=1
  cargo run --quiet --locked -p recant-spice --bin recant-presets -- crates/recant-spice/tests/data/invx1_lvt_tt.lib crates/recant-sim/src/presets_asap7.rs "$@" || status=1
  cargo run --quiet --locked -p recant-spice --bin recant-tau -- crates/recant-spice/tests/data/tgate_tau.tsv crates/recant-spice/tests/data/wire_nets.tsv crates/recant-spice/tests/data/cmos_caps.tsv crates/recant-sim/src/presets_tgate.rs "$@" || status=1
  cargo run --quiet --locked -p recant-baseline --bin recant-link-script -- crates/recant-baseline/firmware/link.x "$@" || status=1
  cargo run --quiet --locked -p recant-syntax --bin recant-grammar -- spec/lang/grammar.ebnf crates/recant-syntax/src/grammar.rs "$@" || status=1
  cargo run --quiet --locked -p recant-syntax --bin recant-codes -- spec/lang/DIAGNOSTICS.md "$@" || status=1
  cargo run --quiet --locked -p recant-engine --bin recant-engine-report -- spec/engine/MODEL.md "$@" || status=1
  # the bank's circuit model takes 5 min 41 s in a debug build and ~7 s in release (#438), so release
  cargo run --quiet --release --locked -p recant-cli --bin recant-bank -- --tsv crates/recant-energy/model/bank_eta.tsv "$@" || status=1
  cargo run --quiet --locked -p recant-energy --bin recant-calibrate -- crates/recant-energy "$@" || status=1
  cargo run --quiet --locked -p recant-layout --bin recant-pex-r -- crates/recant-layout/tests/data/pex_r_sram.tsv crates/recant-layout/rules/asap7_r.rules "$@" || status=1
  cargo run --quiet --locked -p recant-cli --bin recant-energy-lock -- energy.lock "$@" || status=1
  cargo run --quiet --locked -p recant-smt --bin recant-certs-lock -- certs.lock "$@" || status=1
  cargo run --quiet --locked -p recant-lift --bin recant-ir32 -- crates/recant-lift-kernels/ir32 "$@" || status=1
fi

exit "$status"

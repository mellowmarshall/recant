#!/usr/bin/env bash
# Tier 3: the workspace's Z3 solver certificate suite (#557).
#
# Runs every `#[ignore = "needs Z3..."]` test across the workspace against the
# pinned x86_64 Z3 binary under RECANT_TOOLS (`scripts/smt/setup.sh`). Bounded
# by Z3's deterministic rlimit; live Z3 child processes are capped host-wide
# by `recant_smt::solver::SolverGate` (<= 6 concurrent Z3 processes across all
# binaries and `recant` subprocesses via `flock` slots under RECANT_TOOLS, so
# worst-case 6 x 1024 MB stays well inside WSL's 12 GB CI worker limit) while
# Rust test threads saturate every host core on warm cache hits and query
# building.
#
# Pass `--manifest FILE` (written by `par-test.py --write-manifest`) to invoke
# the pre-built test binaries directly with zero Cargo lock contention; without
# `--manifest`, falls back to `cargo test --locked`.
#
# crates/recant-cli/tests/cli/tiers.rs parses this file and verifies bijection
# with every `#[ignore = "needs Z3..."]` test in crates/.
set -euo pipefail

manifest=""
if [ "${1:-}" = "--manifest" ]; then
  manifest="${2:?usage: tier3-solver.sh [--manifest FILE]}"
  shift 2
fi

out=$(mktemp -d)
flushed=0
pids=()

flush_logs() {
  if [ "$flushed" -eq 0 ]; then
    flushed=1
    local f
    for f in "$out"/01-certs.log "$out"/02-cli.log "$out"/03-model.log; do
      [ -s "$f" ] && cat "$f"
    done
  fi
}

# shellcheck disable=SC2329
cleanup() {
  local pid
  for pid in "${pids[@]}"; do
    kill "$pid" 2>/dev/null || true
  done
  flush_logs
  rm -rf "$out"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

run_tier3() {
  if [ -n "$manifest" ]; then
    python3 scripts/ship/par-test.py --run-one --manifest "$manifest" "$@"
  else
    python3 scripts/ship/par-test.py --run-one "$@"
  fi
}

run_tier3 -p recant-smt --test certs -- --ignored \
  --skip ::tier2_ \
  --skip ::audit_ \
  --skip ::opt_in_ \
  --skip lower::a_call_given_the_wrong_words_is_refuted \
  --skip lower::shifts_of_32_and_more_agree_with_bend_and_are_certified >"$out/01-certs.log" 2>&1 &
pids+=("$!")

run_tier3 -p recant-cli --test cli -- --ignored --exact \
  opt::with_the_solver_every_kept_rewrite_is_proved \
  opt::with_the_solver_a_rewrite_that_does_not_prove_is_refused \
  lifted_opt::lifted_tier_runs_under_the_contract \
  lifted_opt::with_the_solver_a_wrong_candidate_is_refused \
  lifted_opt_mem::with_the_solver_memory_wrappers_are_proved_and_near_misses_refused \
  scorecard::with_the_solver_scorecard_opt_shows_only_proved_figures >"$out/02-cli.log" 2>&1 &
pids+=("$!")

run_tier3 -p recant-core-model --test model -- --ignored --exact \
  lifted::the_optimized_crc32_step_is_proved_by_its_lift_certificate \
  table_crc::the_table_crc32_certificates_prove >"$out/03-model.log" 2>&1 &
pids+=("$!")

status=0
for pid in "${pids[@]}"; do
  wait "$pid" || status=1
done
pids=()

flush_logs
exit "$status"

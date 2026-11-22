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
# crates/recant-cli/tests/cli/tiers.rs parses this file and verifies bijection
# with every `#[ignore = "needs Z3..."]` test in crates/.
set -euo pipefail

pids=()

cargo test --locked -p recant-smt --test certs -- --ignored \
  --skip ::tier2_ \
  --skip ::audit_ \
  --skip ::opt_in_ \
  --skip lower::a_call_given_the_wrong_words_is_refuted \
  --skip lower::shifts_of_32_and_more_agree_with_bend_and_are_certified &
pids+=("$!")

cargo test --locked -p recant-cli --test cli -- --ignored --exact \
  opt::with_the_solver_every_kept_rewrite_is_proved \
  opt::with_the_solver_a_rewrite_that_does_not_prove_is_refused \
  lifted_opt::lifted_tier_runs_under_the_contract \
  lifted_opt::with_the_solver_a_wrong_candidate_is_refused &
pids+=("$!")

cargo test --locked -p recant-core-model --test model -- --ignored --exact \
  lifted::the_optimized_crc32_step_is_proved_by_its_lift_certificate \
  table_crc::the_table_crc32_certificates_prove &
pids+=("$!")

status=0
for pid in "${pids[@]}"; do
  wait "$pid" || status=1
done
exit "$status"

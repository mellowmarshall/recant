#!/usr/bin/env bash
# Tier 3: the workspace's Z3 solver certificate suite (#557).
#
# Runs every `#[ignore = "needs Z3..."]` test across the workspace against the
# pinned x86_64 Z3 binary under RECANT_TOOLS (`scripts/smt/setup.sh`). Bounded
# by Z3's deterministic rlimit and capped at 2 test threads x 3 helper threads
# (~2.2–2.75 GB peak RSS, fitting comfortably inside WSL's 12 GB CI worker limit).
#
# crates/recant-cli/tests/cli/tiers.rs parses this file and verifies bijection
# with every `#[ignore = "needs Z3..."]` test in crates/.
set -euo pipefail

export RECANT_CERT_HELPERS="${RECANT_CERT_HELPERS:-3}"

cargo test --locked -p recant-smt --test certs -- --ignored --test-threads=2 \
  --skip ::tier2_ \
  --skip ::audit_ \
  --skip opt_in_suite_undecided_claims_stay_undecided \
  --skip opt_in_gaps_undecided_claims_stay_undecided \
  --skip lower::a_call_given_the_wrong_words_is_refuted \
  --skip lower::shifts_of_32_and_more_agree_with_bend_and_are_certified

cargo test --locked -p recant-cli --test cli -- --ignored --exact --test-threads=2 \
  opt::with_the_solver_every_kept_rewrite_is_proved \
  opt::with_the_solver_a_rewrite_that_does_not_prove_is_refused \
  lifted_opt::lifted_tier_runs_under_the_contract \
  lifted_opt::with_the_solver_a_wrong_candidate_is_refused

cargo test --locked -p recant-core-model --test lifted -- --ignored --exact \
  the_optimized_crc32_step_is_proved_by_its_lift_certificate

cargo test --locked -p recant-core-model --test table_crc -- --ignored --exact \
  the_table_crc32_certificates_prove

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
packages=""
test_threads=""
shard=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --manifest)
      manifest="${2:?usage: tier3-solver.sh [--manifest FILE] [--packages P1,P2] [--test-threads N]}"
      shift 2
      ;;
    --packages)
      packages="${2:-}"
      shift 2
      ;;
    --shard)
      shard="${2:?usage: tier3-solver.sh --shard K/N}"
      shift 2
      ;;
    --test-threads)
      test_threads="${2:?usage: tier3-solver.sh --test-threads N}"
      shift 2
      ;;
    *)
      echo "tier3-solver.sh: unknown argument: $1" >&2
      exit 2
      ;;
  esac
done

export RECANT_CERT_HELPERS="${RECANT_CERT_HELPERS:-2}"

out=$(mktemp -d)
flushed=0
pids=()
status=0

flush_logs() {
  if [ "$flushed" -eq 0 ]; then
    flushed=1
    local f
    for f in "$out"/01-certs.log "$out"/02-cli.log "$out"/03-model.log; do
      if [ -s "$f" ]; then
        cat "$f"
      fi
    done
  fi
}

# shellcheck disable=SC2329
reap() {
  local pid
  for pid in "$@"; do
    while kill -0 "$pid" 2>/dev/null; do
      wait "$pid" 2>/dev/null || true
    done
  done
}

# shellcheck disable=SC2329
stop_tracks() {
  local pid
  for pid in "${pids[@]}"; do
    kill -TERM "$pid" 2>/dev/null || true
  done
  if [ "${#pids[@]}" -gt 0 ]; then
    reap "${pids[@]}"
  fi
  pids=()
}

# shellcheck disable=SC2329
cleanup() {
  trap '' INT TERM
  stop_tracks
  flush_logs
  rm -rf "$out"
}
trap cleanup EXIT
trap 'trap "" INT TERM; exit 130' INT
trap 'trap "" INT TERM; exit 143' TERM

pkg_selected() {
  local want="$1"
  [ -z "$packages" ] && return 0
  case ",$packages," in
    *",$want,"*) return 0 ;;
    *) return 1 ;;
  esac
}

sel_certs=0
sel_cli=0
sel_model=0
pkg_selected recant-smt && sel_certs=1
pkg_selected recant-cli && sel_cli=1
pkg_selected recant-core-model && sel_model=1
active_tracks=$((sel_certs + sel_cli + sel_model))
sequential_tracks=0
certs_threads="$test_threads"
cli_threads="$test_threads"
model_threads="$test_threads"
if [ -n "$test_threads" ] && [ "$active_tracks" -gt 1 ]; then
  if [ "$test_threads" -lt "$active_tracks" ]; then
    sequential_tracks=1
  else
    remaining="$test_threads"
    if [ "$sel_model" -eq 1 ]; then
      model_threads=1
      remaining=$((remaining - 1))
    fi
    if [ "$sel_cli" -eq 1 ] && [ "$sel_certs" -eq 1 ]; then
      cli_threads=$((remaining / 4))
      [ "$cli_threads" -lt 1 ] && cli_threads=1
      certs_threads=$((remaining - cli_threads))
    elif [ "$sel_cli" -eq 1 ]; then
      cli_threads="$remaining"
    elif [ "$sel_certs" -eq 1 ]; then
      certs_threads="$remaining"
    fi
  fi
fi

run_tier3() {
  [ "$status" -ne 0 ] && return 0
  local pkg="" track="" track_threads="" args=() prev="" a t0 t1 rc=0 cpid=""
  for a in "$@"; do
    if [ "$prev" = "-p" ]; then
      pkg="$a"
      break
    fi
    prev="$a"
  done
  if [ -n "$pkg" ] && ! pkg_selected "$pkg"; then
    return 0
  fi
  case "$pkg" in
    recant-smt)
      track="certs"
      track_threads="$certs_threads"
      ;;
    recant-cli)
      track="cli"
      track_threads="$cli_threads"
      ;;
    recant-core-model)
      track="core-model"
      track_threads="$model_threads"
      ;;
    *)
      track="${pkg:-track}"
      track_threads="$test_threads"
      ;;
  esac
  args=(python3 scripts/ship/par-test.py --run-one)
  [ -n "$manifest" ] && args+=(--manifest "$manifest")
  [ -n "$track_threads" ] && args+=(--test-threads "$track_threads")
  [ -n "$shard" ] && args+=(--shard "$shard")
  # shellcheck disable=SC2329
  on_track_signal() {
    trap '' INT TERM
    if [ -n "$cpid" ]; then
      kill -TERM "$cpid" 2>/dev/null || true
      reap "$cpid"
    fi
    exit 143
  }
  trap on_track_signal TERM INT
  t0=$(date +%s%3N)
  "${args[@]}" "$@" &
  cpid=$!
  wait "$cpid" || rc=$?
  cpid=""
  trap - TERM INT
  t1=$(date +%s%3N)
  printf '%d\n' "$((t1 - t0))" >"$out/time-$track.ms"
  return "$rc"
}

wait_tracks() {
  while [ "${#pids[@]}" -gt 0 ]; do
    local done_pid="" done_rc=0 next_pids=() pid
    wait -n -p done_pid "${pids[@]}" || done_rc=$?
    for pid in "${pids[@]}"; do
      if [ "$pid" != "$done_pid" ]; then
        next_pids+=("$pid")
      fi
    done
    pids=("${next_pids[@]}")
    if [ "$done_rc" -ne 0 ]; then
      status="$done_rc"
      stop_tracks
      break
    fi
  done
}

t_wall0=$(date +%s%3N)

run_tier3 -p recant-smt --test certs -- --ignored \
  --skip ::tier2_ \
  --skip ::audit_ \
  --skip ::opt_in_ \
  --skip lower::a_call_given_the_wrong_words_is_refuted \
  --skip lower::shifts_of_32_and_more_agree_with_bend_and_are_certified >"$out/01-certs.log" 2>&1 &
pids+=("$!")
[ "$sequential_tracks" -eq 1 ] && wait_tracks

run_tier3 -p recant-cli --test cli -- --ignored --exact \
  check_explain::feistel_counterexample_replays_on_the_cli \
  check_explain::loop_free_counterexample_replays_on_the_cli \
  check_explain::assertion_counterexample_replays_on_the_cli \
  check_explain::induction_names_failed_obligations_and_reports_model_states \
  check_gate::with_the_solver_check_prove_proves_the_stdlib_and_refutes_a_broken_contract \
  check_prove_loops::annotated_loops_are_proved_with_no_fuel_and_no_run_line \
  derived_ops::with_the_solver_check_prove_proves_the_frame_codec_and_refutes_a_broken_one \
  diff::diff_live_z3_proved_refuted_unknown_and_no_contracts \
  analyze_diff_parity::diff_set_with_live_prove_keeps_verdicts \
  harness::with_the_solver_harness_proves_and_refuses_on_a_fresh_cache \
  opt::with_the_solver_every_kept_rewrite_is_proved \
  opt::with_the_solver_a_rewrite_that_does_not_prove_is_refused \
  lifted_opt::lifted_tier_runs_under_the_contract \
  lifted_opt::with_the_solver_a_wrong_candidate_is_refused \
  lifted_opt_mem::with_the_solver_memory_wrappers_are_proved_and_near_misses_refused \
  narrow_contracts::narrow_contract_terms_prove_what_the_body_runs \
  opt_certs_z3::every_opt_rewrite_and_its_program_prove_cold_in_z3_and_wrong_ones_are_refuted \
  opt_park_z3::with_the_solver_parked_programs_prove_cold_both_ways_and_mutants_are_refuted \
  opt_pebble::with_the_solver_a_burn_is_kept_only_when_its_certificate_proves \
  opt_pebble::with_the_solver_a_burned_program_runs_on_every_engine_from_starts_that_meet_the_contract \
  opt_pebble::with_the_solver_the_fixture_burns_x6_in_place_of_its_uncall \
  scorecard::with_the_solver_scorecard_opt_shows_only_proved_figures \
  secret::with_the_solver_check_prove_proves_the_secret_tag_and_refutes_a_broken_round \
  test_runner::prove_checks_contracts_and_loop_invariants \
  with_uncompute::with_the_solver_check_prove_proves_the_feistel_cipher_and_refutes_a_broken_round >"$out/02-cli.log" 2>&1 &
pids+=("$!")
[ "$sequential_tracks" -eq 1 ] && wait_tracks

run_tier3 -p recant-core-model --test model -- --ignored --exact \
  lifted::the_optimized_crc32_step_is_proved_by_its_lift_certificate \
  table_crc::the_table_crc32_certificates_prove >"$out/03-model.log" 2>&1 &
pids+=("$!")
wait_tracks

flush_logs
t_wall1=$(date +%s%3N)
summary=""
for track in certs cli core-model; do
  if [ -f "$out/time-$track.ms" ]; then
    ms=$(cat "$out/time-$track.ms")
    secs=$(awk -v m="$ms" 'BEGIN { printf "%.1f", m / 1000.0 }')
    summary="${summary:+$summary }${track}=${secs}s"
  fi
done
wall_secs=$(awk -v m="$((t_wall1 - t_wall0))" 'BEGIN { printf "%.1f", m / 1000.0 }')
echo "tier3-solver: tracks: ${summary:-none} (wall=${wall_secs}s)"
exit "$status"

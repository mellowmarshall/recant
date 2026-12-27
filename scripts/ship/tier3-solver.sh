#!/usr/bin/env bash
# Tier 3: the workspace's Z3 solver certificate suite (#557, #2632).
#
# Runs every `#[ignore = "needs Z3..."]` test across the workspace against the
# pinned x86_64 Z3 binary under RECANT_TOOLS (`scripts/smt/setup.sh`). Bounded
# by Z3's deterministic rlimit; live Z3 child processes are capped host-wide
# by `recant_smt::solver::SolverGate` (<= 6 concurrent Z3 processes across all
# binaries and `recant` subprocesses via `flock` slots under RECANT_TOOLS, so
# worst-case 6 x 1024 MB stays well inside CI worker RAM limits) while Rust
# test threads saturate available cores on warm cache hits and query building.
#
# Uses 2-slot weighted LPT concurrency per shard:
#   - Slot 1 runs the heavy `recant-smt::certs` binary alone with the bulk of
#     the thread budget (sharing one `Once` LLVM-IR cache in a single process).
#   - Slot 2 chains the 5 lighter tracks (`cli_prove`, `certs_backend`,
#     `certs_opt`, `certs_cgen_netlist`, `model`) in heaviest-first LPT order
#     so peak process RSS stays bounded while `certs` never starves at 1 thread.
#
# Pass `--manifest FILE` (written by `par-test.py --write-manifest`) to invoke
# the pre-built test binaries directly with zero Cargo lock contention; without
# `--manifest`, falls back to `cargo test --locked`.
#
# crates/recant-meter-budgets/tests/invariants/tiers.rs parses this file and
# verifies exact bijection with every `#[ignore = "needs Z3..."]` test in crates/.
set -euo pipefail

manifest=""
packages=""
targets_json=""
test_threads=""
shard=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --manifest)
      manifest="${2:?usage: tier3-solver.sh [--manifest FILE] [--packages P1,P2] [--targets JSON] [--test-threads N] [--shard K/N]}"
      shift 2
      ;;
    --packages)
      packages="${2:-}"
      shift 2
      ;;
    --targets)
      targets_json="${2:-}"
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
    for f in "$out"/01-certs.log "$out"/02-certs-backend.log "$out"/03-certs-opt.log "$out"/04-certs-cgen-netlist.log "$out"/05-cli.log "$out"/06-model.log; do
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

target_selected() {
  local pkg="$1" tgt="$2"
  pkg_selected "$pkg" || return 1
  [ -z "$targets_json" ] && return 0
  python3 -c 'import json, sys
data = json.loads(sys.argv[1]) if sys.argv[1] else {}
allowed = data.get(sys.argv[2])
sys.exit(0 if allowed is None or sys.argv[3] in allowed else 1)' "$targets_json" "$pkg" "$tgt"
}

sel_certs=0
sel_backend=0
sel_opt=0
sel_cgen=0
sel_cli=0
sel_model=0
target_selected recant-smt certs && sel_certs=1
target_selected recant-smt certs_backend && sel_backend=1
target_selected recant-smt certs_opt && sel_opt=1
target_selected recant-smt certs_cgen_netlist && sel_cgen=1
target_selected recant-cli cli_prove && sel_cli=1
target_selected recant-core-model model && sel_model=1

aux_tracks=$((sel_backend + sel_opt + sel_cgen + sel_cli + sel_model))
sequential_slots=0
certs_threads="$test_threads"
aux_threads="$test_threads"

# 2-slot LPT thread split: Slot 1 (`certs`) gets the bulk of the budget while
# Slot 2 runs the 5 lighter tracks sequentially with `aux_threads`, so peak
# concurrent threads == test_threads and peak RSS stays bounded. Below 3
# threads, run Slot 1 and Slot 2 sequentially so `certs` gets all 2 threads
# instead of starving at 1 thread.
if [ -n "$test_threads" ] && [ "$sel_certs" -eq 1 ] && [ "$aux_tracks" -gt 0 ]; then
  if [ "$test_threads" -lt 3 ]; then
    sequential_slots=1
  else
    aux_threads=$((test_threads / 3))
    [ "$aux_threads" -lt 1 ] && aux_threads=1
    [ "$aux_threads" -gt 4 ] && aux_threads=4
    certs_threads=$((test_threads - aux_threads))
    if [ "$certs_threads" -lt 1 ]; then
      certs_threads=1
      aux_threads=$((test_threads - 1))
    fi
  fi
fi

run_tier3() {
  [ "$status" -ne 0 ] && return 0
  local pkg="" tgt="" track="" track_threads="" args=() prev="" a t0 t1 rc=0 cpid=""
  for a in "$@"; do
    if [ "$prev" = "-p" ]; then
      pkg="$a"
    elif [ "$prev" = "--test" ]; then
      tgt="$a"
    fi
    prev="$a"
  done
  if [ -n "$pkg" ] && ! target_selected "$pkg" "$tgt"; then
    return 0
  fi
  case "$pkg::$tgt" in
    recant-smt::certs)
      track="certs"
      track_threads="$certs_threads"
      ;;
    recant-smt::certs_backend)
      track="certs-backend"
      track_threads="$aux_threads"
      ;;
    recant-smt::certs_opt)
      track="certs-opt"
      track_threads="$aux_threads"
      ;;
    recant-smt::certs_cgen_netlist)
      track="certs-cgen-netlist"
      track_threads="$aux_threads"
      ;;
    recant-cli::cli_prove)
      track="cli"
      track_threads="$aux_threads"
      ;;
    recant-core-model::model)
      track="core-model"
      track_threads="$aux_threads"
      ;;
    *)
      track="${tgt:-${pkg:-track}}"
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

run_aux_slot() {
  local aux_pid="" aux_rc=0
  # shellcheck disable=SC2329
  on_aux_signal() {
    trap '' INT TERM
    if [ -n "$aux_pid" ]; then
      kill -TERM "$aux_pid" 2>/dev/null || true
      reap "$aux_pid"
    fi
    exit 143
  }
  trap on_aux_signal TERM INT

  # Heaviest-first LPT chain across the 5 light Tier 3 targets.
  run_tier3 -p recant-cli --test cli_prove -- --ignored --exact \
    check_explain::feistel_counterexample_replays_on_the_cli \
    check_explain::induction_names_failed_obligations_and_reports_model_states \
    check_gate::with_the_solver_check_prove_proves_the_stdlib_and_refutes_a_broken_contract \
    check_prove_loops::annotated_loops_are_proved_with_no_fuel_and_no_run_line \
    diff::diff_live_z3_proved_refuted_unknown_and_no_contracts \
    harness::with_the_solver_harness_proves_and_refuses_on_a_fresh_cache \
    lifted_opt::with_the_solver_a_wrong_candidate_is_refused \
    lifted_opt_mem::with_the_solver_memory_wrappers_are_proved_and_near_misses_refused \
    narrow_contracts::narrow_contract_terms_prove_what_the_body_runs \
    opt::with_the_solver_every_kept_rewrite_is_proved \
    opt::with_the_solver_a_rewrite_that_does_not_prove_is_refused \
    opt_park_z3::with_the_solver_parked_programs_prove_cold_both_ways_and_mutants_are_refuted \
    opt_pebble::with_the_solver_a_burn_is_kept_only_when_its_certificate_proves \
    test_runner::prove_checks_contracts_and_loop_invariants >"$out/05-cli.log" 2>&1 &
  aux_pid=$!
  wait "$aux_pid" || aux_rc=$?
  aux_pid=""
  [ "$aux_rc" -ne 0 ] && return "$aux_rc"

  run_tier3 -p recant-smt --test certs_backend -- --ignored \
    --skip ::tier2_ \
    --skip ::audit_ \
    --skip ::opt_in_ >"$out/02-certs-backend.log" 2>&1 &
  aux_pid=$!
  wait "$aux_pid" || aux_rc=$?
  aux_pid=""
  [ "$aux_rc" -ne 0 ] && return "$aux_rc"

  run_tier3 -p recant-smt --test certs_opt -- --ignored \
    --skip ::tier2_ \
    --skip ::audit_ \
    --skip ::opt_in_ >"$out/03-certs-opt.log" 2>&1 &
  aux_pid=$!
  wait "$aux_pid" || aux_rc=$?
  aux_pid=""
  [ "$aux_rc" -ne 0 ] && return "$aux_rc"

  run_tier3 -p recant-smt --test certs_cgen_netlist -- --ignored \
    --skip ::tier2_ \
    --skip ::audit_ \
    --skip ::opt_in_ >"$out/04-certs-cgen-netlist.log" 2>&1 &
  aux_pid=$!
  wait "$aux_pid" || aux_rc=$?
  aux_pid=""
  [ "$aux_rc" -ne 0 ] && return "$aux_rc"

  run_tier3 -p recant-core-model --test model -- --ignored --exact \
    lifted::the_optimized_crc32_step_is_proved_by_its_lift_certificate >"$out/06-model.log" 2>&1 &
  aux_pid=$!
  wait "$aux_pid" || aux_rc=$?
  aux_pid=""
  return "$aux_rc"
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

# Slot 1: heavy `recant-smt::certs` track.
if [ "$sel_certs" -eq 1 ]; then
  run_tier3 -p recant-smt --test certs -- --ignored \
    --skip ::tier2_ \
    --skip ::audit_ \
    --skip ::opt_in_ \
    --skip lower::a_call_given_the_wrong_words_is_refuted \
    --skip lower::shifts_of_32_and_more_agree_with_bend_and_are_certified >"$out/01-certs.log" 2>&1 &
  pids+=("$!")
  [ "$sequential_slots" -eq 1 ] && wait_tracks
fi

# Slot 2: 5 lighter tracks chained in LPT order.
if [ "$status" -eq 0 ] && [ "$aux_tracks" -gt 0 ]; then
  run_aux_slot &
  pids+=("$!")
fi
wait_tracks

flush_logs
t_wall1=$(date +%s%3N)
summary=""
for track in certs certs-backend certs-opt certs-cgen-netlist cli core-model; do
  if [ -f "$out/time-$track.ms" ]; then
    ms=$(cat "$out/time-$track.ms")
    secs=$(awk -v m="$ms" 'BEGIN { printf "%.1f", m / 1000.0 }')
    summary="${summary:+$summary }${track}=${secs}s"
  fi
done
wall_secs=$(awk -v m="$((t_wall1 - t_wall0))" 'BEGIN { printf "%.1f", m / 1000.0 }')
echo "tier3-solver: tracks: ${summary:-none} (wall=${wall_secs}s)"
exit "$status"

#!/usr/bin/env bash
# recant's steps for the host ship queue. Written by `playbook init`; the repo
# owns this file now. .tree-guard.conf names each step. `ship-queue submit` runs
# the copy at the branch's rebased head; the owner approves a change to it first.
#
#   ship-steps.sh body BODYFILE   refuse a body with no Closes #N, and a
#                                 branch whose PR already merged
#   ship-steps.sh ci              adaptive selection (ci_select.py), load-aware
#                                 2..N worker budgeting (ci_budget.py), weighted
#                                 LPT sharding, and overlapped Tier 2 + Tier 3
#                                 (the tiers: scripts/ship/tiers.md)
#   ship-steps.sh merge PR        squash-merge the gated head: 0 merged,
#                                 75 the base moved, 76 transient
set -u

body() { # BODYFILE
  local merged
  grep -qiE '(^|[^[:alnum:]_])(close[sd]?|fix(e[sd])?|resolve[sd]?):?[[:space:]]+(([[:alnum:]_.-]+/[[:alnum:]_.-]+)?#[0-9]+|https://github\.com/[^/[:space:]]+/[^/[:space:]]+/issues/[0-9]+)' "${1:?usage: ship-steps.sh body BODYFILE}" ||
    { echo 'the PR body names no issue: write "Closes #N"'; return 1; }
  merged=$(gh pr list -R "${SHIP_QUEUE_GH_REPO:?the host queue gives the GitHub repo}" \
    --head "${SHIP_QUEUE_BRANCH:?the host queue gives the branch}" --state merged \
    --json number -q '.[0].number // empty') ||
    { echo "cannot ask GitHub whether $SHIP_QUEUE_BRANCH already merged"; return 1; }
  [ -z "$merged" ] || { echo "PR #$merged already merged $SHIP_QUEUE_BRANCH: start a new branch for new work"; return 1; }
}

tier1_guard() { # CORES
  local secs=$((450 * 16 / ${1:?usage: tier1_guard CORES}))
  [ "$secs" -lt 450 ] && secs=450
  [ "$secs" -gt 900 ] && secs=900
  echo "$secs"
}

packing_tests() {
  runlog --ci-suite packings -- timeout -k 15 360 python3 -B -W error -m unittest discover -s scripts/packings -t .
}

ci() (
  local rc=0 ci_data_root tools work manifest cores build_jobs=4
  local t1_workers=2 t1_threads=2 t1_helpers=2 t2_workers=2 t2_threads=2 t3_shard_budget=2
  local t1_guard ci_target="" budget_lines bk bv
  local sel_json sel_suites sel_packages sel_targets suite need_packings=0 need_t1=0 need_t2=0 need_t3=0 overlap_t1_t2=0
  local setup_log setup_pid="" setup_rc=0
  local shard_pids=()
  local pkg_args=() budget_args=()

  # Skip DWARF debuginfo on CI dev/test builds to cut compile and link time
  # without altering incremental compilation or workload IR emission (#2632).
  export CARGO_PROFILE_DEV_DEBUG=0
  # Under ship-queue (`SHIP_QUEUE_CI=1` + `SHIP_QUEUE_JOB`), honor the leased
  # `CARGO_TARGET_DIR` (`slot-0` or ephemeral) and clean workspace members on
  # worktree path changes so third-party crates stay warm with zero stale hits.
  ci_data_root="${SHIP_QUEUE_DATA_ROOT:-/data/Dev}"

  # Adaptive selection (PLAYBOOK §14, #750, #887, #2632): select suites,
  # affected package closure, and narrowed hub targets from the committed diff
  # against the queue's pinned base ref and print `ci-select:` once.
  sel_json=$(PLAYBOOK_BASE="${SHIP_QUEUE_BASE_REF:-origin/main}" python3 scripts/ship/ci_select.py) || return $?
  printf 'ci-select: %s\n' "$sel_json"
  sel_suites=$(python3 -c 'import json, sys
for s in json.loads(sys.argv[1]).get("suites", []):
    print(s)' "$sel_json") || return $?
  sel_packages=$(python3 -c 'import json, sys
pkgs = json.loads(sys.argv[1]).get("packages")
if isinstance(pkgs, list) and pkgs:
    print(",".join(pkgs))' "$sel_json") || return $?
  sel_targets=$(python3 -c 'import json, sys
tgts = json.loads(sys.argv[1]).get("targets")
if isinstance(tgts, dict) and tgts:
    print(json.dumps(tgts, separators=(",", ":")))' "$sel_json") || return $?
  while IFS= read -r suite; do
    case "$suite" in
      packings) need_packings=1 ;;
      tier1-*) need_t1=1 ;;
      tier2-*) need_t2=1 ;;
      tier3-*) need_t3=1 ;;
    esac
  done <<< "$sel_suites"
  if [ -n "$sel_packages" ]; then
    pkg_args=(--packages "$sel_packages")
  fi
  if [ -n "$sel_targets" ]; then
    pkg_args+=(--targets "$sel_targets")
  fi

  work=$(mktemp -d)
  # shellcheck disable=SC2329
  kill_pids() {
    local p
    [ -z "$setup_pid" ] || kill "$setup_pid" 2>/dev/null || true
    for p in "${shard_pids[@]}"; do
      if [ -n "$p" ]; then
        pkill -P "$p" 2>/dev/null || true
        kill "$p" 2>/dev/null || true
      fi
    done
  }
  # shellcheck disable=SC2329
  cleanup() {
    local p
    trap '' INT TERM
    kill_pids
    if [ -n "$setup_pid" ]; then
      while kill -0 "$setup_pid" 2>/dev/null; do
        wait "$setup_pid" 2>/dev/null || true
      done
    fi
    for p in "${shard_pids[@]}"; do
      if [ -n "$p" ]; then
        while kill -0 "$p" 2>/dev/null; do
          wait "$p" 2>/dev/null || true
        done
      fi
    done
    shard_pids=()
    rm -rf "$work"
    if [ -n "$ci_target" ]; then
      rm -rf "$ci_target" 2>/dev/null || { chmod -R u+rwX "$ci_target" 2>/dev/null || true; rm -rf "$ci_target"; }
    elif [ -n "${CARGO_TARGET_DIR:-}" ] && [ -d "$CARGO_TARGET_DIR/tmp" ]; then
      chmod -R u+rwX "$CARGO_TARGET_DIR/tmp" 2>/dev/null || true
    fi
  }
  trap cleanup EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM

  if [ "${SHIP_QUEUE_CI:-}" = "1" ] && [ -n "${SHIP_QUEUE_JOB:-}" ] && [ -n "${CARGO_TARGET_DIR:-}" ]; then
    :
  else
    case "$PWD" in
      /home/*)
        mkdir -p "$ci_data_root/recant/ci-targets" || return $?
        ci_target=$(mktemp -d "$ci_data_root/recant/ci-targets/job.XXXXXX") || return $?
        export CARGO_TARGET_DIR="$ci_target"
        ;;
      *) unset CARGO_TARGET_DIR ;;
    esac
  fi

  manifest="$work/test-bins.json"
  setup_log="$work/setup.log"
  tools="$ci_data_root/recant-tools"
  cores=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)
  t1_guard=$(tier1_guard "$cores")

  if [ "$need_t2" -eq 1 ] && [ "$need_t3" -eq 1 ]; then
    budget_args=(--overlap-t2-t3)
  elif [ "$need_t1" -eq 1 ] && [ "$need_t2" -eq 1 ] && [ "$need_t3" -eq 0 ]; then
    overlap_t1_t2=1
    budget_args=(--overlap-t1-t2)
  fi
  budget_lines=$(python3 scripts/ship/ci_budget.py "${budget_args[@]}") || return $?
  while IFS='=' read -r bk bv; do
    case "$bk" in
      build_jobs) build_jobs="$bv" ;;
      t1_workers) t1_workers="$bv" ;;
      t1_threads) t1_threads="$bv" ;;
      t1_helpers) t1_helpers="$bv" ;;
      t2_workers) t2_workers="$bv" ;;
      t2_threads) t2_threads="$bv" ;;
      t3_shard_budget) t3_shard_budget="$bv" ;;
    esac
  done <<< "$budget_lines"
  export CARGO_BUILD_JOBS="$build_jobs"

  # Stage 1 (when at least one test tier is selected): overlap Z3 setup
  # with scoped test-binary compilation.
  # Build test binaries first, so each tier's time is its tests only.
  if [ "$need_t1" -eq 1 ] || [ "$need_t2" -eq 1 ] || [ "$need_t3" -eq 1 ]; then
    if [ "${SHIP_QUEUE_CI:-}" = "1" ] && [ -n "${SHIP_QUEUE_JOB:-}" ] && [ -n "${CARGO_TARGET_DIR:-}" ]; then
      local last_wt=""
      if [ -f "$CARGO_TARGET_DIR/.last-worktree" ]; then
        IFS= read -r last_wt < "$CARGO_TARGET_DIR/.last-worktree" || true
      fi
      if [ "$last_wt" != "$PWD" ]; then
        rm -f "$CARGO_TARGET_DIR/.last-worktree"
        local clean_args=() pkg pkg_list
        pkg_list=$(python3 -c 'import json, subprocess
meta = json.loads(subprocess.check_output(["cargo", "metadata", "--no-deps", "--format-version", "1"], text=True))
for p in meta.get("packages", []):
    print(p["name"])') || return $?
        while IFS= read -r pkg; do
          [ -n "$pkg" ] && clean_args+=(-p "$pkg")
        done <<< "$pkg_list"
        if [ "${#clean_args[@]}" -gt 0 ]; then
          cargo clean "${clean_args[@]}" || return $?
        fi
        mkdir -p "$CARGO_TARGET_DIR" || return $?
        printf '%s\n' "$PWD" > "$CARGO_TARGET_DIR/.last-worktree" || return $?
      fi
    fi

    timeout -k 10 300 env RECANT_TOOLS="$tools" bash scripts/smt/setup.sh >"$setup_log" 2>&1 &
    setup_pid=$!

    runlog --name build -- python3 scripts/ship/par-test.py "${pkg_args[@]}" --write-manifest "$manifest" || rc=$?
    if [ "$rc" -ne 0 ]; then
      return "$rc"
    fi
    wait "$setup_pid" || setup_rc=$?
    setup_pid=""
    if [ "$setup_rc" -ne 0 ]; then
      cat "$setup_log"
      case "$setup_rc" in
        124 | 137) echo "Z3 setup (scripts/smt/setup.sh) reached its 300 s hang guard" ;;
      esac
      return "$setup_rc"
    fi
  fi

  runlog --ci-suite playbook -- playbook check --ship || return $?

  wait_shards() {
    local done_pid done_rc p next_pids=()
    while [ "${#shard_pids[@]}" -gt 0 ]; do
      done_pid=""
      done_rc=0
      wait -n -p done_pid "${shard_pids[@]}" || done_rc=$?
      if [ -z "${done_pid:-}" ]; then
        done_pid="${shard_pids[0]}"
        done_rc=0
        wait "$done_pid" || done_rc=$?
      fi
      next_pids=()
      for p in "${shard_pids[@]}"; do
        [ "$p" != "$done_pid" ] && next_pids+=("$p")
      done
      shard_pids=("${next_pids[@]}")
      if [ "$done_rc" -ne 0 ]; then
        case "$done_rc" in
          124) echo "Test shard reached its hang guard (timeout)" ;;
          137) echo "Test shard was killed (SIGKILL): hang guard backstop (timeout -k) or out of memory" ;;
        esac
        kill_pids
        wait 2>/dev/null || true
        shard_pids=()
        return "$done_rc"
      fi
    done
  }

  # Phase 1: Tier 1 fail-fast gate across 2 weighted-LPT shards.
  # When only Tier 1 and Tier 2 are selected (no Tier 3), overlap all 4 shards
  # in one phase so 1-test Tier 2 targets (e.g. cli_selfhost) do not serialize
  # behind Tier 1 or trip the parallel-execution judge (#2668).
  shard_pids=()
  if [ "$need_packings" -eq 1 ]; then
    packing_tests &
    shard_pids+=("$!")
  fi
  if [ "$need_t1" -eq 1 ]; then
    runlog --ci-suite tier1-0 -- runlog --name tier1-0 -- timeout -k 30 "$t1_guard" env RECANT_TOOLS="$tools" RECANT_CERT_HELPERS="$t1_helpers" python3 scripts/ship/par-test.py --manifest "$manifest" --workers "$t1_workers" --test-threads "$t1_threads" --shard 0/2 "${pkg_args[@]}" &
    shard_pids+=("$!")
    runlog --ci-suite tier1-1 -- runlog --name tier1-1 -- timeout -k 30 "$t1_guard" env RECANT_TOOLS="$tools" RECANT_CERT_HELPERS="$t1_helpers" python3 scripts/ship/par-test.py --manifest "$manifest" --workers "$t1_workers" --test-threads "$t1_threads" --shard 1/2 "${pkg_args[@]}" &
    shard_pids+=("$!")
    if [ "$overlap_t1_t2" -eq 0 ]; then
      wait_shards || return $?
      shard_pids=()
    fi
  fi

  # Phase 2: Overlap independent Tier 2 and Tier 3 execution once Tier 1 passes (#2632).
  if [ "$need_t2" -eq 1 ]; then
    runlog --ci-suite tier2-0 -- runlog --name tier2-0 -- timeout -k 30 900 env RECANT_TOOLS="$tools" RECANT_CERT_HELPERS=2 python3 scripts/ship/par-test.py --manifest "$manifest" --workers "$t2_workers" --test-threads "$t2_threads" --shard 0/2 "${pkg_args[@]}" -- --ignored tier2_ &
    shard_pids+=("$!")
    runlog --ci-suite tier2-1 -- runlog --name tier2-1 -- timeout -k 30 900 env RECANT_TOOLS="$tools" RECANT_CERT_HELPERS=2 python3 scripts/ship/par-test.py --manifest "$manifest" --workers "$t2_workers" --test-threads "$t2_threads" --shard 1/2 "${pkg_args[@]}" -- --ignored tier2_ &
    shard_pids+=("$!")
  fi
  if [ "$need_t3" -eq 1 ]; then
    runlog --ci-suite tier3-0 -- runlog --name tier3-0 -- timeout -k 30 1500 env RECANT_TOOLS="$tools" bash scripts/ship/tier3-solver.sh --manifest "$manifest" --test-threads "$t3_shard_budget" --shard 0/2 "${pkg_args[@]}" &
    shard_pids+=("$!")
    runlog --ci-suite tier3-1 -- runlog --name tier3-1 -- timeout -k 30 1500 env RECANT_TOOLS="$tools" bash scripts/ship/tier3-solver.sh --manifest "$manifest" --test-threads "$t3_shard_budget" --shard 1/2 "${pkg_args[@]}" &
    shard_pids+=("$!")
  fi
  if [ "${#shard_pids[@]}" -gt 0 ]; then
    wait_shards || return $?
  fi
  return 0
)

merge() { # PR
  local pr="${1:?usage: ship-steps.sh merge PR}" branch head out state rc=0
  local reason="${SHIP_QUEUE_REASON_FILE:-/dev/null}"
  branch=${SHIP_QUEUE_BASE_REF:?the host queue gives the base ref}
  branch=${branch#*/}
  head=$(git ls-remote origin "refs/heads/$branch" 2>/dev/null | cut -f1)
  [ -n "$head" ] || { echo "cannot read origin $branch" | tee "$reason"; return 76; }
  if [ "$head" != "${SHIP_QUEUE_ONTO:?the host queue gives the rebase base}" ]; then
    echo "$branch moved during the gate" | tee "$reason"
    return 75
  fi
  out=$(cd / && gh pr merge "$pr" -R "${SHIP_QUEUE_GH_REPO:?}" --squash \
    --match-head-commit "${SHIP_QUEUE_TIP:?the host queue gives the pushed head}" 2>&1) || rc=$?
  printf '%s\n' "$out"
  [ "$rc" -eq 0 ] && return 0
  case "$out" in
    *"timed out"*|*timeout*|*"HTTP 50"[0-9]*|*"connection reset"*)
      # The merge may have landed before the error came back.
      state=$(cd / && gh pr view "$pr" -R "$SHIP_QUEUE_GH_REPO" --json state -q .state 2>/dev/null)
      [ "$state" = MERGED ] && return 0
      echo "gh pr merge failed transiently (exit $rc)" > "$reason"
      return 76 ;;
  esac
  echo "gh pr merge exited $rc: $(printf '%s\n' "$out" | tail -n 1)" > "$reason"
  return "$rc"
}

# Sourced by tests for the functions; dispatched only when executed.
if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  case "${1:-}" in
    body) body "${2:-}" ;;
    ci) ci ;;
    merge) merge "${2:-}" ;;
    *) sed -n '2,/^[^#]/{/^#/p;}' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
  esac
fi

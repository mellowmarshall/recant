#!/usr/bin/env bash
# recant's steps for the host ship queue. Written by `playbook init`; the repo
# owns this file now. .tree-guard.conf names each step, and the queue runs the
# base branch's committed copy, so a branch cannot change how it ships.
#
#   ship-steps.sh body BODYFILE   refuse a body with no Closes #N, and a
#                                 branch whose PR already merged
#   ship-steps.sh ci              adaptive selection (ci_select.py), fmt +
#                                 test-binary build when any tier is selected,
#                                 selected tiers in parallel via runlog
#                                 --ci-suite, plus playbook check --ship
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

ci() (
  local rc=0 ci_data_root tools work manifest cores
  local t1_threads t1_workers t1_helpers heavy_active heavy_budget heavy_threads heavy_workers heavy_helpers
  local sel_json sel_suites sel_packages suite need_t1=0 need_t2=0 need_t3=0
  local setup_log
  local setup_pid="" t1_pid="" t2_pid="" t3_pid="" pb_pid=""
  local setup_rc=0 fail_rc=0
  local pkg_args=() idle_prefix=(nice -n 19)

  # Skip DWARF debuginfo on CI dev/test builds to cut compile and link time
  # without altering incremental compilation or workload IR emission.
  export CARGO_PROFILE_DEV_DEBUG=0
  # Each worktree keeps its own Cargo target directory so fingerprints and
  # compile-time `CARGO_MANIFEST_DIR` paths stay isolated across jobs; only
  # `$ci_data_root/recant-tools` (pinned Z3 + content-addressed cert cache) is shared.
  ci_data_root="${SHIP_QUEUE_DATA_ROOT:-/data/Dev}"

  # Adaptive selection (PLAYBOOK §15, #750, #887): select suites and affected
  # package closure from the committed diff against the queue's pinned base ref
  # and print `ci-select:` once.
  sel_json=$(PLAYBOOK_BASE="${SHIP_QUEUE_BASE_REF:-origin/main}" python3 scripts/ship/ci_select.py) || return $?
  printf 'ci-select: %s\n' "$sel_json"
  sel_suites=$(python3 -c 'import json, sys
for s in json.loads(sys.argv[1]).get("suites", []):
    print(s)' "$sel_json") || return $?
  sel_packages=$(python3 -c 'import json, sys
pkgs = json.loads(sys.argv[1]).get("packages")
if isinstance(pkgs, list) and pkgs:
    print(",".join(pkgs))' "$sel_json") || return $?
  while IFS= read -r suite; do
    case "$suite" in
      tier1) need_t1=1 ;;
      tier2) need_t2=1 ;;
      tier3) need_t3=1 ;;
    esac
  done <<< "$sel_suites"
  if [ -n "$sel_packages" ]; then
    pkg_args=(--packages "$sel_packages")
  fi

  work=$(mktemp -d)
  # shellcheck disable=SC2329
  kill_pids() {
    local p
    for p in "$setup_pid" "$t1_pid" "$t2_pid" "$t3_pid" "$pb_pid"; do
      if [ -n "$p" ]; then
        pkill -P "$p" 2>/dev/null || true
        kill "$p" 2>/dev/null || true
      fi
    done
  }
  # shellcheck disable=SC2329
  cleanup() {
    kill_pids
    rm -rf "$work"
  }
  trap cleanup EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM

  manifest="$work/test-bins.json"
  setup_log="$work/setup.log"
  tools="$ci_data_root/recant-tools"
  cores=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)
  t1_workers=$((cores >= 12 ? 3 : 2))
  t1_threads=$((cores / t1_workers))
  [ "$t1_threads" -lt 1 ] && t1_threads=1
  t1_helpers=$((cores >= 8 ? 4 : 2))
  heavy_active=$((need_t2 + need_t3))
  [ "$heavy_active" -lt 1 ] && heavy_active=1
  heavy_budget=$((cores > heavy_active ? cores / heavy_active : 1))
  heavy_workers=$((heavy_budget >= 8 ? 3 : 2))
  heavy_threads=$((heavy_budget > heavy_workers ? heavy_budget / heavy_workers : 1))
  heavy_helpers=2
  if chrt -i 0 true >/dev/null 2>&1; then
    idle_prefix=(chrt -i 0 nice -n 19)
  fi

  # Stage 1 (when at least one test tier is selected): overlap Z3 setup (only
  # if Tier 3 is selected) with scoped test-binary compilation.
  # Build test binaries first, so each tier's time is its tests only.
  # §15 names its tiers by kind of check; recant treats the compile as
  # setup, not as a tier (#171, scripts/ship/tiers.md).
  if [ "$need_t1" -eq 1 ] || [ "$need_t2" -eq 1 ] || [ "$need_t3" -eq 1 ]; then
    if [ "$need_t3" -eq 1 ]; then
      timeout 300 env RECANT_TOOLS="$tools" bash scripts/smt/setup.sh >"$setup_log" 2>&1 &
      setup_pid=$!
    fi

    runlog --name build -- python3 scripts/ship/par-test.py "${pkg_args[@]}" --write-manifest "$manifest" || rc=$?
    if [ -n "$setup_pid" ]; then
      wait "$setup_pid" || setup_rc=$?
      setup_pid=""
    fi
    if [ "$rc" -ne 0 ]; then
      return "$rc"
    fi
    if [ "$setup_rc" -ne 0 ]; then
      cat "$setup_log"
      [ "$setup_rc" -eq 124 ] && echo "Tier 3 setup (scripts/smt/setup.sh) reached its 300 s hang guard"
      return "$setup_rc"
    fi
  fi

  # Stage 2 (PLAYBOOK §15 measured parallel suites, #750, #887, #1087): start
  # each selected suite and `playbook check --ship` concurrently as direct
  # background `runlog --ci-suite` jobs so the queue's parallel judge sees full
  # overlap. Run Tier 1 at normal priority with full host threads while lowering
  # Tier 2, Tier 3 (`nice -n 19`), and `playbook` (`nice -n 10`) so heavy/solver
  # tracks yield CPU to Tier 1's 300 s hang guard and then saturate the host
  # once Tier 1 finishes. Each timeout is a hang guard (§15: 5x the 60 s, 3 min,
  # and 5 min targets), never the tier's bound.
  if [ "$need_t1" -eq 1 ]; then
    runlog --ci-suite tier1 -- runlog --name tier1 -- timeout 300 env RECANT_CERT_HELPERS="$t1_helpers" python3 scripts/ship/par-test.py --manifest "$manifest" --workers "$t1_workers" --test-threads "$t1_threads" "${pkg_args[@]}" &
    t1_pid=$!
  fi
  if [ "$need_t2" -eq 1 ]; then
    runlog --ci-suite tier2 -- runlog --name tier2 -- "${idle_prefix[@]}" timeout 900 env RECANT_CERT_HELPERS="$heavy_helpers" python3 scripts/ship/par-test.py --manifest "$manifest" --workers "$heavy_workers" --test-threads "$heavy_threads" "${pkg_args[@]}" -- --ignored tier2_ &
    t2_pid=$!
  fi
  if [ "$need_t3" -eq 1 ]; then
    runlog --ci-suite tier3 -- runlog --name tier3 -- "${idle_prefix[@]}" timeout 1500 env RECANT_TOOLS="$tools" bash scripts/ship/tier3-solver.sh --manifest "$manifest" --test-threads "$heavy_budget" "${pkg_args[@]}" &
    t3_pid=$!
  fi

  runlog --ci-suite playbook -- "${idle_prefix[@]}" playbook check --ship &
  pb_pid=$!

  # Fail fast: wait for suites as they finish; on any non-zero exit, abort all
  # sibling suites immediately instead of burning minutes on a doomed run.
  local done_pid="" done_rc=0
  while [ -n "$t1_pid" ] || [ -n "$t2_pid" ] || [ -n "$t3_pid" ] || [ -n "$pb_pid" ]; do
    done_pid=""
    done_rc=0
    local live=()
    [ -n "$t1_pid" ] && live+=("$t1_pid")
    [ -n "$t2_pid" ] && live+=("$t2_pid")
    [ -n "$t3_pid" ] && live+=("$t3_pid")
    [ -n "$pb_pid" ] && live+=("$pb_pid")
    wait -n -p done_pid "${live[@]}" || done_rc=$?
    if [ "$done_pid" = "$t1_pid" ]; then
      t1_pid=""
      [ "$done_rc" -eq 124 ] && echo "Tier 1 reached its 300 s hang guard (timeout)"
    elif [ "$done_pid" = "$t2_pid" ]; then
      t2_pid=""
      [ "$done_rc" -eq 124 ] && echo "Tier 2 reached its 900 s hang guard (timeout)"
    elif [ "$done_pid" = "$t3_pid" ]; then
      t3_pid=""
      [ "$done_rc" -eq 124 ] && echo "Tier 3 reached its 1500 s hang guard (timeout)"
    elif [ "$done_pid" = "$pb_pid" ]; then
      pb_pid=""
    fi
    if [ "$done_rc" -ne 0 ]; then
      fail_rc="$done_rc"
      kill_pids
      wait 2>/dev/null || true
      t1_pid="" t2_pid="" t3_pid="" pb_pid=""
      return "$fail_rc"
    fi
  done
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

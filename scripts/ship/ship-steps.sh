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
  local rc=0 tools work manifest cores active track_threads track_workers
  local sel_json sel_suites suite need_t1=0 need_t2=0 need_t3=0
  local fmt_log setup_log
  local fmt_pid="" setup_pid="" t1_pid="" t2_pid="" t3_pid="" pb_pid=""
  local fmt_rc=0 setup_rc=0 t1_rc=0 t2_rc=0 t3_rc=0 pb_rc=0

  # Skip DWARF debuginfo on CI dev/test builds to cut compile and link time
  # without altering incremental compilation or workload IR emission.
  export CARGO_PROFILE_DEV_DEBUG=0

  # Adaptive selection (PLAYBOOK §15, #750): select suites from the committed
  # diff against the queue's pinned base ref and print `ci-select:` once.
  sel_json=$(PLAYBOOK_BASE="${SHIP_QUEUE_BASE_REF:-origin/main}" python3 scripts/ship/ci_select.py) || return $?
  printf 'ci-select: %s\n' "$sel_json"
  sel_suites=$(python3 -c 'import json, sys
for s in json.loads(sys.argv[1]).get("suites", []):
    print(s)' "$sel_json") || return $?
  while IFS= read -r suite; do
    case "$suite" in
      tier1) need_t1=1 ;;
      tier2) need_t2=1 ;;
      tier3) need_t3=1 ;;
    esac
  done <<< "$sel_suites"

  work=$(mktemp -d)
  # shellcheck disable=SC2329
  cleanup() {
    local p
    for p in "$fmt_pid" "$setup_pid" "$t1_pid" "$t2_pid" "$t3_pid" "$pb_pid"; do
      if [ -n "$p" ]; then
        pkill -P "$p" 2>/dev/null || true
        kill "$p" 2>/dev/null || true
      fi
    done
    rm -rf "$work"
  }
  trap cleanup EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM

  manifest="$work/test-bins.json"
  fmt_log="$work/fmt.log"
  setup_log="$work/setup.log"
  tools="${SHIP_QUEUE_DATA_ROOT:-/data/Dev}/recant-tools"
  cores=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)
  active=$((need_t1 + need_t2 + need_t3))
  [ "$active" -lt 1 ] && active=1
  track_threads=$((cores > active ? cores / active : 1))
  track_workers=$((track_threads > 3 ? track_threads / 2 : 2))

  # Stage 1 (when at least one test tier is selected): overlap fmt + Z3 setup
  # (only if Tier 3 is selected) with test-binary compilation.
  # Build every test binary first, so each tier's time is its tests only.
  # §15 names its tiers by kind of check; recant treats the compile as
  # setup, not as a tier (#171, scripts/ship/tiers.md).
  if [ "$need_t1" -eq 1 ] || [ "$need_t2" -eq 1 ] || [ "$need_t3" -eq 1 ]; then
    cargo fmt --all --check >"$fmt_log" 2>&1 &
    fmt_pid=$!
    if [ "$need_t3" -eq 1 ]; then
      timeout 300 env RECANT_TOOLS="$tools" bash scripts/smt/setup.sh >"$setup_log" 2>&1 &
      setup_pid=$!
    fi

    runlog --name build -- python3 scripts/ship/par-test.py --write-manifest "$manifest" || rc=$?
    wait "$fmt_pid" || fmt_rc=$?
    fmt_pid=""
    if [ -n "$setup_pid" ]; then
      wait "$setup_pid" || setup_rc=$?
      setup_pid=""
    fi
    if [ "$fmt_rc" -ne 0 ]; then
      cat "$fmt_log"
      return "$fmt_rc"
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

  # Stage 2 (PLAYBOOK §15 measured parallel suites, #750): start each selected
  # suite as a direct background `runlog --ci-suite` job with live output so
  # `sq_ci_runs.py stamp --verify` verifies active runlog PIDs and `cleanup()`
  # reaches each inner runlog directly. Each timeout is a hang guard (§15:
  # 5x the 60 s, 3 min, and 5 min targets), never the tier's bound.
  if [ "$need_t1" -eq 1 ]; then
    runlog --ci-suite tier1 -- runlog --name tier1 -- timeout 300 python3 scripts/ship/par-test.py --manifest "$manifest" --workers "$track_workers" --test-threads "$track_threads" &
    t1_pid=$!
  fi
  if [ "$need_t2" -eq 1 ]; then
    runlog --ci-suite tier2 -- runlog --name tier2 -- timeout 900 python3 scripts/ship/par-test.py --manifest "$manifest" --workers "$track_workers" --test-threads "$track_threads" -- --ignored tier2_ &
    t2_pid=$!
  fi
  if [ "$need_t3" -eq 1 ]; then
    runlog --ci-suite tier3 -- runlog --name tier3 -- timeout 1500 env RECANT_TOOLS="$tools" bash scripts/ship/tier3-solver.sh --manifest "$manifest" &
    t3_pid=$!
  fi

  # Wait for Tier 1 before launching playbook so cargo checks do not contend
  # with Tier 1 doc tests on the Cargo target lock.
  if [ -n "$t1_pid" ]; then
    wait "$t1_pid" || t1_rc=$?
    t1_pid=""
    [ "$t1_rc" -eq 124 ] && echo "Tier 1 reached its 300 s hang guard (timeout)"
  fi

  runlog --ci-suite playbook -- playbook check --ship &
  pb_pid=$!

  if [ -n "$t2_pid" ]; then
    wait "$t2_pid" || t2_rc=$?
    t2_pid=""
    [ "$t2_rc" -eq 124 ] && echo "Tier 2 reached its 900 s hang guard (timeout)"
  fi
  if [ -n "$t3_pid" ]; then
    wait "$t3_pid" || t3_rc=$?
    t3_pid=""
    [ "$t3_rc" -eq 124 ] && echo "Tier 3 reached its 1500 s hang guard (timeout)"
  fi
  wait "$pb_pid" || pb_rc=$?
  pb_pid=""

  [ "$t1_rc" -ne 0 ] && return "$t1_rc"
  [ "$t2_rc" -ne 0 ] && return "$t2_rc"
  [ "$t3_rc" -ne 0 ] && return "$t3_rc"
  [ "$pb_rc" -ne 0 ] && return "$pb_rc"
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

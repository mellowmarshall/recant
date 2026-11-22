#!/usr/bin/env bash
# recant's steps for the host ship queue. Written by `playbook init`; the repo
# owns this file now. .tree-guard.conf names each step, and the queue runs the
# base branch's committed copy, so a branch cannot change how it ships.
#
#   ship-steps.sh body BODYFILE   refuse a body with no Closes #N, and a
#                                 branch whose PR already merged
#   ship-steps.sh ci              cargo fmt check, cargo test (Tier 1), Tier 2,
#                                 Tier 3 (Z3 solver suite), then playbook check
#                                 --ship (the tiers: scripts/ship/tiers.md)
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
  local rc=0 tools work manifest cores track_threads track_workers
  local fmt_log setup_log tier1_log tier2_log tier3_log pb_log
  local fmt_pid="" setup_pid="" t1_pid="" t2_pid=""
  local fmt_rc=0 setup_rc=0 t1_rc=0 t2_rc=0

  # Skip DWARF debuginfo on CI dev/test builds to cut compile and link time
  # without altering incremental compilation or workload IR emission.
  export CARGO_PROFILE_DEV_DEBUG=0

  work=$(mktemp -d)
  # shellcheck disable=SC2329
  cleanup() {
    local p
    for p in "$fmt_pid" "$setup_pid" "$t1_pid" "$t2_pid"; do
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
  tier1_log="$work/tier1.log"
  tier2_log="$work/tier2.log"
  tier3_log="$work/tier3.log"
  pb_log="$work/playbook.log"
  tools="${SHIP_QUEUE_DATA_ROOT:-/data/Dev}/recant-tools"
  cores=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)
  track_threads=$((cores > 1 ? cores / 2 : 1))
  track_workers=$((track_threads > 3 ? track_threads / 2 : 2))

  # Stage 1 (overlap fmt + Z3 setup with test-binary compilation):
  # Long suites run through runlog (PLAYBOOK §1.1): the full output goes to
  # /data/Dev/runs/<repo>/ and a summary of cargo's test results prints here.
  # Build every test binary first, so each tier's time is its tests only.
  # §15 names its tiers by kind of check; recant treats the compile as
  # setup, not as a tier (#171, scripts/ship/tiers.md).
  cargo fmt --all --check >"$fmt_log" 2>&1 &
  fmt_pid=$!
  timeout 300 env RECANT_TOOLS="$tools" bash scripts/smt/setup.sh >"$setup_log" 2>&1 &
  setup_pid=$!

  runlog --name build -- python3 scripts/ship/par-test.py --write-manifest "$manifest" || rc=$?
  wait "$fmt_pid" || fmt_rc=$?
  fmt_pid=""
  wait "$setup_pid" || setup_rc=$?
  setup_pid=""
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

  # Stage 2 (2 balanced tracks, zero Cargo lock contention and no CPU thrashing):
  # Track 1: Tier 1 -> Tier 3 (pre-built binaries via $manifest; Tier 1 also runs
  #          doc tests while Tier 2 uses pre-built binaries only).
  # Track 2: Tier 2 (via $manifest) -> playbook check --ship.
  # Each timeout is a hang guard, not the tier's bound: the tiers are bounded
  # by their tests' declared work budgets (recant_meter::budgets, checked in
  # Tier 1; scripts/ship/tiers.md, Work budgets), the same on every host.
  # §15: at most 5 times the tier's wall-time target (60 s, 3 min, and 5 min).
  (
    t1=0
    runlog --name tier1 -- timeout 300 python3 scripts/ship/par-test.py --manifest "$manifest" --workers "$track_workers" --test-threads "$track_threads" >"$tier1_log" 2>&1 || t1=$?
    if [ "$t1" -ne 0 ]; then
      [ "$t1" -eq 124 ] && echo "Tier 1 reached its 300 s hang guard (timeout)" >>"$tier1_log"
      exit "$t1"
    fi
    t3=0
    # Tier 3: the solver certificate suite (#557), on x86_64 CI hosts
    # (ship_ci_arch=x86_64; each host bootstraps only the pinned Z3 zip into
    # $SHIP_QUEUE_DATA_ROOT/recant-tools). Bounded by Z3's deterministic rlimit;
    # the 1500 s timeout is a hang guard (§15's Tier 3 ceiling, #678): warm runs
    # on the persistent host certificate cache take ~5 min since #697.
    runlog --name tier3 -- timeout 1500 env RECANT_TOOLS="$tools" bash scripts/ship/tier3-solver.sh --manifest "$manifest" >"$tier3_log" 2>&1 || t3=$?
    if [ "$t3" -ne 0 ]; then
      [ "$t3" -eq 124 ] && echo "Tier 3 reached its 1500 s hang guard (timeout)" >>"$tier3_log"
      exit "$t3"
    fi
  ) &
  t1_pid=$!

  (
    t2=0
    runlog --name tier2 -- timeout 900 python3 scripts/ship/par-test.py --manifest "$manifest" --workers "$track_workers" --test-threads "$track_threads" -- --ignored tier2_ >"$tier2_log" 2>&1 || t2=$?
    if [ "$t2" -ne 0 ]; then
      [ "$t2" -eq 124 ] && echo "Tier 2 reached its 900 s hang guard (timeout)" >>"$tier2_log"
      exit "$t2"
    fi
    pb=0
    playbook check --ship >"$pb_log" 2>&1 || pb=$?
    exit "$pb"
  ) &
  t2_pid=$!

  wait "$t1_pid" || t1_rc=$?
  t1_pid=""
  wait "$t2_pid" || t2_rc=$?
  t2_pid=""

  [ -s "$tier1_log" ] && cat "$tier1_log"
  [ -s "$tier2_log" ] && cat "$tier2_log"
  [ -s "$tier3_log" ] && cat "$tier3_log"
  [ -s "$pb_log" ] && cat "$pb_log"

  [ "$t1_rc" -ne 0 ] && return "$t1_rc"
  [ "$t2_rc" -ne 0 ] && return "$t2_rc"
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

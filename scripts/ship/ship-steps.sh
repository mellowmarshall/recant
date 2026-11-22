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

ci() {
  local rc tools
  cargo fmt --all --check || return $?
  # Long suites run through runlog (PLAYBOOK §1.1): the full output goes to
  # /data/Dev/runs/<repo>/ and a summary of cargo's test results prints here.
  # Build every test binary first, so each tier's time is its tests only.
  # §15 names its tiers by kind of check; recant treats the compile as
  # setup, not as a tier (#171, scripts/ship/tiers.md).
  runlog --name build -- cargo test --workspace --locked --no-run || return $?
  # Each timeout is a hang guard, not the tier's bound: the tiers are bounded
  # by their tests' declared work budgets (recant_meter::budgets, checked in
  # Tier 1; scripts/ship/tiers.md, Work budgets), the same on every host.
  # §15: at most 5 times the tier's wall-time target (60 s and 3 min).
  runlog --name tier1 -- timeout 300 python3 scripts/ship/par-test.py ||
    { rc=$?; [ "$rc" -eq 124 ] && echo "Tier 1 reached its 300 s hang guard (timeout)"; return "$rc"; }
  runlog --name tier2 -- timeout 900 python3 scripts/ship/par-test.py -- --ignored tier2_ ||
    { rc=$?; [ "$rc" -eq 124 ] && echo "Tier 2 reached its 900 s hang guard (timeout)"; return "$rc"; }
  # Tier 3: the solver certificate suite (#557), on x86_64 CI hosts
  # (ship_ci_arch=x86_64; each host bootstraps only the pinned Z3 zip into
  # $SHIP_QUEUE_DATA_ROOT/recant-tools). Bounded by Z3's deterministic rlimit;
  # the 3600 s timeout is a hang guard covering a cold cache (~27 min cold,
  # ~6 min warm on 7C56).
  tools="${SHIP_QUEUE_DATA_ROOT:-/data/Dev}/recant-tools"
  timeout 300 env RECANT_TOOLS="$tools" bash scripts/smt/setup.sh >/dev/null ||
    { rc=$?; [ "$rc" -eq 124 ] && echo "Tier 3 setup (scripts/smt/setup.sh) reached its 300 s hang guard"; return "$rc"; }
  runlog --name tier3 -- timeout 3600 env RECANT_TOOLS="$tools" bash scripts/ship/tier3-solver.sh ||
    { rc=$?; [ "$rc" -eq 124 ] && echo "Tier 3 reached its 3600 s hang guard (timeout)"; return "$rc"; }
  playbook check --ship
}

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

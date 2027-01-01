# Test tiers

The tiers of PLAYBOOK §14 for recant's tests. The bounds are on the whole
command, as `ci()` in [ship-steps.sh](ship-steps.sh) runs it, not on each
test binary. `ci()` selects the required suites, workspace package closure
(`packages`), and narrowed hub test targets (`targets`) from the committed diff
via [ci_select.py](ci_select.py) (`playbook.json` `ci.select`, `ci.adaptive: true`,
`ci.parallel: 4`, `ci.planner`, and `ci.probes`), prints `ci-select: <JSON>` once,
computes load-aware `2..N` test concurrency and RAM-bounded `CARGO_BUILD_JOBS`
via [ci_budget.py](ci_budget.py) (honoring `SHIP_QUEUE_CI_WORKERS` when provided
by `ship-queue`), and builds the selected test binaries first when any test tier
is selected so a tier's time is its tests. It then runs `playbook check --ship`
alone and fails fast.
When Tier 3 is selected, selected Tier 1 shards (`tier1-0`/`tier1-1`) run first
as a fail-fast gate, and once Tier 1 passes, selected Tier 2 (`tier2-0`/`tier2-1`)
and Tier 3 (`tier3-0`/`tier3-1`, using 2-slot LPT per shard: `certs` alongside a
sequential chain of the 5 lighter tracks) execute concurrently while sharing the
adaptive worker budget and host-wide Z3 `SolverGate`. When only Tier 1 and Tier 2
are selected (no Tier 3), all four shards (`tier1-0/1` and `tier2-0/1`) overlap
in one parallel phase under the adaptive worker budget (#2668). A failed shard
stops all active siblings immediately. Tests are partitioned deterministically
across shards and
chunks via duration-weighted Longest Processing Time (LPT) scheduling
([par_shard.py](par_shard.py), [test_weights.py](test_weights.py)), zeroing
weights on `#[ignore]` tests during Tier 1 so skipped Tier 2/3 tests never skew
Tier 1 balance. Doc tests run in shard 0; scoped workspace invariants
(`recant-meter-budgets::invariants`) run in shard 1.

Under `ship-queue` (`SHIP_QUEUE_CI=1` with `SHIP_QUEUE_JOB`), CI honors the
exclusively leased `CARGO_TARGET_DIR` (`slot-0` warm target — guarded by
`flock` and a lease on remote hosts, or an `O_EXCL` PID/TTL lease locally — or
a job-private ephemeral target when `slot-0` is busy) so concurrent jobs never
share Cargo output. A `.last-worktree` marker in `$CARGO_TARGET_DIR` tracks the
checkout path that last compiled workspace crates: remote `slot-0` jobs run in
one fixed checkout path and reuse both third-party dependencies and unchanged
workspace crates warm, whereas local jobs whose worktree path differs run
`cargo clean -p` on all workspace members before Stage 1 so third-party crates
stay warm without serving stale mtime-fresh binaries or wrong
`CARGO_MANIFEST_DIR` paths. Outside `ship-queue` (local manual runs), `/home/`
worktrees create a fresh target directory under
`$SHIP_QUEUE_DATA_ROOT/recant/ci-targets/` (default `/data/Dev`) and remove it
on exit, and other worktrees use their own `target/`, overriding any ambient
`CARGO_TARGET_DIR`.

When `ci_select.py` returns
a scoped package list that omits `recant-meter-budgets`, Stage 1 pre-builds
`recant-meter-budgets --test invariants` (which depends only on `recant-meter`,
avoiding rebuilding `recant-cli`) and Tier 1 runs all workspace-wide invariants
(`tiers::`, `budgets::`, `cert_trust::`, `fleet_reads::`, `ship_select::`,
`tier_opt_in::`) from the manifest so tier, budget, and certificate-trust
invariants hold on every run without compiling inside Tier 1. §14 names its
tiers by kind of check; recant treats the compile as setup, not as a tier (#171).

| Tier | What | Command (in `ci()`) | Bound |
|------|------|---------------------|-------|
| build | compile every selected `--lib --test '*' --bin workloads` binary and write its manifest (setup, not a tier; skipped when no test tier is selected) | `python3 scripts/ship/par-test.py --write-manifest <file>` (with `--packages` when scoped, overlapped with `scripts/smt/setup.sh`) | not timed against §15 |
| 1 | every test that is not `#[ignore]`: the unit tests and a representative real-program check of each kind | `runlog --ci-suite tier1-K -- runlog --name tier1-K -- timeout -k 30 "$t1_guard" env RECANT_TOOLS="$tools" python3 scripts/ship/par-test.py --manifest <file> --shard K/2` | its work limits (below); under 60 s is §15's, for information |
| 2 | the heavy real-program checks: the tests named `tier2_*`, each `#[ignore = "tier2"]` | `runlog --ci-suite tier2-K -- runlog --name tier2-K -- timeout -k 30 900 env RECANT_TOOLS="$tools" python3 scripts/ship/par-test.py --manifest <file> --shard K/2 -- --ignored tier2_` | its work limits (below); under 3 minutes is §15's, for information |
| 3 | the Z3 solver certificate suite (`#[ignore = "needs Z3..."]`, #557): `recant-smt --test certs`, CLI solver tests, and `recant-core-model --test model` solver tests, run concurrently with host-wide `SolverGate` (`flock` slots under `RECANT_TOOLS/z3-slots`) capping live Z3 processes on x86-64 CI hosts (`ship_ci_arch=x86_64`) | `runlog --ci-suite tier3-K -- runlog --name tier3-K -- timeout -k 30 1500 env RECANT_TOOLS="$tools" bash scripts/ship/tier3-solver.sh --manifest <file> --shard K/2` (with pinned Z3 from `scripts/smt/z3.pin` bootstrapped into `$SHIP_QUEUE_DATA_ROOT/recant-tools`) | Z3's deterministic `rlimit` per query (capped host-wide at <= 6 live Z3 processes on cache misses) |
| playbook | repo playbook gates (`ci.always: ["playbook"]`, always runs) | `runlog --ci-suite playbook -- playbook check --ship` | PLAYBOOK §15 |
| opt-in | the tests that need an external tool that is not a declared CI tool (Bend 2 `bun`, SPICE, Icarus Verilog, KLayout), or audits past every bound | none: run them by hand with `--ignored` | none |

- A Tier 2 test is marked by its name: the `tier2_` prefix, which is the
  filter of the Tier 2 line of `ci()`. Its `#[ignore = "tier2"]` keeps it
  out of Tier 1.
- A Tier 3 test is marked by `#[ignore = "needs Z3..."]` (#557). CI runs
  every Tier 3 test on x86-64 CI hosts (`ship_ci_arch=x86_64`, keeping
  the solver off aarch64 where another Z3 build could spend `rlimit`
  differently) using the pinned Z3 binary (`scripts/smt/z3.pin`) fetched
  into `$SHIP_QUEUE_DATA_ROOT/recant-tools` (`cert_cache::MAX_BYTES` in
  `crates/recant-smt/src/cert_cache.rs`), with no multi-megabyte lock file
  and without `ship_ci_path=recant-tools` (so remote x86-64 hosts qualify
  immediately and fetch only the Z3 archive rather than syncing SPICE tools).
  `crates/recant-meter-budgets/tests/invariants/tiers.rs` verifies exact bijection between
  all `#[ignore = "needs Z3..."]` tests and `scripts/ship/tier3-solver.sh`.
- The opt-in set is declared once, by ignore reason, in `OPT_IN` of
  [crates/recant-meter-budgets/tests/invariants/tiers.rs](../../crates/recant-meter-budgets/tests/invariants/tiers.rs).
  It holds the `audit:` tests (`tests/audit.rs`, `tests/backend_audit`,
  `costing::audit_*`, and undecided-claim audits), the 2 Bend 2 (`bun`)
  tests in `lower.rs` (`needs Bend 2 and Z3`), and the SPICE/Baseline/layout
  external-tool suites. The `tier2_` tests of `certs` run in Tier 2, and
  `certs.lock` remains compact for Tier 2's audit replay (`#556`).
- That file's Tier 1 test reads every crate's sources, `ci()` in
  `ship-steps.sh`, and `scripts/ship/tier3-solver.sh`. It fails when an
  ignored test is in neither Tier 2, Tier 3, nor the opt-in set, when a
  `tier2_` test is not ignored as Tier 2, when any `needs Z3` test is
  missed (or any non-Z3 ignored test selected) by `tier3-solver.sh`, when a
  shard does not get `RECANT_TOOLS="$tools"` or the Z3 setup does not run
  for every tier (#2324), or when any tier's `timeout` is not its declared hang guard (Tier 1's
  `tier1_guard` by host cores, 900 s, 1500 s) with its `-k 30` backstop.
- **Wall time is not the gate (#170, #173).** A wall-clock bound fails on a
  slow or loaded host and passes on a fast one. Each `timeout` is a hang
  guard (Tier 2 900 s, Tier 3 1500 s: §15's 5 times each tier's target —
  3 min and 5 min; #678), never the tier's bound. Tier 1's shard plan
  shrinks with the host (`cores / 2` test threads), and a selection of almost
  the whole workspace passes 300 s even at 16 or more cores, so its guard is
  `tier1_guard`: `450 * 16 / cores`, at least 450 s and at most 900 s
  (#2016, #2284). The solver's limits are Z3's deterministic `rlimit`
  (the recant-smt README, The solver), not seconds.
  The tiers are bounded by work instead (next section). PLAYBOOK §15 still
  states the tiers in seconds: an owner item on #1.
- **A hang guard ends the shard's processes (#2064, #2065).** At the guard,
  `timeout` sends SIGTERM. `par_process.py` forwards it to each test's
  process group and sends SIGKILL after 2 s (`KILL_GRACE_SECS`), so a test
  that ignores SIGTERM cannot hold the shard or outlive it; the shard ends
  with exit 124. In Tier 3, `tier3-solver.sh` waits until every track has
  done this before it exits. `timeout -k 30` is the backstop: it sends
  SIGKILL to the shard's own command (exit 137) only when that cleanup
  hangs, and the tests can then outlive the shard. Keep the backstop well
  above the 2 s grace.
- Accepted limit: a test process that starts its own session (`setsid`) is
  outside the process group and is not killed. If it also holds the test's
  output pipes, `par-test.py` waits for it and ignores Ctrl-C and SIGTERM
  during the cleanup. In CI the `-k 30` backstop bounds that wait.
- To move a test to Tier 2: rename it `tier2_<name>` and add
  `#[ignore = "tier2"]`. Keep a cheaper check of the same kind in Tier 1.

## Work budgets (#173)

The tiers' bounds are deterministic work, the same on every host, in
place of §15's seconds:

- **Meters.** Each engine counts its own work in a unit of
  `recant_meter::Unit` ([crates/recant-meter](../../crates/recant-meter/src/lib.rs)):
  emulator steps (`Emu`), R-MIR interpreter steps (`Interp`), SMT query
  bytes (`Query`), e-graph nodes and matches (`Egraph`), Recant source
  bytes parsed (`Parse`), PISA-T instructions compiled (`Compile`), LLVM
  instructions lifted (`Lift`), bytes deflated (`Deflate`), bytes piped
  to an external tool (`Extern`), Recant-Core model cycles (`Core`), layout
  router attempts (`Route`), steps of a test's own exhaustive runner
  (`Sweep`, charged by that test's code), LLVM IR bytes given to the
  lifter's reader gate (`LiftIr`, each text gated), LLVM IR bytes given to
  the checker's reader gate (`SmtIr`, each text gated), SPICE bank-model time steps (`Bank`), PWL source bytes built
  (`Deck`), SPICE deck lines or PWL points scanned (`DeckScan`), and
  child `recant` processes started by a budgeted CLI test (`Child`). An
  engine counts in a local integer and charges its thread's account once
  a run. What each unit bounds: the crate's docs.
- **Budgets.** Every Tier 2 test, and each heavy Tier 1 test, starts its
  budget with `let _budget = recant_meter_budgets::budget!();` as the first line
  of its body. The budgets are stated once, in `BUDGETS` of
  [recant-meter-budgets](../../crates/recant-meter-budgets/src/lib.rs) (a
  `[dev-dependencies]`-only crate so budget table edits never invalidate
  library builds across the workspace, #887), whose docs give
  which Tier 1 tests are heavy, the calibration and when a test fails
  (past its budget, or under half of it). Each test has its own account, so tests
  that run in parallel do not mix their counts; a thread it spawns charges
  it through `recant_meter::carry`, and a value shared between tests
  (`recant_meter::Once`) charges its building to each test that reads it.
- **Tier limits.** Each tier's limit, per unit, is stated once, in
  `TIER_LIMITS` of the same crate. The Tier 1 check
  [budgets.rs](../../crates/recant-meter-budgets/tests/invariants/budgets.rs) sums the
  budgets of each tier (a test's tier is read from its ignore reason, as
  above) and fails when a sum passes its tier's limit, when a Tier 2 test
  has no budget or no positive unit value, or when a thread spawn without `carry` or a `OnceLock`
  lets work escape its test's account.
- **Not metered.** Work in another process other than `recant`: rustc, Z3,
  and GNU gzip (but for the bytes piped to it). The `recant` binary of a
  budgeted CLI test is metered through the test helper (`Child`, plus
  the child's own work forwarded through `RECANT_METER_OUT`); the other
  CLI binaries (`recant-energy-lock`) are not in a budgeted test today.
  Each `--opt` run in Tier 1 or Tier 2 checks the pinned Z3 binary of the
  CI setup (`Z3::from_env`, #2324), and runs it only for a query that the
  certificate cache does not hold. The Z3 solver suite is Tier 3 (#557).
  Z3's work is bounded by its `rlimit`.
  Tier 1 tests that are not heavy have no budget.
- **Tier 1 growth rule (#526).** Any new Tier 1 test that takes more than
  2.5 reference seconds needs a `recant_meter` budget (in
  [recant-meter-budgets](../../crates/recant-meter-budgets/src/lib.rs)) and a stated
  reason in its PR to stay in Tier 1 rather than moving to `tier2_` with
  a cheaper Tier 1 representative. Because host speed varies by 2x to 3x
  across days, turn a local wall measurement into CI-10318 reference
  seconds using `f = size_today / 26.17` (today's `recant-backend --test
  size` on the base commit divided by CI job 10318's 26.17 s in the same
  hour) or per-binary scaling against CI job 10318 (`tier1-20261114T183153Z`
  = 293.36 s sum / 297 s wall; `tier2-20261114T183651Z` = 206.61 s).
- **Reference seconds and wall time, for information only** (2026-11-16,
  reference x86_64 WSL host, `--test-threads=6`, after the build step). Reference
  seconds normalize local wall time on the reference x86_64 WSL host against CI job
  10318 (`tier1-20261114T183153Z.log`: 293.36 s binary sum / 297 s wall;
  `tier2-20261114T183651Z.log`: 206.61 s) because host speed varies
  2x–3x across days. Each Tier 1 binary is scaled by CI job 10318's
  ratio `ci_b / main_b` (or divided by the same-hour `f = size_today /
  26.17` for binaries added after job 10318), and Tier 2 is scaled by
  `206.61 / wall_main` (`2.5571`): on `origin/main` (`31d9130`, `f = 5.10 /
  26.17 = 0.1949`) Tier 1 94.32 s (308.24 ref s) / Tier 2 80.80 s (206.61
  ref s); after `#526` Tier 1 39.07 s (107.29 ref s) / Tier 2 128.47 s
  (328.50 ref s).

## The audit tier (#551) and its replay in CI (#556)

A named audit tier: the cross-checks of the structural backend and lift
checks (`--test backend_audit`, `audit:` opt-in) and the solver tests of #551
(`tests/certs/lift_sim_tops.rs`, `needs Z3` in Tier 3 since #557). Tier 2
replays all 8 against `certs.lock` with no solver so `certs-ratchet` gates
regressions even before Tier 3 runs. The cross-check of the two lift
certificates ran in no tier before #551, and a disagreement stayed unseen on
main from #202 to #551 (`gcd` and `gaps::shift_in_loop`: `lift-struct`
proved, `lift-sim` refuted; crates/recant-smt/README.md, The loop-top
relation's two gaps).

- **What CI runs (#556, #564).** Each of these 8 tests is one body that
  takes a solver handle (listed once, in `cert_lock::RECORDED`). Tier 2
  runs every body against `certs.lock`, the committed record of the
  solver's answers, with no solver, in one test of each test binary:
  `tier2_audit_reproduces_certs_lock` (the 5 bodies of `backend_audit`)
  and `tier2_lift_sim_tops_reproduces_certs_lock` (the 3 of
  `lift_sim_tops`); crates/recant-smt/README.md, The certificates lock.
  Each runs its bodies with a replay that records, so the tests' own
  expectations (proved; the named near misses refuted; the lists
  `UNDECIDED_BACKEND` and `SLOW_LIFT_SIM`) are checked on the recorded
  answers, and then compares the rows they recorded with the lock's rows
  of those tests, byte for byte: everything but the solver's outputs is
  made again from the source. A certificate whose text is new or changed
  has no row, and the test fails with the writer's command. Both are
  Tier 2 tests under their work budgets (`recant_meter_budgets`) and
  Tier 2's hang guard; they take 13.6 s and 1.3 s (reference x86_64 host, 6
  threads; the 8 replays they replace took 19.0 s and 1.3 s). The bodies
  run once on a ship.
- **What `scripts/generate/all.sh --check` checks** (the `generations`
  gate): first the lock's rules with no solver and no certificate built
  (about a second): its form and order, the audit's rule, every query
  row named, and every certificate row's test one of the 8 recorded
  tests, each with a row (#564). Then the reproduction of its rows
  (#571, PLAYBOOK §4): the 2 budgeted Tier 2 tests above, run again
  through `runlog --name certs-lock-reproduce` under a hang guard of
  600 s, so `--check` fails on a lock that is not what the bodies record
  now. The bodies run under their work budgets in the gate as in Tier 2;
  on a ship they run twice (about 15 s of test time more with the
  binaries built). Without `--check`, `all.sh` writes
  the lock when the pinned Z3 is present; with no Z3 it writes nothing,
  says so in one line that names the 2 Tier 2 tests, runs no test body,
  and checks the rules (its exit).
- **What CI does not prove.** That a recorded answer is Z3's: CI proves
  that the texts it builds are the texts that were answered, that the
  tests accept the recorded answers, and that the lock is what the suites
  record now. `recant-certs-lock verify`, with Z3, asks the solver again
  for every row (2,526 s). Since #557, Tier 3 runs the live `needs Z3` suite
  (including `lift_sim_tops`) on x86-64 CI hosts with the shared cache, while
  `certs.lock` stays compact for Tier 2 replay and `certs-ratchet`; a bounded
  part of `verify` needs each row's time or spent rlimit in the lock first
  (open, #562).
- **The writer** (needs Z3; the cache answers what it holds):

      cargo run --locked -p recant-smt --bin recant-certs-lock -- write

  A PR that changes a certificate these tests build writes the lock again
  (Tier 2 fails until it does). A row that was proved and is not any
  more needs a line under `## Certificate Intent` (the `certs-ratchet`
  step of playbook.json).
- **The cross-check by hand:**

      cargo test -p recant-smt --test backend_audit -- --ignored --nocapture lift_sim_certificates_agree_with_the_structural_check

- **Its rule:** no function is proved by one certificate and refuted by
  the other; the disagreements must be 0. A function leaves the
  comparison (`SLOW_LIFT_SIM`) only with a written reason and its solver
  answers. The whole-function backend certificates that are undecided
  are listed in `UNDECIDED_BACKEND` with their measured answers (8 since
  #596 proved `ops_signed`'s two by their parts; the four of
  `refused_wide` and of `saturating_rounding_doubling_high_mul` by the
  two-word product, #496); a listed certificate that proves, or is refuted, fails the test
  until its entry is removed.
- **Its time** (reference x86_64 host, 6 threads, `RECANT_CERT_HELPERS=3`,
  after the build step): the whole `backend_audit` binary takes 17 s on a
  warm cache; the cross-check alone took 508.8 s on a cold one (#551),
  and the whole binary asked anew with no cache (`recant-certs-lock
  verify`, with `lift_sim_tops`) 2,526 s (#556). The 8 Tier 2 replays
  take about 16 s.
- **Last run:** 2026-11-18, #596 (on main bd5e101; over #556's 2026-11-16
  baseline), with Z3: the 5 `backend_audit` tests and the 3
  `lift_sim_tops` tests pass. The cross-check: 41 functions compared; 38 proved/proved,
  2 proved/undecided (`gcd_euclid`, `isqrt_newton`: `lift-sim` undecided at
  the attempt limit; `kernels::ops_signed` now proved/proved in #596), 1
  undecided/refuted (`gaps::wrong_bound`, refuted by `lift-sim`'s bound
  claim); **0 disagreements**. Left out: `fix16_div` (`SLOW_LIFT_SIM`). The
  whole-function backend certificates: 86 built, 78 proved, the 8 of
  `UNDECIDED_BACKEND` undecided (phase 1 of #556 saw only `ops_signed`'s
  `backend`, because the test stopped at its first failure; it now
  collects every failure before it fails).

## Tier 3: the Z3 solver suite (#557, #574)

Since #557, every `#[ignore = "needs Z3..."]` test runs in CI Tier 3 via
`scripts/ship/tier3-solver.sh` on x86-64 CI hosts (`ship_ci_arch=x86_64`,
`ship_ci_tool=curl`), using the pinned Z3 binary (`scripts/smt/setup.sh`)
and the shared host certificate cache (`cert_cache::MAX_BYTES`). The two
Bend 2 (`bun`) tests in `lower.rs` (`needs Bend 2 and Z3`) and the `audit:`
tests remain opt-in.

- **2026-11-20 Tier 3 enablement run (main `247fd1e`, #557):** ran all 247
  `needs Z3` tests (`241` `recant-smt --test certs`, `4` `recant-cli --test cli`,
  `2` `recant-core-model`). Initial audit surfaced 4 stale post-#656 pins
  (0 refutations): `lifted_opt` counts/PISA-T pins, `two64_whole` 193-check
  case count and `rlimit 1,000` (all 192 cases now prove at `rlimit 10,000`),
  `two64_whole` `lift` now proving as one query, and 2 unkept `ops_sext`
  `bvmul`-distributivity e-graph candidates (`UNDECIDED_CANDIDATES`). After
  updating those 4 expectations, the exact `ship-steps.sh` Tier 3 step
  (`SHIP_QUEUE_DATA_ROOT=/data/Dev`) passed end-to-end via `runlog`
  (`247 passed, 0 failed` in `8m03s` warm under `CPUQuota=400%`: `certs` 241,
  `cli` 4, `core-model` 2).
- **Hang guard (#678):** `timeout 1500` (5× PLAYBOOK §15's 5 min Tier 3
  target). Since #697's parallel Tier 3 tracks, a warm run on the per-host
  certificate cache (`$SHIP_QUEUE_DATA_ROOT/recant-tools`) took `5m05s`
  (`305 s`, ship-queue job 10971 / PR #700 on `ceb3b4b` — 5 s above the
  informational 300 s target, well inside the 1500 s hang guard). A fully
  cold cache (a new Z3 pin or `CHECKER_VERSION`, or an emptied host cache)
  can still exceed 1500 s (the serial #557/#574 baseline below took 1,641 s
  cold). Such a run fails closed at exit 124; `cert_cache` persists each
  completed query atomically as it finishes, so retrying on the same host (or
  pre-warming `scripts/ship/tier3-solver.sh` on that host) resumes from a
  partly warm cache. Because `recant_smt::solver::HANG_SECS` (1800 s) exceeds
  the 1500 s Tier 3 step guard, a stuck Z3 query inside Tier 3 now fails
  closed with the Tier 3 step-guard timeout rather than the per-query guard.

Baseline measurement from #557/#574:

- **When and where:** 2026-11-16, main `22ba3bf`, reference x86_64 host,
  the pinned Z3 and the shared certificate cache, `RECANT_CERT_HELPERS=3`,
  `--test-threads=2`, through `runlog` under a hang guard.
- **What ran:** every `needs Z3` test of `recant-smt`'s `certs` binary
  (one module at a time), the 7 `opt_in_` tests
  of `certs`, the 4 CLI solver tests (`lifted_opt`, `opt`) and the 2
  `recant-core-model` tests (`lifted`, `table_crc`).
- **Result:** 238 passed, 3 failed; no certificate was refuted.
  - `lower::a_call_given_the_wrong_words_is_refuted` and
    `lower::shifts_of_32_and_more_agree_with_bend_and_are_certified` need
    a real `bun` (Bend 2) and the host has none. The first is refuted as
    it must be before its Bend run; the second runs Bend first, so on a
    host with no `bun` its `lower` and `lower-sim` certificates are not
    decided.
  - `lift_div_sweep::opt_in_every_reciprocal_lemma_proves_well_inside_the_limit`
    was stale since `cf191ac` (the reader's gate refuses `udiv i8 %a, 129`:
    LLVM prints `-127`). Since #574 it writes each divisor as LLVM prints
    it: 1,224 lemmas proved, the worst at rlimit 14,750,832 (14.8 % of
    `ATTEMPT_RLIMIT`), 100 s.
- **Time and memory:** cold 1,641 s (7,153 queries asked anew, 9,077 from
  the cache), warm 363 s (0 asked anew); peak memory 2.2 GB for the whole
  run. The slowest cold: `lift_trips` 582 s, `opt_in` `lift_euclid` 218 s,
  `slices` 152 s, the CLI tests 116 s.
- **Tests that ask the shared cache nothing** (each run alone, #574): the
  6 `cache` tests, `two64_whole::an_undecided_case_leaves_the_claim_undecided`
  and `backend_split::undecided_premises_leave_the_claim_undecided` use a
  cache of their own, as meant.

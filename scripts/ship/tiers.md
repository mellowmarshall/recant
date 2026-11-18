# Test tiers

The tiers of PLAYBOOK §15 for recant's tests. The bounds are on the whole
command, as `ci()` in [ship-steps.sh](ship-steps.sh) runs it, not on each
test binary. `ci()` builds every test binary first, so a tier's time is its
tests. §15 names its tiers by kind of check; recant treats the compile as
setup, not as a tier (#171).

| Tier | What | Command (in `ci()`) | Bound |
|------|------|---------------------|-------|
| build | compile every test binary (setup, not a tier) | `cargo test --workspace --locked --no-run` | not timed against §15 |
| 1 | every test that is not `#[ignore]`: the unit tests and a representative real-program check of each kind | `cargo test --workspace --locked`, under the hang guard `timeout 300` | its work limits (below); under 60 s is §15's, for information |
| 2 | the heavy real-program checks: the tests named `tier2_*`, each `#[ignore = "tier2"]` | the `--ignored tier2_` line, under the hang guard `timeout 900` | its work limits (below); under 3 minutes is §15's, for information |
| opt-in | the tests that need an external tool that is not a declared CI tool, or that are past every bound | none: run them by hand with `--ignored` | none |

- A Tier 2 test is marked by its name: the `tier2_` prefix, which is the
  filter of the Tier 2 line of `ci()`. Its `#[ignore = "tier2"]` keeps it
  out of Tier 1.
- The opt-in set is declared once, by ignore reason, in `OPT_IN` of
  [crates/recant-cli/tests/cli/tiers.rs](../../crates/recant-cli/tests/cli/tiers.rs).
  The solver certificate suite (`needs Z3`) is in it until #160 makes it a
  Tier 3 step. Its command, stated here only:

      cargo test -p recant-smt --test certs -- --ignored --skip opt_in_ --skip audit_ --skip tier2_

  The `opt_in_` tests run the undecided claims, under the hang guard, and
  gcd_euclid's near miss refuted by its whole fallback (about 3 minutes
  cold on one solver thread, #243); the
  `audit_` test, the whole-compile costing audit, reached the 16 GB ulimit
  inside the suite (#194); the `tier2_` tests of `certs` are Tier 2's, and
  `ci()` runs them on every ship, so the suite does not run them again
  (#228). The audit run of its
  certificate cache (`audit:`, the recant-smt README, The cache) is in it
  too, as its own test binary, so the solver suite never runs it; and so
  is the cross-check of the structural backend check (#170,
  `--test backend_audit`): the whole-function backend certificates.
- That file's Tier 1 test reads every crate's sources and the Tier 1 and
  Tier 2 lines of `ci()`. It fails when an ignored test is in neither Tier 2
  nor the opt-in set, when a `tier2_` test is not ignored as Tier 2, when
  the Tier 2 `timeout` is not its hang guard (`HANG_GUARD_SECS`), or when
  the Tier 1 `timeout` is not its hang guard (`TIER1_HANG_GUARD_SECS`). It
  prints the Tier 2 set.
- **Wall time is not the gate (#170, #173).** A wall-clock bound fails on a
  slow or loaded host and passes on a fast one. Each `timeout` is a hang
  guard (Tier 1 300 s, Tier 2 900 s: §15's 5 times each tier's target),
  never the tier's bound; the solver's limits are Z3's
  deterministic `rlimit` (the recant-smt README, The solver), not seconds.
  The tiers are bounded by work instead (next section). PLAYBOOK §15 still
  states the tiers in seconds: an owner item on #1.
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
  budget with `let _budget = recant_meter::budget!();` as the first line
  of its body. The budgets are stated once, in `BUDGETS` of
  [budgets.rs](../../crates/recant-meter/src/budgets.rs), whose docs give
  which Tier 1 tests are heavy, the calibration and when a test fails
  (past its budget, or under half of it). Each test has its own account, so tests
  that run in parallel do not mix their counts; a thread it spawns charges
  it through `recant_meter::carry`, and a value shared between tests
  (`recant_meter::Once`) charges its building to each test that reads it.
- **Tier limits.** Each tier's limit, per unit, is stated once, in
  `TIER_LIMITS` of the same file. The Tier 1 check
  [budgets.rs](../../crates/recant-cli/tests/cli/budgets.rs) sums the
  budgets of each tier (a test's tier is read from its ignore reason, as
  above) and fails when a sum passes its tier's limit, when a Tier 2 test
  has no budget or no positive unit value, or when a thread spawn without `carry` or a `OnceLock`
  lets work escape its test's account.
- **Not metered.** Work in another process other than `recant`: rustc, Z3,
  and GNU gzip (but for the bytes piped to it). The `recant` binary of a
  budgeted CLI test is metered through the test helper (`Child`, plus
  the child's own work forwarded through `RECANT_METER_OUT`); the other
  CLI binaries (`recant-energy-lock`) are not in a budgeted test today.
  Z3 runs in no Tier 1 or Tier 2 test; its work is bounded by its
  `rlimit` in the opt-in solver suite. Tier 1 tests that are not heavy
  have no budget.
- **Tier 1 growth rule (#526).** Any new Tier 1 test that takes more than
  2.5 reference seconds needs a `recant_meter` budget (in
  [budgets.rs](../../crates/recant-meter/src/budgets.rs)) and a stated
  reason in its PR to stay in Tier 1 rather than moving to `tier2_` with
  a cheaper Tier 1 representative. Because host speed varies by 2x to 3x
  across days, turn a local wall measurement into CI-10318 reference
  seconds using `f = size_today / 26.17` (today's `recant-backend --test
  size` on the base commit divided by CI job 10318's 26.17 s in the same
  hour) or per-binary scaling against CI job 10318 (`tier1-20261114T183153Z`
  = 293.36 s sum / 297 s wall; `tier2-20261114T183651Z` = 206.61 s).
- **Reference seconds and wall time, for information only** (2026-11-16,
  host msigaming-wsl, `--test-threads=6`, after the build step). Reference
  seconds normalize local wall time on msigaming-wsl against CI job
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

A named opt-in tier: the cross-checks of the structural backend and lift
checks (`--test backend_audit`) and the solver tests of #551
(`tests/certs/lift_sim_tops.rs`). They need Z3, and CI hosts are not
required to have it. The cross-check of the two lift certificates ran in
no tier before #551, and a disagreement stayed unseen on main from #202
to #551 (`gcd` and `gaps::shift_in_loop`: `lift-struct` proved,
`lift-sim` refuted; crates/recant-smt/README.md, The loop-top relation's
two gaps).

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
  Tier 2 tests under their work budgets (`recant_meter::budgets`) and
  Tier 2's hang guard; they take 13.6 s and 1.3 s (logan-MS-7C56, 6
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
  for every row (2,526 s). If Z3 were a required tool on every CI host
  (the owner's open choice on #1), a Tier 3 step could run the record run
  of `write` with the cache and compare (21 s on a warm cache, about
  2,526 s on a cold one); a bounded part of `verify` needs each row's
  time or spent rlimit in the lock first (open, #562).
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
- **Its time** (host logan-MS-7C56, 6 threads, `RECANT_CERT_HELPERS=3`,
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

## The opt-in solver suite: its last whole run (#557, #574)

A record of a manual run, not a CI check: no tier runs these tests, and
how they come under CI is open on #557 (the owner's choice, #1).

- **When and where:** 2026-11-16, main `22ba3bf`, host logan-MS-7C56,
  the pinned Z3 and the shared certificate cache, `RECANT_CERT_HELPERS=3`,
  `--test-threads=2`, through `runlog` under a hang guard.
- **What ran:** every `needs Z3` test of `recant-smt`'s `certs` binary
  (the opt-in command above, one module at a time), the 7 `opt_in_` tests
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
  cache of their own, as meant; `gaps::opt_in_gaps_undecided_claims_stay_undecided`
  checks no claim, because its list `UNDECIDED` is empty.

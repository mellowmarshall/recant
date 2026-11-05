# Test tiers

The tiers of PLAYBOOK §15 for recant's tests. The bounds are on the whole
command, as `ci()` in [ship-steps.sh](ship-steps.sh) runs it, not on each
test binary. `ci()` builds every test binary first, so a tier's time is its
tests. §15 names its tiers by kind of check; recant treats the compile as
setup, not as a tier (#171).

| Tier | What | Command (in `ci()`) | Bound |
|------|------|---------------------|-------|
| build | compile every test binary (setup, not a tier) | `cargo test --workspace --locked --no-run` | not timed against §15 |
| 1 | every test that is not `#[ignore]`: the unit tests and a representative real-program check of each kind | `cargo test --workspace --locked` | under 60 s |
| 2 | the heavy real-program checks: the tests named `tier2_*`, each `#[ignore = "tier2"]` | the `--ignored tier2_` line, under the hang guard `timeout 900` | under 3 minutes (PLAYBOOK §15, in seconds; see below) |
| opt-in | the tests that need an external tool that is not a declared CI tool, or that are past every bound | none: run them by hand with `--ignored` | none |

- A Tier 2 test is marked by its name: the `tier2_` prefix, which is the
  filter of the Tier 2 line of `ci()`. Its `#[ignore = "tier2"]` keeps it
  out of Tier 1.
- The opt-in set is declared once, by ignore reason, in `OPT_IN` of
  [crates/recant-cli/tests/cli/tiers.rs](../../crates/recant-cli/tests/cli/tiers.rs).
  The solver certificate suite (`needs Z3`) is in it until #160 makes it a
  Tier 3 step; run it with `--test certs -- --ignored --skip opt_in_`
  (the `opt_in_` tests run the undecided claims, under the hang guard). The audit run of its
  certificate cache (`audit:`, the recant-smt README, The cache) is in it
  too, as its own test binary, so the solver suite never runs it; and so
  is the cross-check of the structural backend check (#170,
  `--test backend_audit`): the whole-function backend certificates.
- That file's Tier 1 test reads every crate's sources and the Tier 2 line
  of `ci()`. It fails when an ignored test is in neither Tier 2 nor the
  opt-in set, when a `tier2_` test is not ignored as Tier 2, or when the
  Tier 2 `timeout` is not the hang guard (`HANG_GUARD_SECS`). It prints the
  Tier 2 set.
- **Wall time is not the gate (#170).** A wall-clock bound fails on a slow
  or loaded host and passes on a fast one. The Tier 2 `timeout` is a hang
  guard (900 s), never the tier's bound; the solver's limits are Z3's
  deterministic `rlimit` (the recant-smt README, The solver), not seconds.
  Declaring each heavy test's deterministic work (solver rlimit, emulator
  steps, query bytes) and checking it against its tier's limit here is
  slice 2b of #160. PLAYBOOK §15 still states the tiers in seconds: an
  owner item.
- To move a test to Tier 2: rename it `tier2_<name>` and add
  `#[ignore = "tier2"]`. Keep a cheaper check of the same kind in Tier 1.

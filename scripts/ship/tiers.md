# Test tiers

The tiers of PLAYBOOK §15 for recant's tests. The bounds are on the whole
command, as `ci()` in [ship-steps.sh](ship-steps.sh) runs it, not on each
test binary.

| Tier | What | Command (in `ci()`) | Bound |
|------|------|---------------------|-------|
| 1 | every test that is not `#[ignore]`: the unit tests and a representative real-program check of each kind | `cargo test --workspace --locked` | under 60 s |
| 2 | the heavy real-program checks: the tests named `tier2_*`, each `#[ignore = "tier2"]` | the `--ignored tier2_` line, under `timeout` | under 3 minutes |
| opt-in | the tests that need an external tool that is not a declared CI tool, or that are past every bound | none: run them by hand with `--ignored` | none |

- A Tier 2 test is marked by its name: the `tier2_` prefix, which is the
  filter of the Tier 2 line of `ci()`. Its `#[ignore = "tier2"]` keeps it
  out of Tier 1.
- The opt-in set is declared once, by ignore reason, in `OPT_IN` of
  [crates/recant-cli/tests/cli/tiers.rs](../../crates/recant-cli/tests/cli/tiers.rs).
  The solver certificate suite (`needs Z3`) is in it until #160 makes it a
  Tier 3 step. Its answers are kept in the certificate cache under the
  tools directory (`recant_smt::cert_cache`), so a second run does not
  solve again. The audit run of that cache (`audit:`) is in it too: its
  own test binary,
  `cargo test -p recant-smt --test audit -- --ignored`, which runs every
  kept decided answer again with no cache. The solver suite never runs
  it (`--test certs`).
- That file's Tier 1 test reads every crate's sources and the Tier 2 line
  of `ci()`. It fails when an ignored test is in neither Tier 2 nor the
  opt-in set, when a `tier2_` test is not ignored as Tier 2, or when the
  Tier 2 `timeout` is past 3 minutes. It prints the Tier 2 set.
- To move a test to Tier 2: rename it `tier2_<name>` and add
  `#[ignore = "tier2"]`. Keep a cheaper check of the same kind in Tier 1.

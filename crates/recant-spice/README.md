# recant-spice: Criterion 3 Gate 2 and Gate 3c records (issues #754, #774)

This file records the result of Criterion 3 Gate 2 (issue #754) and of
Criterion 3 Gate 3c Law (b) `c1536` (issue #774, at the end). The
gate is a `K = 1` `SymTree` block in the coupled slow loop for
1,536 cycles. It does not change a threshold. Issues #23 and #586 stay
open.

## The harness

- `tests/spice/bank_slow_block_symtree_g2.rs`: `gate2_precheck` reads
  stores only (no ngspice). `gate2_run` is the coupled run and the
  pre-registered decision rule (`verdict`).
- `Ctx::symtree` builds the block's cells as shared trees
  (`Ctx::apply_cells`). Every block chain takes its cells from the
  context.
- `Ctx::check_logic` checks the block's logic in each segment
  (`lal2_chain_logic`, `bank_slow_block_logic`). The store key tag is
  `cosim v2 logic` in place of `cosim v1`.
- `bank_phases::rails_with` sets the replicas (here the pre-registered
  `R = 1,539`).

The frozen `GUARDED_070`, `lal2_chain_run.rs` and the Criterion 3
thresholds do not change.

## Pre-registered outcome: CONTINGENCY B HALT

`CONTINGENCY B HALT` is the rule's fall-through outcome: neither PASS
nor Contingency A held. The run had `0` derived-margin exits and no
oscillation. It halted on the `4/8` hold by cycle `1,023` and on
`eta_Each` below `0.975`.

The run: reference x86_64 host, `9.54 h`, peak RSS `1.917 GiB`, `96` segments
(`1,536` cycles), `K = 1` `SymTree`, `R = 1,539`, `Fblk = 1538`,
`20.000000 pF` exact on all 8 rails.

What passed:

- Logic: `96/96` segments `functional()`. Worst used `0.570 <= 1.0`.
  Start `1.23e-2 <= 0.03`.
- Margins: `0` derived-margin exits on all `8` rails over all `1,536`
  cycles. Worst band per 256-cycle window: `0.758, 0.889, 0.857,
  0.723, 0.812, 0.733 %`.
- Integrity: `Sigma res / Sigma del = 5.55e-5`. `.ic` jump
  `3.69e-12 V`. Passive seam `1.83x`.

Shortfall 1, hold: `4/8` rails held by cycle `1,023` (`5/8` by
`1,535`). `held = [511, 1535, None, 735, None, None, 927, 511]`.

Shortfall 2, net eta under `Drivers::Each`:

| Driver / controller | eta (slice / bank) |
|---|---|
| `Each`, open | `0.97210 / 0.98564` |
| `Each`, loops (low) | `0.97481 / 0.98835` (`-0.00019` below `0.975`) |
| `Each`, loops (high) | `0.97150 / 0.98504` |
| `TakeBack`, open | `0.97495 / 0.98593` |
| `Shared`, open | `0.98351 / 0.98849` |
| `Plain` (`Shared`, open) | `0.98341 / 0.98845` |
| `Plain` (`Each`, loops low) | `0.97722 / 0.98894` |
| `Plain` (`Each`, loops high) | `0.97391 / 0.98563` |

`Shared` beats `Plain` (`Shared`, open). The #142 `loss_per_op`
(`Each`, high loop) is `0.3833 / 0.2601 fJ` against `Plain`
`0.4242 / 0.3001 fJ`. At equal `E_CMOS`, `G` is `1.107x / 1.154x`
`Plain`.

## Root cause (zero-SPICE forensics)

### Hold shortfall: the `dc` channel only (Signature I)

- Remove the `dc` channel and `7/8` rails latch at cycle `511`, `phi3`
  at `735`.
- The apparent rail conductance `G_dc = Delta I_dc / Delta dV0` is
  `0.32-1.57 mS` across `phi1..phi6` and `~0` on `phi0` and `phi7`.
  A linear fit `g_gate * N_g` with `g_gate = 0.1772 mS/gate` and
  `N_g = [0, 2, 5, 7, 6, 4, 1, 0]` gives `0.18-1.24 mS` on
  `phi1..phi6` (`0.35-1.24 mS` on `phi1..phi5`; `R^2 = 0.879`).
  The analytical OLS fits are logged on issue #754.
- `Drive::locked` came from Gate 1 (`ramp/40` PWL, `v_even = 0`). This
  leaves `I_mis[p] = +0.138 uA - 0.719 * G_dc[p] * Re(v2[p])`
  (`R^2 = 0.982`). The terms are a `+0.216 mV` common-mode `ramp/40`
  step bias and a `-0.659 * Re(v2)` coupled plateau shift.
- Against `G_dc ~ 1.3 mS`, `delta0 = 4.857 nA` moves `v0` by only
  `3-15 uV` per update. This is `25-125x` weaker than the pure-capacitor
  assumption.

### eta shortfall under `Drivers::Each`

- The coupled run adds no dissipation: `Sigma blk_net = 151.206 fJ`,
  below ideal `190.851 fJ` and `Plain` `159.013 fJ`.
- `Sigma |x_ph|` rises `+385.206 fJ` (`2,857.765` against `Plain`
  `2,472.559 fJ`). This is benign un-rotated 2LAL inter-phase
  shuttling, scaled by the denser replica packing (`R = 1,539` against
  `1,350`).
- Same-phase `K = 2` is rejected: `0.00000` gain on `eta_open`, under
  `0.06 %` on noise.

### Next path

- A 2-way `[0, 4]` phase-rotated `SymTree` with a `T/8192`
  `DC + SIN + v_even` `block-cal`. `GUARDED_070` and `Drivers::Each`
  stay as they are.
- `G_dc`-aware DC loop compensation is tracked separately under #586.

## Gate 3c Law (b) `c1536`: CRITERION 3 PRIMARY PASS (issue #774)

The run is the full 1,536-cycle closed-loop parity-mode run (seed `0`)
of the Law (b) controller (`bank_slow_parity_run`). It uses the
pre-registered Gate 2 rule (`verdict`) without change. No threshold,
`GUARDED_070`, or store key changes.

### The harness

- `tests/spice/bank_slow_parity_1536.rs`: `bank_slow_parity_1536` is
  the opt-in run. It refuses a live segment before cycle `512`
  (`refuse_below = 512`), so the `62` segments of `c0..511` are store
  hits. `128` live 8-cycle segments run `c512..1535`. The run writes
  `cycles-1536.tsv`, `drives-1536.tsv` and `summary-1536.txt`.
- `gate3c_law_b_c1536_recorded_outcome_is_criterion_3_primary_pass`
  (Tier 1) pins the recorded outcome below through `verdict`.
- `s2lal_tran_retry`: on a `Timestep too small` failure, a `uic` run
  that aborts at its initial timepoint widens `tstep` two times
  (`1e-14 -> 5e-14 -> 1e-13`, capped at `tmax`). A mid-run abort halves
  `tmax` one time (`0.5 * tmax`), also after the two widens. The
  policy changes only the transient step controls. The store keys do
  not change. The worst `.ic` jump stays `5.864e-7 V` (under `1e-6 V`).

### Provenance

| Item | Value |
|---|---|
| Host | reference x86_64 host |
| Store | dedicated scratch store (`RECANT_G3_STORE`), seeded from the `c512` run |
| Segments | `190` (`62` cached in `c0..511`, `128` live in `c512..1535`) |
| ngspice wall, `c512..1535` | `33.04 h` (`116.2 s/cycle`), three resumed parts |
| ngspice wall, final part | `7.33 h` (`25` live segments, `132.0 s/cycle`) |
| Peak ngspice RSS | `3.912 GiB` (final part live `1.988 GiB`); test `VmHWM` `0.993 GiB` |
| Exit | `0`; `0` integrity or prefix failures |

### Calibration

| Quantity | Per rail `phi0..phi7` |
|---|---|
| Pass 1 `c_block` fF | `14.441, 15.702, 14.442, 15.702, 14.441, 15.702, 14.441, 15.702` |
| Pass 2 `c_block` fF | `14.438, 15.699, 14.438, 15.699, 14.438, 15.698, 14.438, 15.699` |
| Pass 1/2 `blk_net` fJ | `0.043, 0.055` (alternate rails) |
| Pass 2b `G_fast` mS | `0.5428, 0.6098, 0.5415, 0.6126, 0.5422, 0.6126, 0.5396, 0.6132` |

### Outcome

`GATE 3c LAW (b) c1536 VERDICT`: `CRITERION 3 PRIMARY PASS` on the
LOOP-cadence eta and on the realized `4x`-step eta.

- Hold: `8/8` rails held at cycle `511`. `8/8` by `1,023` and by
  `1,535`. The guarded tail (`window = 16`, `on = 0.375`) blocks no
  channel on any rail.
- Margins: `0` derived-margin exits and `0` cycles out on all `8`
  rails in `c0..511`, `c512..1023`, `c1024..1535` and `c1280..1535`.
  Worst band per 256-cycle window: `0.244, 0.244, 0.212, 0.168, 0.172,
  0.173 %`.
- Plain lock: `8/8` rails within `0.15 mV` mean `dV0` on all `7`
  windows (`128..255`, `256..511`, `512..1023`, `1024..1535`,
  `1280..1535`, `1408..1535`, `1472..1535`).
- Logic: `36/36` units functional in every segment. Worst used
  `0.4272 <= 1.0`. Table, `4` slices and Pass 1/2 logic all true.
- Integrity: `Sigma res / Sigma del = 4.593e-5`. Worst `.ic` jump
  `5.864e-7 V`. Worst judged passive seam `2.66x <= 3.0x`. Worst
  non-window seam `2.92x` at `c72` (a FinBallast onset). `0` failures.
- Prefix: `c0..255` `step2_go` is GO.

| eta (high loop, slice / bank) | Value | Gate 2/3 bar `0.975 / 0.986` | Step 1 bar `0.978 / 0.9865` |
|---|---|---|---|
| LOOP (`1,512` updates) | `0.98267 / 0.98791` | pass | pass |
| Realized `4x` step (`1,512 / 1,536`) | `0.98192 / 0.98717` | pass | pass |
| Asymptotic `MC = 8` | `0.98191 / 0.98715` | pass | pass |

Low-loop eta: LOOP `0.98598 / 0.99122`, realized `4x`
`0.98561 / 0.99085`. Total energy `698.50 / 1593.60 pJ` (LOOP cadence
`608.26 / 1413.12 pJ`).

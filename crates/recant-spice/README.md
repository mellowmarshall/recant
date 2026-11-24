# recant-spice: Criterion 3 Gate 2 record (issue #754)

This file records the result of Criterion 3 Gate 2 (issue #754). The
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

The run: MSIGaming, `9.54 h`, peak RSS `1.917 GiB`, `96` segments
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

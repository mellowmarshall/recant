//! What the sustainer sweeps measured (issue #1097): each point's steady
//! window with the driver's efficiency and η on #142's basis, and #142's
//! own assumption beside it.
//!
//! **Driver.** `E_drv_loss = E_supply + E_gate − E_delivered` (the devices'
//! channel loss and the gate drive), `η_drv = E_delivered / (E_supply +
//! E_gate)`.
//!
//! **η** is #142's basis ([`crate::bank_lock_account::Account::eta`]): one
//! minus the clock's loss per cycle over `C_T V²`, `C_T = C₀ + C_L`; the
//! clock's loss is the motional loss and the driver's (`η_wall`), the data
//! load's `R_L` loss the logic's own. `η_all` adds the load's loss too.
//! #142 takes the driver's loss as `(1/η_drv − 1)` times the energy the
//! sustainer puts in, with `η_drv` 0.5–0.8 [I] ([`SUSTAINER`]'s
//! `drive_eff`); [`eta_142`] is that on a measured window.

use crate::bank_lock::SUSTAINER;
use crate::bank_sustainer::{SusBench, Topology};
use crate::bank_sustainer_trace::Window;

/// One live point.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// The driver.
    pub topology: Topology,
    /// Fins per device (0: the ideal sustainer).
    pub nfin: u32,
    /// The drift, ppm.
    pub ppm: f64,
    /// ngspice's steady window.
    pub live: Window,
    /// `C_T V²`, J.
    pub ct_v2: f64,
}

impl Point {
    /// The point of bench `s` and its window `live`.
    pub fn of(s: &SusBench, live: Window) -> Point {
        Point {
            topology: s.topology,
            nfin: if s.topology == Topology::Ideal {
                0
            } else {
                s.nfin()
            },
            ppm: s.ppm,
            live,
            ct_v2: s.bank.ct_v2(),
        }
    }

    /// `E_supply + E_gate`, J.
    pub fn drawn(&self) -> f64 {
        self.live.supply + self.live.gate
    }

    /// `E_drv_loss`, J.
    pub fn drv_loss(&self) -> f64 {
        self.drawn() - self.live.delivered
    }

    /// The devices' channel loss `E_supply − E_delivered`, J.
    pub fn channel(&self) -> f64 {
        self.live.supply - self.live.delivered
    }

    /// `η_drv`.
    pub fn eta_drv(&self) -> f64 {
        self.live.delivered / self.drawn()
    }

    /// `η_wall`: 1 − (motional + driver loss) / `C_T V²` (#142's basis).
    pub fn eta_wall(&self) -> f64 {
        1.0 - (self.live.bank + self.drv_loss()) / self.ct_v2
    }

    /// `η_all`: [`Point::eta_wall`] with the data load's loss too.
    pub fn eta_all(&self) -> f64 {
        1.0 - (self.live.bank + self.drv_loss() + self.live.load) / self.ct_v2
    }

    /// The point's markdown table row ([`HEADER`]).
    pub fn row(&self) -> String {
        let l = &self.live;
        let fj = 1e15;
        format!(
            "| {} | {} | {:+.0} | {:.3} | {:.3} | {:.4} | {:.3} | {:.3} | {:.3} | {:.4} | {:.3} | {:.3} | {:.4} | {:.5} | {:.5} | {:.5} | {:.1e} | {:.1e} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {:.4} | {:+.2} | {:.2} | {:.2} |",
            self.topology.name(),
            self.nfin,
            self.ppm,
            l.supply * fj,
            l.gate * fj,
            l.gate_net * fj,
            l.delivered * fj,
            l.bank * fj,
            l.load * fj,
            l.stored_change * fj,
            self.channel() * fj,
            self.drv_loss() * fj,
            self.eta_drv(),
            self.eta_wall(),
            self.eta_all(),
            1.0 - l.bank / self.ct_v2,
            l.residual,
            l.convergence,
            l.rail_vs_target * 1e3,
            l.rail_vs_trapezoid * 1e3,
            l.ripple * 1e3,
            l.sag * 1e3,
            l.i_rms * 1e6,
            l.v1_ratio,
            l.v1_phase,
            l.i_peak * 1e6,
            l.delivered / self.ct_v2 * 1e3,
        )
    }
}

/// The header of [`Point::row`]'s table.
pub const HEADER: &str = "| driver | nfin | Δf/f (ppm) | E_supply (fJ) | E_gate (fJ) | gate net (fJ) | E_delivered (fJ) | E_bank (fJ) | E_load (fJ) | ΔE_stored/cycle (fJ) | E_supply−E_del (fJ) | E_drv_loss (fJ) | η_drv | η_wall (#142) | η_all | η_bank | residual | convergence | rail−target RMS (mV) | rail−trapezoid RMS (mV) | flat-top p-p (mV) | flat sag (mV) | I_rms (µA) | V₁/T₁ | ∠V₁/T₁ (°) | I_peak sampled (µA) | E_del/C_T V² (‰) |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|";

/// #142's η on the window of `p` at driver efficiency `eff`: the driver's
/// loss `(1/eff − 1) E_delivered`.
pub fn eta_142(p: &Point, eff: f64) -> f64 {
    1.0 - (p.live.bank + (1.0 / eff - 1.0) * p.live.delivered) / p.ct_v2
}

/// #142's driver efficiency range [I].
pub fn eff_142() -> (f64, f64) {
    SUSTAINER.drive_eff
}

/// The markdown table of `rows`.
pub fn table(rows: &[Point]) -> String {
    let mut s = format!("{HEADER}\n");
    for r in rows {
        s.push_str(&r.row());
        s.push('\n');
    }
    s
}

#![doc = "Built-in analytical first-order R4LAL-2W slow-ramp characterizer (`[I] ANALYTICAL_ESTIMATE`)."]

use crate::asta_char::{
    AdiabaticCharacterizer, CellCharTable, ProcessCorner, SlowRampSample, TechNode,
};
use crate::r4lal::R4lalCellKind;

#[doc = "Built-in analytical first-order R4LAL-2W cell estimator (honestly tagged `[I] ANALYTICAL_ESTIMATE`)."]
#[derive(Clone, Copy, Debug, Default)]
pub struct AnalyticalCharacterizer;

impl AnalyticalCharacterizer {
    fn node_params(node: TechNode) -> (f64, f64, f64, f64, f64, f64) {
        match node {
            TechNode::Gf180Mcu5Lm9k => (1.9, 250.0e-9, 3_200.0, 2.2e-15, 1.5e-11, 2.0e-9),
            TechNode::Gf22Fdx => (0.80, 5.0e-9, 4_800.0, 0.35e-15, 2.2e-10, 60.0e-12),
            TechNode::Asap7 => (0.70, 0.25e-9, 5_600.0, 0.14e-15, 8.5e-10, 8.0e-12),
        }
    }

    fn corner_scales(corner: ProcessCorner) -> (f64, f64, f64) {
        match corner {
            ProcessCorner::Tt => (1.00, 1.00, 1.00),
            ProcessCorner::Ss => (1.38, 1.04, 0.25),
            ProcessCorner::Ff => (0.74, 0.96, 4.00),
        }
    }
}

impl AdiabaticCharacterizer for AnalyticalCharacterizer {
    fn characterize(
        &self,
        node: TechNode,
        kind: R4lalCellKind,
        corner: ProcessCorner,
    ) -> Result<CellCharTable, String> {
        let (v_nom, t_ramp_nom, r_base, c_per_fet, leak_27c_per_fet, t_sh_base) =
            Self::node_params(node);
        let (r_mult, c_mult, leak_corner_mult) = Self::corner_scales(corner);
        let vth = node.vth_eff_v();
        let fets = kind.transistor_count() as f64;
        let stack_factor = match kind {
            R4lalCellKind::Buf | R4lalCellKind::Inv | R4lalCellKind::Swap => 1.00,
            R4lalCellKind::Cnot | R4lalCellKind::Fredkin | R4lalCellKind::Mux => 1.25,
            R4lalCellKind::Toffoli | R4lalCellKind::CuccaroMaj | R4lalCellKind::CuccaroUma => 1.55,
        };
        let asym_frac = match kind {
            R4lalCellKind::Buf | R4lalCellKind::Inv | R4lalCellKind::Swap => 0.0,
            R4lalCellKind::Cnot | R4lalCellKind::Fredkin | R4lalCellKind::Mux => 0.004,
            R4lalCellKind::Toffoli | R4lalCellKind::CuccaroMaj | R4lalCellKind::CuccaroUma => 0.006,
        };

        let mut samples = Vec::with_capacity(18);
        for v_scale in [0.92, 1.0, 1.08] {
            let vdd_v = v_nom * v_scale;
            let ov_scale = (v_nom - vth) / (vdd_v - vth);
            for temp_c in [-40.0_f64, 27.0, 125.0] {
                let t_mob = (1.0 + 0.0025 * (temp_c - 27.0)).max(0.5);
                let t_leak = ((temp_c - 27.0) / 35.0).exp();
                for r_scale in [0.5, 1.0] {
                    let t_ramp_s = t_ramp_nom * r_scale;
                    let r_on_ohm = r_base * stack_factor * r_mult * ov_scale * t_mob;
                    let c_nom = fets * c_per_fet * c_mult;
                    let c_eff_data0_f = c_nom * (1.0 - 0.5 * asym_frac);
                    let c_eff_data1_f = c_nom * (1.0 + 0.5 * asym_frac);
                    let leakage_w =
                        fets * leak_27c_per_fet * leak_corner_mult * t_leak * v_scale.powi(2);
                    let e_adiab_j = 2.0 * c_nom * c_nom * r_on_ohm * vdd_v * vdd_v / t_ramp_s;
                    let e_nonadiab_j = 0.05 * c_nom * vth * vth;
                    samples.push(SlowRampSample {
                        vdd_v,
                        temp_c,
                        t_ramp_s,
                        r_on_ohm,
                        c_eff_data0_f,
                        c_eff_data1_f,
                        leakage_w,
                        e_adiab_j,
                        e_nonadiab_j,
                    });
                }
            }
        }
        Ok(CellCharTable {
            node,
            kind,
            corner,
            t_setup_s: t_sh_base * stack_factor * r_mult,
            t_hold_s: t_sh_base * 0.75 * r_mult,
            samples,
        })
    }
}

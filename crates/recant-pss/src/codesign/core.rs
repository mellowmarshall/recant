use super::CoilSource;
use crate::{
    Circuit, Result, circuit,
    corners::{Bank, CORNERS},
    discover, parity, search, shooting,
    sizing::BASE,
};
use recant_lab::RetryScreen;
use serde_json::Value;
use std::path::Path;

pub(super) const STEPS: usize = 576;
pub(super) const PHASE_LIMIT_DEG: f64 = 5.;

#[doc = "Existing 2-word 140-MOS static GF180 Q2 Fredkin control (6 flip-flops) at 1.9 V."]
#[doc = "Each row gives TT, SS, FF in fJ per clock. ngspice 45.2 integrated signed VDD and"]
#[doc = "clock work over nine clocks (18 Fredkin operations) with 5 fF loads, 0.2% period"]
#[doc = "edges and 54 checked output samples. Reported core_tank_advantage_x / system_advantage_x"]
#[doc = "compares this control against core plus resonant tank losses only, excluding oscillator"]
#[doc = "driver and clock-tree distribution."]
const CMOS: [(f64, [f64; 3]); 4] = [
    (1e6, [873.754046, 842.884056, 983.211043]),
    (10e6, [872.885611, 846.929411, 938.448922]),
    (50e6, [875.593711, 849.645044, 939.046544]),
    (100e6, [875.053744, 849.549778, 937.370578]),
];

pub(super) fn reference(hz: f64) -> Result<([f64; 3], bool)> {
    if let Some((_, values)) = CMOS.iter().find(|(f, _)| *f == hz) {
        return Ok((*values, false));
    }
    for &[(lo, a), (hi, b)] in CMOS.array_windows::<2>() {
        if lo < hz && hz < hi {
            let fraction = (hz.recip() - lo.recip()) / (hi.recip() - lo.recip());
            return Ok((
                std::array::from_fn(|i| a[i] + fraction * (b[i] - a[i])),
                true,
            ));
        }
    }
    Err("frequency outside the 1 to 100 MHz GF180 CMOS reference range".into())
}

pub(super) struct Core {
    pub name: &'static str,
    pub temp_c: i32,
    pub bits: usize,
    pub rail_deviation_v: f64,
    pub phase_err_deg: f64,
    pub c_clk_f: [f64; 4],
    pub e_core_fj: f64,
    pub e_tree_fj: f64,
    pub cmos_ref_fj: f64,
    pub tellegen_pct: f64,
}

fn codesign_params(cell: &Circuit, source: Option<&CoilSource>) -> Value {
    let mut params = BASE.json();
    params["pdk"] = "gf180".into();
    params["circuit"] = "fredkin".into();
    params["vdd_v"] = cell.vdd.into();
    params["f_clk_hz"] = cell.hz.into();
    params["f_hz"] = cell.hz.into();
    if let Some(src) = source {
        let (family, plane) = src.screen_labels();
        params["family"] = family.into();
        params["plane"] = plane.into();
    }
    params
}

fn any_corner_blocked(lab: &RetryScreen, mut params: Value) -> Result<bool> {
    for corner in CORNERS {
        params["corner"] = corner.name.into();
        params["temp_c"] = corner.temp.into();
        if lab
            .blocked(&params)
            .map_err(|e| format!("lab screening failed: {e:#}"))?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn screen(
    root: &Path,
    hz: f64,
    lab_root: Option<&Path>,
) -> Result<(Circuit, Option<RetryScreen>)> {
    reference(hz)?;
    let mut cell = BASE.circuit(&circuit::fredkin(&[5], false))?;
    cell.hz = hz;
    let db = lab_root.map(|path| path.join("lab.db"));
    let lab = search::retry_screen(db.as_deref(), root)?;
    if let Some(lab) = &lab
        && (search::blocked(lab, BASE, "fredkin", &cell)?
            || any_corner_blocked(lab, codesign_params(&cell, None))?)
    {
        return Err("lab screening blocked baseline".into());
    }
    Ok((cell, lab))
}

pub(super) fn point_blocked(
    lab: Option<&RetryScreen>,
    cell: &Circuit,
    source: &CoilSource,
) -> Result<bool> {
    let Some(lab) = lab else {
        return Ok(false);
    };
    any_corner_blocked(lab, codesign_params(cell, Some(source)))
}

#[doc = "Refer the settled rail capacitances to the tank side of each real tree resistor."]
#[doc = "A resistor draws no reactive power, so C_port |Vp|² = C_rail |Vs|²."]
fn port_loads(c: &Circuit, orbit: &shooting::Orbit) -> Result<[f64; 4]> {
    let mut loads = parity::loads(c, orbit);
    let power = |node| {
        let (x, y) = parity::fundamental(&orbit.trace, node, c.orbit);
        x * x + y * y
    };
    for (k, load) in loads.iter_mut().enumerate() {
        *load *= power(12 + k) / power(4 + k);
        if !super::positive(*load) {
            return Err("invalid reactive clock load".into());
        }
    }
    Ok(loads)
}

pub(super) fn solve(root: &Path, c: &mut Circuit) -> Result<Vec<Core>> {
    let (control, _) = reference(c.hz)?;
    let bank = Bank::cached(root, c, 48)?;
    let mut cores = Vec::new();
    for (i, corner) in CORNERS.into_iter().enumerate() {
        let context = |e: String| format!("{}: {e}", corner.name);
        let orbit = shooting::solve(c, &bank.tables[i], STEPS).map_err(context)?;
        let rail = discover::margin(c, &orbit.trace).map_err(context)?;
        if !(0.0..=PHASE_LIMIT_DEG).contains(&orbit.quad_phase_err_deg) {
            return Err(context("quadrature error exceeds 5 degrees".into()));
        }
        let e_core_fj = orbit.ledger.core * 1e15;
        let e_tree_fj = orbit.ledger.tree * 1e15;
        if !super::positive(e_core_fj) || !e_tree_fj.is_finite() || e_tree_fj < 0. {
            return Err(context("invalid core or tree work".into()));
        }
        cores.push(Core {
            name: corner.name,
            temp_c: corner.temp,
            bits: c.bits.len() * c.orbit,
            rail_deviation_v: rail,
            phase_err_deg: orbit.quad_phase_err_deg,
            c_clk_f: port_loads(c, &orbit).map_err(context)?,
            e_core_fj,
            e_tree_fj,
            cmos_ref_fj: control[i],
            tellegen_pct: orbit.ledger.tellegen(),
        });
    }
    Ok(cores)
}

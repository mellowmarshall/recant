//! Compare simulated delays and leakage of a cell with its Liberty data.

use crate::deck::{self, Conditions, Dut, Tools};
use crate::liberty::{self, Cell};
use crate::ngspice;

/// The compared quantities, in the order of [`Point::sim`] and [`Point::lib`].
pub const QUANTITIES: [&str; 4] = [
    "cell_fall",
    "fall_transition",
    "cell_rise",
    "rise_transition",
];

/// One Liberty table point, simulated.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// Input transition, ps.
    pub slew_ps: f64,
    /// Output load, fF.
    pub load_ff: f64,
    /// Simulated values in [`QUANTITIES`] order, ps.
    pub sim: [f64; 4],
    /// Liberty values in [`QUANTITIES`] order, ps.
    pub lib: [f64; 4],
}

impl Point {
    /// Relative errors `(sim - lib) / lib`, in percent.
    pub fn errors(&self) -> [f64; 4] {
        std::array::from_fn(|k| 100.0 * (self.sim[k] - self.lib[k]) / self.lib[k])
    }
}

/// Error statistics of one quantity over a set of points, in percent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stats {
    /// Number of points.
    pub n: usize,
    /// Mean signed error.
    pub mean: f64,
    /// Mean absolute error.
    pub mean_abs: f64,
    /// Largest absolute error.
    pub max_abs: f64,
    /// Largest absolute error among the points whose difference exceeds
    /// [`FLOOR_PS`] (a relative error means little for a delay near zero,
    /// such as a slow input into a light load).
    pub max_abs_over_floor: f64,
}

/// Differences up to this size (ps) are not counted in
/// [`Stats::max_abs_over_floor`].
pub const FLOOR_PS: f64 = 1.0;

/// Statistics of quantity `k` (an index into [`QUANTITIES`]).
pub fn stats(points: &[Point], k: usize) -> Stats {
    let e: Vec<f64> = points.iter().map(|p| p.errors()[k]).collect();
    let n = e.len();
    Stats {
        n,
        mean: e.iter().sum::<f64>() / n as f64,
        mean_abs: e.iter().map(|x| x.abs()).sum::<f64>() / n as f64,
        max_abs: e.iter().fold(0.0, |m, x| m.max(x.abs())),
        max_abs_over_floor: points
            .iter()
            .filter(|p| (p.sim[k] - p.lib[k]).abs() > FLOOR_PS)
            .map(|p| p.errors()[k].abs())
            .fold(0.0, f64::max),
    }
}

/// The library's measurement conditions: supply, temperature and the delay
/// and slew thresholds. Fails unless the library uses ps, fF and pW, one
/// delay threshold for every edge, the same slew thresholds for rise and
/// fall, and `slew_derate_from_library : 1`.
pub fn conditions(lib: &str) -> Result<Conditions, String> {
    let units = [("time_unit", "1ps"), ("leakage_power_unit", "1pW")];
    for (name, want) in units {
        if liberty::attribute(lib, name) != Some(want) {
            return Err(format!("library {name} is not {want}"));
        }
    }
    if !lib.contains("capacitive_load_unit (1,ff)") {
        return Err("library capacitive_load_unit is not 1 fF".into());
    }
    let num = |name: &str| -> Result<f64, String> {
        liberty::attribute(lib, name)
            .and_then(|v| v.parse::<f64>().ok())
            .ok_or(format!("library has no {name}"))
    };
    if num("slew_derate_from_library")? != 1.0 {
        return Err("library slew_derate_from_library is not 1".into());
    }
    let same = |names: &[&str]| -> Result<f64, String> {
        let first = num(names[0])?;
        for n in &names[1..] {
            if num(n)? != first {
                return Err(format!("library {n} differs from {}", names[0]));
            }
        }
        Ok(first / 100.0)
    };
    Ok(Conditions {
        vdd: num("nom_voltage")?,
        temp: num("nom_temperature")?,
        delay: same(&[
            "input_threshold_pct_rise",
            "input_threshold_pct_fall",
            "output_threshold_pct_rise",
            "output_threshold_pct_fall",
        ])?,
        slew_lo: same(&[
            "slew_lower_threshold_pct_rise",
            "slew_lower_threshold_pct_fall",
        ])?,
        slew_hi: same(&[
            "slew_upper_threshold_pct_rise",
            "slew_upper_threshold_pct_fall",
        ])?,
    })
}

/// The input edge of row `i` of a driver waveform: `(time, fraction)` points.
fn edge(w: &liberty::Waveform, i: usize) -> deck::Edge {
    w.values[i]
        .iter()
        .copied()
        .zip(w.index_2.iter().copied())
        .collect()
}

/// Simulate table point `(i, j)` of `cell` (input transition `index_1[i]`,
/// load `index_2[j]`), driving the input with the library's driver
/// waveforms `rise` and `fall` (row `i`, which belongs to the same input
/// transition). Fails if a measurement is missing or the output is not at
/// the expected rail before each input edge and at the end.
pub fn delay_point(
    tools: &Tools,
    dut: &Dut,
    c: &Conditions,
    cell: &Cell,
    (rise, fall): (&liberty::Waveform, &liberty::Waveform),
    i: usize,
    j: usize,
) -> Result<Point, String> {
    let (slew_ps, load_ff) = (cell.cell_rise.index_1[i], cell.cell_rise.index_2[j]);
    if rise.index_1.get(i) != Some(&slew_ps) || fall.index_1.get(i) != Some(&slew_ps) {
        return Err(format!("driver waveform row {i} is not for {slew_ps} ps"));
    }
    let tables = [
        &cell.cell_fall,
        &cell.fall_transition,
        &cell.cell_rise,
        &cell.rise_transition,
    ];
    let lib: [f64; 4] = std::array::from_fn(|k| tables[k].values[i][j]);
    // each edge settles for 50 ps plus ten times the largest library value
    let settle = 50.0 + 10.0 * lib.iter().fold(0.0f64, |m, x| m.max(*x));
    let (re, fe) = (edge(rise, i), edge(fall, i));
    let w = deck::Window::new(&re, &fe, settle);
    let out = ngspice::run(
        &tools.ngspice,
        &tools.lib_dir,
        &deck::delay(tools, dut, c, &re, &fe, w, load_ff),
    )
    .map_err(|e| e.to_string())?;
    let v = ngspice::values(&out);
    let at = format!("({slew_ps} ps, {load_ff} fF)");
    let get = |name: &str| {
        v.get(name)
            .copied()
            .ok_or(format!("no {name} at {at}:\n{out}"))
    };
    for (name, want) in [("vy_start", c.vdd), ("vy_mid", 0.0), ("vy_end", c.vdd)] {
        let got = get(name)?;
        if (got - want).abs() > 0.05 * c.vdd {
            return Err(format!(
                "output not settled at {at}: {name} = {got} V, expected {want} V"
            ));
        }
    }
    Ok(Point {
        slew_ps,
        load_ff,
        sim: [
            get("tphl")? * 1e12,
            get("tf")? * 1e12,
            get("tplh")? * 1e12,
            get("tr")? * 1e12,
        ],
        lib,
    })
}

/// Simulated and Liberty leakage of an inverting cell, pW.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LeakageCompare {
    /// Simulated, input low.
    pub sim_in_low: f64,
    /// Simulated, input high.
    pub sim_in_high: f64,
    /// Liberty, input low (`when : "(!A * Y)"`).
    pub lib_in_low: f64,
    /// Liberty, input high (`when : "(A * !Y)"`).
    pub lib_in_high: f64,
}

/// Simulate the leakage of an inverting cell with input `A` and output `Y`,
/// as the power drawn from the VDD supply (the input source's gate current
/// is not counted, as Liberty's `related_pg_pin : VDD` group does not), and
/// read the matching Liberty values. Fails if an operating point does not
/// have the output at the expected rail (within 5% of the supply) or draws
/// no power.
pub fn leakage(
    tools: &Tools,
    dut: &Dut,
    c: &Conditions,
    cell: &Cell,
) -> Result<LeakageCompare, String> {
    let sim = |input_high: bool| -> Result<f64, String> {
        let out = ngspice::run(
            &tools.ngspice,
            &tools.lib_dir,
            &deck::leakage(tools, dut, c, input_high),
        )
        .map_err(|e| e.to_string())?;
        let v = ngspice::values(&out);
        let (p, vy) = match (v.get("p_supply"), v.get("v_out")) {
            (Some(p), Some(vy)) => (*p, *vy),
            _ => return Err(format!("no leakage results:\n{out}")),
        };
        let want = if input_high { 0.0 } else { c.vdd };
        if (vy - want).abs() > 0.05 * c.vdd || p <= 0.0 {
            return Err(format!(
                "operating point failed: v(y) = {vy} V (expected {want} V), p = {p} W"
            ));
        }
        Ok(p * 1e12)
    };
    let lib = |when: &str| {
        cell.leakage
            .iter()
            .find(|l| l.when.as_deref() == Some(when) && l.pg_pin.as_deref() == Some("VDD"))
            .map(|l| l.value)
            .ok_or(format!("no VDD leakage for {when}"))
    };
    Ok(LeakageCompare {
        sim_in_low: sim(false)?,
        sim_in_high: sim(true)?,
        lib_in_low: lib("(!A * Y)")?,
        lib_in_high: lib("(A * !Y)")?,
    })
}

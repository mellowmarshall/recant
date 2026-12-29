#![doc = "Post-layout cell characterization decks and Engine 1 (`recant.asta_char.v1`) JSON emission."]

use std::collections::BTreeMap;
use std::fmt::Write;

use recant_netlist::asta_char::ProcessCorner;
use recant_netlist::asta_ingest::ENGINE1_CHAR_SCHEMA;
use recant_netlist::optical::{RevCircuit, RevGate};
use recant_netlist::r4lal::R4lalCellKind;
use recant_netlist::r4lal_lower::lower_rev_circuit_r4lal;
use recant_netlist::r4lal_spice::{SpiceDut, emit_r4lal_testbench_for_dut, emit_r4lal_top_subckt};

use crate::r4lal::library::CellLibrary;
use crate::r4lal::post_spice::emit_library;

const VDD_V: f64 = 1.9;
const FREQ_HZ: f64 = 1.0e6;
const ENERGY_RELTOL: f64 = 1e-6;
const CHARGE_RELTOL: f64 = 1e-4;
const SHORT: usize = 2;
const LONG: usize = 6;
const CHAIN: &str = "cell_chain";

#[doc = "Process corner, junction temperature, and GF180MCU model section."]
#[derive(Clone, Copy, Debug)]
pub struct CharCorner {
    #[doc = "Process corner."]
    pub corner: ProcessCorner,
    #[doc = "Junction temperature in degrees Celsius."]
    pub temp_c: f64,
    #[doc = "Section name of the PDK model file."]
    pub section: &'static str,
}

#[doc = "The three signoff corners."]
pub const CORNERS: [CharCorner; 3] = [
    CharCorner {
        corner: ProcessCorner::Tt,
        temp_c: 27.0,
        section: "typical",
    },
    CharCorner {
        corner: ProcessCorner::Ss,
        temp_c: -40.0,
        section: "ss",
    },
    CharCorner {
        corner: ProcessCorner::Ff,
        temp_c: 125.0,
        section: "ff",
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Data {
    Zeros,
    Ones,
    Mixed,
}

#[doc = "One transient run of a chain of identical cells."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CharRun {
    kind: R4lalCellKind,
    length: usize,
    data: Data,
    freq_khz: u32,
}

#[doc = "Measurements of one run: supply energy per clock cycle and ramp lag of the last stage."]
#[derive(Clone, Debug, Default)]
pub struct CycleEnergy {
    #[doc = "Energy delivered by the four clock phases."]
    pub delivered_j: f64,
    #[doc = "Energy not returned to the four clock phases."]
    pub net_j: f64,
    #[doc = "Largest clock-to-output voltage lag on the last ramp, per output, in volts."]
    pub lag_v: Vec<f64>,
}

#[doc = "Every run needed to characterize all cell kinds at one corner."]
pub fn runs() -> Vec<CharRun> {
    let base = (FREQ_HZ * 1e-3) as u32;
    let mut out = Vec::new();
    for kind in R4lalCellKind::ALL {
        for length in [SHORT, LONG] {
            let mut add = |data, freq_khz| {
                out.push(CharRun {
                    kind,
                    length,
                    data,
                    freq_khz,
                });
            };
            add(Data::Zeros, base);
            add(Data::Ones, base);
            for f in [base / 2, base, base * 2] {
                add(Data::Mixed, f);
            }
        }
        out.push(CharRun {
            kind,
            length: (SHORT + LONG) / 2,
            data: Data::Mixed,
            freq_khz: base,
        });
    }
    out
}

fn unit_gates(kind: R4lalCellKind) -> Vec<RevGate> {
    let cnot = |control, target| RevGate::Cnot { control, target };
    let toffoli = |control1, control2, target| RevGate::Toffoli {
        control1,
        control2,
        target,
    };
    match kind {
        R4lalCellKind::Buf | R4lalCellKind::Inv => vec![RevGate::Not { target: 0 }],
        R4lalCellKind::Swap => vec![RevGate::Swap { a: 0, b: 1 }],
        R4lalCellKind::Cnot => vec![cnot(0, 1)],
        R4lalCellKind::Toffoli => vec![toffoli(0, 1, 2)],
        R4lalCellKind::Fredkin => vec![RevGate::Fredkin {
            control: 0,
            a: 1,
            b: 2,
        }],
        R4lalCellKind::CuccaroMaj => vec![cnot(0, 1), cnot(0, 2), toffoli(1, 2, 0)],
        R4lalCellKind::CuccaroUma => vec![toffoli(1, 2, 0), cnot(0, 2), cnot(2, 1)],
        R4lalCellKind::Mux => vec![cnot(1, 2), toffoli(0, 2, 1)],
    }
}

#[doc = "Testbench for one run with extracted cells and ideal connections."]
pub fn deck(
    lib: &CellLibrary,
    run: &CharRun,
    corner: &CharCorner,
    pdk_header: &str,
) -> Result<String, String> {
    let bits = match run.kind {
        R4lalCellKind::Buf => 2,
        k => k.input_arity(),
    };
    let vars = (0..bits).map(|i| format!("v{i}")).collect();
    let gates = unit_gates(run.kind).repeat(run.length);
    let circuit = RevCircuit::from_gates(vars, 1, Vec::new(), 0, gates)?;
    let net = lower_rev_circuit_r4lal(&circuit, CHAIN).map_err(|e| e.to_string())?;
    let used = net.cells.iter().filter(|c| c.kind == run.kind).count();
    if used != run.length {
        return Err(format!("chain holds {used} {} cells", run.kind.cell_name()));
    }
    let seed: Vec<bool> = (0..bits)
        .map(|i| match run.data {
            Data::Zeros => false,
            Data::Ones => true,
            Data::Mixed => i % 2 == 0,
        })
        .collect();
    let text = format!(
        "{}{}",
        emit_library(lib),
        emit_r4lal_top_subckt(&net, CHAIN)
    );
    let dut = SpiceDut {
        name: CHAIN,
        text: &text,
        klu: false,
        temp_c: corner.temp_c,
        reltol: match run.data {
            Data::Mixed => ENERGY_RELTOL,
            Data::Zeros | Data::Ones => CHARGE_RELTOL,
        },
    };
    let freq = f64::from(run.freq_khz) * 1e3;
    let bench = emit_r4lal_testbench_for_dut(&net, &dut, pdk_header, VDD_V, freq, false, &seed)?;
    let (depth, quarter) = (net.terminal_stage(), 0.25 / freq);
    let phase = depth % 4;
    let start = (0.2 + (4 * (depth / 4 + 1) + phase) as f64) * quarter;
    let mut probes = String::new();
    for k in 0..net.outputs.len() {
        let _ = writeln!(
            probes,
            "let lag_{k} = v(p{phase})-v(out_{k}_h)-v(out_{k}_l)\nmeas tran e_lag_{k} max lag_{k} from={start:.6e} to={:.6e}",
            start + quarter
        );
    }
    let (body, tail) = bench
        .rsplit_once("quit\n")
        .ok_or("testbench has no control block end")?;
    Ok(format!("{body}{probes}quit\n{tail}"))
}

#[doc = "Read cycle energy and ramp lag from testbench measurements."]
pub fn cycle_energy(values: &BTreeMap<String, f64>) -> Result<CycleEnergy, String> {
    let sum = |tag: &str| -> Result<f64, String> {
        (0..4)
            .map(|p| {
                let key = format!("e_{tag}_p{p}");
                let v = values.get(&key).copied().filter(|v| v.is_finite());
                v.ok_or_else(|| format!("simulation did not measure {key}"))
            })
            .sum()
    };
    Ok(CycleEnergy {
        delivered_j: sum("del")?,
        net_j: sum("net")?,
        lag_v: (0..)
            .map_while(|k| values.get(&format!("e_lag_{k}")).copied())
            .collect(),
    })
}

fn least_squares(rows: &[[f64; 3]; 3], used: &[usize]) -> Option<[f64; 3]> {
    let n = used.len();
    let mut m = vec![vec![0.0; n + 1]; n];
    for row in rows {
        for (i, &p) in used.iter().enumerate() {
            for (j, &q) in used.iter().enumerate() {
                m[i][j] += row[p] * row[q];
            }
            m[i][n] += row[p];
        }
    }
    for k in 0..n {
        let pivot = m[k].clone();
        if pivot[k].abs() < 1e-12 {
            return None;
        }
        for (_, row) in m.iter_mut().enumerate().filter(|(i, _)| *i != k) {
            let f = row[k] / pivot[k];
            for (a, b) in row.iter_mut().zip(&pivot) {
                *a -= f * b;
            }
        }
    }
    let mut out = [0.0; 3];
    for (i, &p) in used.iter().enumerate() {
        out[p] = m[i][n] / m[i][i];
    }
    Some(out)
}

#[doc = "Fit `E(s) = a s + l / s + f` to energies at half, base, and double frequency with non-negative `[a, l, f]`, minimizing relative error; also returns the worst relative error."]
fn fit_energy(energy: [f64; 3]) -> Result<([f64; 3], f64), String> {
    if energy.iter().any(|e| !e.is_finite() || *e <= 0.0) {
        return Err(format!("non-positive cell energy {energy:?}"));
    }
    let mut rows = [[0.0; 3]; 3];
    for ((row, e), s) in rows.iter_mut().zip(energy).zip([0.5, 1.0, 2.0]) {
        *row = [energy[1] * s / e, energy[1] / s / e, energy[1] / e];
    }
    let mut best: Option<([f64; 3], f64, f64)> = None;
    for mask in 1..8usize {
        let used: Vec<usize> = (0..3).filter(|k| mask >> k & 1 == 1).collect();
        let Some(x) = least_squares(&rows, &used) else {
            continue;
        };
        if x.iter().any(|v| *v < 0.0) {
            continue;
        }
        let miss = rows.map(|r| r.iter().zip(&x).map(|(a, b)| a * b).sum::<f64>() - 1.0);
        let sum = miss.iter().map(|d| d * d).sum::<f64>();
        if best.is_none_or(|b| sum < b.2) {
            let worst = miss.iter().fold(0.0_f64, |w, d| w.max(d.abs()));
            best = Some((x, worst, sum));
        }
    }
    let (x, worst, _) = best.ok_or("no non-negative energy fit")?;
    Ok((x.map(|v| v * energy[1]), worst))
}

struct Cell<'a> {
    energy: &'a BTreeMap<CharRun, CycleEnergy>,
    kind: R4lalCellKind,
}

impl Cell<'_> {
    fn at(&self, length: usize, data: Data, scale: f64) -> Result<CycleEnergy, String> {
        let run = CharRun {
            kind: self.kind,
            length,
            data,
            freq_khz: (FREQ_HZ * 1e-3 * scale) as u32,
        };
        let e = self.energy.get(&run).cloned();
        e.ok_or_else(|| format!("missing characterization run {run:?}"))
    }

    fn per_cell(&self, data: Data, scale: f64) -> Result<CycleEnergy, String> {
        let (a, b) = (self.at(SHORT, data, scale)?, self.at(LONG, data, scale)?);
        let n = (LONG - SHORT) as f64;
        Ok(CycleEnergy {
            delivered_j: (b.delivered_j - a.delivered_j) / n,
            net_j: (b.net_j - a.net_j) / n,
            lag_v: b.lag_v,
        })
    }

    #[doc = "Slowest measured output time constant in seconds."]
    fn tau_s(&self) -> Result<f64, String> {
        let first = usize::from(self.kind == R4lalCellKind::Buf);
        let mut worst = 0.0_f64;
        for data in [Data::Zeros, Data::Ones, Data::Mixed] {
            let lag = self.at(LONG, data, 1.0)?.lag_v;
            worst = lag.iter().skip(first).copied().fold(worst, f64::max);
        }
        if worst > 0.0 {
            Ok(worst / VDD_V * 0.25 / FREQ_HZ)
        } else {
            Err(format!(
                "no ramp lag measured for {}",
                self.kind.cell_name()
            ))
        }
    }

    fn additivity_pct(&self) -> Result<f64, String> {
        let at = |n| self.at(n, Data::Mixed, 1.0).map(|e| e.net_j);
        let (a, m, b) = (at(SHORT)?, at((SHORT + LONG) / 2)?, at(LONG)?);
        Ok(((a + b) / 2.0 - m).abs() / m * 100.0)
    }
}

#[doc = "Reduce one corner's runs to an Engine 1 JSON payload with full-cell energies."]
pub fn engine1_json(
    corner: &CharCorner,
    energy: &BTreeMap<CharRun, CycleEnergy>,
) -> Result<String, String> {
    let mut rows = Vec::new();
    let inv = Cell {
        energy,
        kind: R4lalCellKind::Inv,
    };
    for kind in R4lalCellKind::ALL {
        let cell = Cell { energy, kind };
        let get = |data, scale| -> Result<CycleEnergy, String> {
            let e = cell.per_cell(data, scale)?;
            if kind != R4lalCellKind::Buf {
                return Ok(e);
            }
            let host = inv.per_cell(data, scale)?;
            Ok(CycleEnergy {
                delivered_j: e.delivered_j - host.delivered_j,
                net_j: e.net_j - host.net_j,
                lag_v: e.lag_v,
            })
        };
        let cap = |e: &CycleEnergy| 2.0 * e.delivered_j / (VDD_V * VDD_V);
        let base = get(Data::Mixed, 1.0)?;
        let ([a, leak, floor], miss) = fit_energy([
            get(Data::Mixed, 0.5)?.net_j,
            base.net_j,
            get(Data::Mixed, 2.0)?.net_j,
        ])
        .map_err(|e| format!("{}: {e}", kind.cell_name()))?;
        let fit = 100.0 * miss;
        let c = cap(&base);
        let r_on = cell.tau_s()? / c;
        let mut row = String::new();
        let _ = write!(
            row,
            "    {{\"name\": \"{}\", \"r_on_ohm\": {r_on:.6e}, \"c_eff_f\": {c:.6e}, \"c_eff_data0_f\": {:.6e}, \"c_eff_data1_f\": {:.6e}, \"e_adiab_j\": {a:.6e}, \"e_leak_j\": {leak:.6e}, \"e_nonadiab_j\": {floor:.6e}, \"phase_err_deg\": 0.0, \"spice_ref_err_pct\": {fit:.4}, \"ledger_residual_pct\": {:.4}}}",
            kind.cell_name(),
            cap(&get(Data::Zeros, 1.0)?),
            cap(&get(Data::Ones, 1.0)?),
            cell.additivity_pct()?
        );
        rows.push(row);
    }
    Ok(format!(
        "{{\n  \"schema_version\": \"{ENGINE1_CHAR_SCHEMA}\",\n  \"pdk\": \"gf180mcu_5lm_9k\",\n  \"corner\": \"{}\",\n  \"temp_c\": {},\n  \"vdd_v\": {VDD_V},\n  \"f_clk_hz\": {FREQ_HZ:.1},\n  \"t_ramp_s\": {:.6e},\n  \"waveform\": \"trapezoid\",\n  \"scope\": \"full_cell\",\n  \"cells\": [\n{}\n  ]\n}}\n",
        corner.corner.as_str(),
        corner.temp_c,
        0.25 / FREQ_HZ,
        rows.join(",\n")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn energy_fit_recovers_known_components_and_bounds_others() {
        let model = |a: f64, l: f64, f: f64, s: f64| a * s + f + l / s;
        for (a, l, f) in [(3.0, 0.5, 2.0), (1.0, 0.0, 4.0), (2.0, 1.0, 0.0)] {
            let (got, miss) = fit_energy([0.5, 1.0, 2.0].map(|s| model(a, l, f, s))).unwrap();
            for (g, w) in got.iter().zip([a, l, f]) {
                assert!((g - w).abs() < 1e-9, "{got:?}");
            }
            assert!(miss < 1e-9);
        }
        let (got, miss) = fit_energy([1.0, 1.5, 4.0]).unwrap();
        assert!(got.iter().all(|v| *v >= 0.0) && miss > 0.01);
        assert!(fit_energy([1.0, -1.0, 1.0]).is_err());
    }
}

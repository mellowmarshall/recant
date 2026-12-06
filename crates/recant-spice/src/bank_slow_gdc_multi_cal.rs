use crate::asap7::{self, Flavor};
use crate::bank::{C_REF, Cx, ORDER};
use crate::bank_cosim::{self as bc, Drive, Split};
use crate::bank_cosim_run::design as bank_design;
use crate::bank_even::with_traps;
use crate::bank_g3_pass2b::{reading, stepped};
use crate::bank_slow_block_seg::block_states;
use crate::bank_slow_gdc_bench::LOOP;
use crate::bank_slow_gdc_deck::{
    CAL_STEPS, DI_MEAS, MEAS_CYCLES, MEAS_WINDOW, SYMTREE_SHARE, TRAP_CM, solve_cycle0_tau,
};
use crate::bank_slow_gdc_multi::{MULTI_SEG_BYTES, MultiBench};
use crate::bank_slow_gdc_multi_deck::{PHASES, chain, ideal_source};
use crate::bank_trace::Stage;
use crate::lal2_chain_jobs::wiring;
use crate::lal2_chain_run as cr;
use crate::lal2_prefix as px;
use crate::lal2_wire::Quantile;
use crate::s2lal_sweep::Bench as CellBench;
use crate::s2lal_tran::{Run, steered_threads};

pub(crate) fn inverse(mut a: [[f64; 4]; 4]) -> Result<[[f64; 4]; 4], String> {
    let mut out = std::array::from_fn(|i| std::array::from_fn(|j| if i == j { 1.0 } else { 0.0 }));
    for col in 0..4 {
        let pivot = (col..4)
            .max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))
            .unwrap();
        a.swap(col, pivot);
        out.swap(col, pivot);
        let scale = a[col][col];
        if !scale.is_finite() || scale.abs() < 1e-12 {
            return Err("singular DC response matrix".into());
        }
        for j in 0..4 {
            a[col][j] /= scale;
            out[col][j] /= scale;
        }
        for i in 0..4 {
            if i == col {
                continue;
            }
            let f = a[i][col];
            for j in 0..4 {
                a[i][j] -= f * a[col][j];
                out[i][j] -= f * out[col][j];
            }
        }
    }
    if out.iter().flatten().any(|v| !v.is_finite()) {
        return Err("nonfinite conductance matrix".into());
    }
    Ok(out)
}

impl MultiBench {
    #[doc = "Measure the full live 4x4 response, invert it, then calibrate equilibrium drives."]
    pub fn load() -> Result<Self, String> {
        let cell = CellBench::load(&asap7::tools_dir(), Flavor::Sram)?;
        let version = std::process::Command::new(&cell.tools().ngspice)
            .arg("--version")
            .output()
            .map_err(|e| e.to_string())?;
        if !version.status.success()
            || !String::from_utf8_lossy(&version.stdout)
                .split_whitespace()
                .any(|s| s == "ngspice-45.2")
        {
            return Err("four-rail validation requires ngspice 45.2".into());
        }
        let timing = bc::timing(&px::PICKS[0]);
        let stage = Stage::of_data()?;
        let design = with_traps(&bank_design(0, &stage), TRAP_CM);
        let wr = wiring(Quantile::Median)?;
        let body = cr::deck(&chain(LOOP.m)?, &cell.setup.pair, &timing, Some(&wr));
        let devices: Vec<_> = body
            .lines()
            .filter(|l| l.starts_with('N'))
            .map(|l| l.split_whitespace().collect::<Vec<_>>())
            .collect();
        if devices.len() != 304
            || devices
                .iter()
                .filter(|d| d[5] == cell.setup.pair.nmos.model)
                .count()
                != 184
            || devices
                .iter()
                .filter(|d| d[5] == cell.setup.pair.pmos.model)
                .count()
                != 120
        {
            return Err("four-stage SymTree must have 184 NMOS and 120 PMOS".into());
        }
        let open = cr::deck(&chain(MEAS_CYCLES)?, &cell.setup.pair, &timing, Some(&wr));
        let mut open: String = open
            .lines()
            .filter(|l| {
                !PHASES
                    .iter()
                    .any(|ph| l.starts_with(&format!("Vph{ph} ph{ph} 0 ")))
            })
            .map(|l| format!("{l}\n"))
            .collect();
        for ph in PHASES {
            open.push_str(&ideal_source(&design, &timing, ph));
        }
        let run = Run {
            title: "four-rail open-loop calibration",
            temp: cell.setup.temp,
            vdd: timing.vdd,
            tstop: MEAS_CYCLES as f64 * timing.cycle(),
            tmax: timing.cycle() / CAL_STEPS as f64,
            saved: Some(&[]),
        };
        let cols: Vec<_> = std::iter::once("time".to_string())
            .chain(
                PHASES
                    .into_iter()
                    .flat_map(|ph| [format!("v(ph{ph})"), format!("i(vph{ph})")]),
            )
            .collect();
        let tab = crate::ngspice::sized(MULTI_SEG_BYTES, || {
            steered_threads(cell.tools(), &run, 1, &open, ("", ""), &cols)
        })?
        .0;
        let currents: Vec<_> = PHASES
            .into_iter()
            .map(|ph| {
                bc::block_cycles(&tab, &timing, ph, MEAS_CYCLES)
                    .map(|cs| bc::mean_current(&cs[MEAS_WINDOW.start - 1..MEAS_WINDOW.end - 1]))
            })
            .collect::<Result<_, _>>()?;
        let caps: [f64; 4] =
            std::array::from_fn(|i| (currents[i][1] / design.target(1)).im / design.w(1));
        if caps.iter().any(|c| !c.is_finite() || *c <= 0.0) {
            return Err("invalid four-rail cell capacitance".into());
        }
        let replicas = (SYMTREE_SHARE * C_REF / (caps.iter().sum::<f64>() / 4.0))
            .round()
            .max(1.0) as usize;
        let splits =
            std::array::from_fn(|i| Split::sharing(&design, currents[i][1], stage.tau, replicas));
        let eq = std::array::from_fn(|i| Drive::locked(&design, &splits[i], &currents[i]));
        let blocks = block_states(&body);
        let mut names = Vec::new();
        for (i, ph) in PHASES.into_iter().enumerate() {
            names.push(format!("bk{ph}"));
            for m in 0..design.res.len() {
                names.extend([format!("x{ph}_{m}"), format!("b{ph}_{m}")]);
            }
            if splits[i].rest.c > 0.0 {
                names.push(format!("l{ph}"));
            }
        }
        names.extend(blocks.iter().cloned());
        let mut bench = Self {
            cell,
            timing,
            stage,
            design,
            splits,
            eq,
            g_dc: [[0.0; 4]; 4],
            g_fast: [0.0; 4],
            tau: [0.0; 4],
            block_nodes: blocks.len(),
            body,
            names,
        };
        let mut drives = vec![bench.eq.clone()];
        for j in 0..4 {
            let mut d = bench.eq.clone();
            d[j].dc += DI_MEAS;
            drives.push(d);
        }
        for j in 0..4 {
            let mut d = bench.eq.clone();
            d[j] = stepped(&d[j], DI_MEAS);
            drives.push(d);
        }
        let legs = std::thread::scope(|s| {
            let hs: Vec<_> = drives
                .iter()
                .map(|d| {
                    let b = &bench;
                    s.spawn(recant_meter::carry(move || {
                        b.segment(d, [0.0; 4], (MEAS_CYCLES, 0, CAL_STEPS), None, [0.0; 4])
                    }))
                })
                .collect();
            hs.into_iter()
                .map(|h| h.join().expect("four-rail calibration worker"))
                .collect::<Result<Vec<_>, _>>()
        })?;
        let avg = |v: &[f64]| v[MEAS_WINDOW.clone()].iter().sum::<f64>() / MEAS_WINDOW.len() as f64;
        let means: Vec<[f64; 4]> = legs
            .iter()
            .map(|leg| {
                std::array::from_fn(|i| {
                    avg(&leg.cycles[i].iter().map(|c| c.v[0].re).collect::<Vec<_>>())
                })
            })
            .collect();
        let resistance = std::array::from_fn(|i| {
            std::array::from_fn(|j| (means[j + 1][i] - means[0][i]) / DI_MEAS)
        });
        bench.g_dc = inverse(resistance)?;
        for i in 0..4 {
            let ratio = (legs[i + 1].cycles[i][0].v[0].re - legs[0].cycles[i][0].v[0].re)
                / (means[i + 1][i] - means[0][i]);
            if !(0.0..1.0).contains(&ratio) {
                return Err(format!("invalid cycle-zero response ratio {ratio}"));
            }
            bench.tau[i] = solve_cycle0_tau(ratio);
            let zeros = vec![Cx::default(); ORDER + 1];
            let vl = |leg: usize| {
                avg(&legs[leg].cycles[i]
                    .iter()
                    .map(|c| reading(&bench.design, &c.v, &zeros).v_l())
                    .collect::<Vec<_>>())
            };
            bench.g_fast[i] = DI_MEAS / (vl(i + 5) - vl(0));
            bench.eq[i].dc -= bench.g_dc[i]
                .iter()
                .enumerate()
                .map(|(j, g)| g * (means[0][j] - 0.5 * bench.design.pick.vdd))
                .sum::<f64>();
        }
        Ok(bench)
    }
}

#[cfg(test)]
mod tests {
    use super::inverse;
    use crate::bank_slow_gdc_c4::apply;

    #[test]
    fn inverse_pivots_and_reconstructs_each_basis() {
        let a = [
            [0.0, 2.0, 0.0, 0.0],
            [3.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 4.0, 1.0],
            [1.0, 0.0, 0.0, 5.0],
        ];
        let inv = inverse(a).unwrap();
        for j in 0..4 {
            let v = std::array::from_fn(|i| if i == j { 1.0 } else { 0.0 });
            for (got, want) in apply(&a, apply(&inv, v)).into_iter().zip(v) {
                assert!((got - want).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn inverse_rejects_singular_and_nonfinite_response() {
        assert!(inverse([[1.0; 4]; 4]).is_err());
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut a =
                std::array::from_fn(|i| std::array::from_fn(|j| if i == j { 1.0 } else { 0.0 }));
            a[2][1] = value;
            assert!(inverse(a).is_err());
        }
    }
}

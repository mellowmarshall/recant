use super::args::Args;
use recant_baseline::spatial_crossover::{self as crossover, Breakeven, Config, Fabric, Workload};
use recant_energy::spatial_reliability::aging::{Aging, Mission, age};
use recant_energy::spatial_thermal_yield::PROJECTION;
use recant_engine::spatial_thermal::{self as thermal, Floorplan, Suite, Verdict};
use recant_mir::spatial::LinkKind;
use recant_syntax::render::string;
use std::fmt::Write;

struct Projection<'a> {
    link: LinkKind,
    model: Fabric,
    cases: usize,
    passed: usize,
    peak_c: f64,
    min_q: f64,
    aging: Aging,
    comparisons: Vec<(&'a str, Breakeven)>,
}

fn project<'a>(
    link: LinkKind,
    suite: &Suite,
    mission: Mission,
    workloads: &'a [Workload],
) -> Result<Projection<'a>, String> {
    let mut cases = 0;
    let mut passed = 0;
    let mut peak_c = f64::NEG_INFINITY;
    let mut min_q = f64::INFINITY;
    for row in suite.rows.iter().filter(|r| r.fabric.key() == link.name()) {
        let m = row
            .signoff
            .metrics
            .ok_or("no nominal thermal equilibrium")?;
        if !m.peak_temp_c.is_finite() || !m.min_clock_q.is_finite() {
            return Err("non-finite thermal projection".into());
        }
        cases += 1;
        passed += usize::from(row.signoff.verdict == Verdict::Pass);
        peak_c = peak_c.max(m.peak_temp_c);
        min_q = min_q.min(m.min_clock_q);
    }
    if cases == 0 {
        return Err(format!("no thermal results for {}", link.name()));
    }
    let floor = Floorplan::default().config;
    let aging = age(
        &[(1.0, peak_c + 273.15)],
        mission,
        floor.vdd_v,
        floor.t_ref_c + 273.15,
    )?;
    let model = match link {
        LinkKind::SyncWire => Fabric::Wire,
        LinkKind::HybridBond => Fabric::HybridBond,
        LinkKind::SerDes => Fabric::Interposer,
        LinkKind::OpticalWdm => Fabric::Wdm,
    };
    let config = Config {
        tank_q: min_q,
        ..Config::default()
    };
    let mut comparisons = Vec::new();
    for w in workloads {
        comparisons.push((w.name.as_str(), crossover::solve(w, model, config)?));
    }
    Ok(Projection {
        link,
        model,
        cases,
        passed,
        peak_c,
        min_q,
        aging,
        comparisons,
    })
}

impl Projection<'_> {
    fn json(&self) -> String {
        let mut rows = Vec::new();
        for (name, result) in &self.comparisons {
            let root = result
                .f_breakeven_mhz
                .map_or_else(|| "null".into(), |f| f.to_string());
            rows.push(format!(
                r#"{{"workload":{},"energy_ratio":{},"edp_ratio":{},"f_breakeven_mhz":{root}}}"#,
                string(name),
                result.point.energy_ratio,
                result.point.edp_ratio
            ));
        }
        format!(
            concat!(
                "{{\"fabric\":{},\"thermal\":{{\"passed\":{},\"cases\":{},\"peak_temp_c\":{},\"min_clock_q\":{}}},",
                "\"reliability\":{{\"delta_vth_v\":{},\"r_on_ratio\":{},\"leakage_ratio\":{}}},",
                "\"crossover\":{{\"model\":{},\"workloads\":[{}]}}}}"
            ),
            string(self.link.name()),
            self.passed,
            self.cases,
            self.peak_c,
            self.min_q,
            self.aging.delta_vth_v(),
            self.aging.r_on_ratio,
            self.aging.leakage_ratio,
            string(self.model.key()),
            rows.join(",")
        )
    }

    fn write(&self, out: &mut String, markdown: bool) {
        let heading = if markdown { "## " } else { "" };
        let _ = writeln!(
            out,
            "\n{heading}{}\n\nThermal passes {}/{}  peak {:.4} °C  minimum Q {:.4}\nThreshold shift {:.6} V  resistance ratio {:.6}  leakage ratio {:.6}\nCrossover model {}\n",
            self.link.name(),
            self.passed,
            self.cases,
            self.peak_c,
            self.min_q,
            self.aging.delta_vth_v(),
            self.aging.r_on_ratio,
            self.aging.leakage_ratio,
            self.model.key()
        );
        if markdown {
            out.push_str(
                "| Workload | Energy ratio | EDP ratio | Breakeven (MHz) |\n|---|---:|---:|---:|\n",
            );
        }
        for (name, result) in &self.comparisons {
            let p = result.point;
            let root = result
                .f_breakeven_mhz
                .map_or_else(|| "none".into(), |f| format!("{f:.4}"));
            let (energy, edp) = (p.energy_ratio, p.edp_ratio);
            if markdown {
                let _ = writeln!(out, "| {name} | {energy:.6} | {edp:.6} | {root} |");
            } else {
                let _ = writeln!(
                    out,
                    "{name}  energy ratio {energy:.6}  EDP ratio {edp:.6}  breakeven (MHz) {root}"
                );
            }
        }
    }
}

pub(super) fn render(args: &Args) -> Result<String, String> {
    let suite = thermal::run_suite()?;
    let workloads = crossover::workloads()?;
    let mission = Mission::default();
    let mut projections = Vec::new();
    for link in LinkKind::ALL {
        if args.fabric.is_none_or(|selected| selected == link) {
            projections.push(project(link, &suite, mission, &workloads)?);
        }
    }
    let years = mission.mission_years;
    let duty = mission.duty;
    if args.json {
        let rows: Vec<_> = projections.iter().map(Projection::json).collect();
        return Ok(format!(
            "{{\"schema\":\"recant.cli.spatial.signoff.v1\",\"provenance\":{},\"mission_years\":{years},\"duty\":{duty},\"fabrics\":[{}]}}\n",
            string(PROJECTION),
            rows.join(",")
        ));
    }
    let heading = if args.markdown { "# " } else { "" };
    let mut out = format!(
        "{heading}Spatial signoff {PROJECTION}\n\nAging at peak temperature for {years} years with duty {duty}.\nCrossover uses minimum Q. Ratios compare CMOS to 2LAL.\n"
    );
    for projection in projections {
        projection.write(&mut out, args.markdown);
    }
    Ok(out)
}

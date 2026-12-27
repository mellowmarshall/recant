use super::{
    Driver, MAX_CORNERS, MAX_SCENARIOS, PROJECTION, PvtCornerResult, PvtError,
    PvtMonteCarloSummary, PvtPoint, Report, Scenario, Statistics, check_name, evaluate_corners,
    monte_carlo,
};
use crate::system_envelope::{json_number, json_string, markdown_cell};
use std::fmt::Write;

#[doc = "Versioned RFC 8259 report schema."]
pub const SCHEMA: &str = "recant.energy.spatial_pvt.v1";

const BASIS: &str = "One 32-bit word crosses 1 mm between two 2LAL islands. \
    Values below 120 K, including 77 K and 4 K, are [I] UNCALIBRATED extrapolations. \
    They exclude refrigeration, freeze-out and slope saturation. \
    The grid and the nominal Sobol sweep have separate verdicts. \
    A corner warns above 95% of a limit and fails above 100%. \
    Yield counts warnings as passes. A yield below the floor fails. \
    Any other yield below one warns. Each Sobol axis is uniform over ±√3 standard deviations. \
    Sensitivity is the absolute Spearman correlation with peak limit utilization. \
    Quantiles use linear interpolation. The three-sigma bounds use population deviation.";

type Field = (&'static str, f64);

fn measures(r: &PvtCornerResult) -> [Field; 8] {
    [
        ("switching_fj_per_bit", r.switching_fj_per_bit),
        ("eta_recovery", r.eta_recovery),
        ("optical_fj_per_bit", r.optical_fj_per_bit),
        ("energy_fj_per_bit", r.energy_fj_per_bit),
        ("delay_ps", r.delay_ps),
        ("leakage_mw", r.leakage_mw),
        ("metal_r_scale", r.metal_r_scale),
        ("thermal_margin_k", r.thermal_margin_k),
    ]
}

fn distributions(mc: &PvtMonteCarloSummary) -> [(&'static str, Statistics); 4] {
    [
        ("energy_fj_per_bit", mc.energy_fj_per_bit),
        ("delay_ps", mc.delay_ps),
        ("leakage_mw", mc.leakage_mw),
        ("eta_recovery", mc.eta_recovery),
    ]
}

fn statistics(s: Statistics) -> [Field; 9] {
    [
        ("min", s.min),
        ("mean", s.mean),
        ("std_dev", s.std_dev),
        ("p50", s.p50),
        ("p95", s.p95),
        ("p99", s.p99),
        ("max", s.max),
        ("lower_3sigma", s.lower_3sigma),
        ("upper_3sigma", s.upper_3sigma),
    ]
}

fn validate(report: &Report) -> Result<(), PvtError> {
    if !(1..=MAX_SCENARIOS).contains(&report.len()) {
        return Err(PvtError::Scenarios(report.len()));
    }
    for (name, s) in report {
        check_name(name)?;
        let rows = &s.grid.corners;
        if !(1..=MAX_CORNERS).contains(&rows.len()) {
            return Err(PvtError::Corners(rows.len()));
        }
        let points: Vec<_> = rows.iter().map(|r| r.point).collect();
        if evaluate_corners(&s.config, &points)? != s.grid {
            return Err(PvtError::Inconsistent);
        }
        let mc = &s.monte_carlo;
        if mc.total != s.config.samples
            || mc.passed > mc.total
            || mc.yield_rate != mc.passed as f64 / mc.total as f64
            || mc.verdict != monte_carlo::verdict(mc.yield_rate, s.config.margins.min_yield)
            || mc.sensitivity.iter().any(|x| !(0.0..=1.0).contains(x))
            || mc.dominant != monte_carlo::dominant(mc.sensitivity)
            || mc.eta_recovery.max >= 1.0
        {
            return Err(PvtError::Inconsistent);
        }
        for (_, d) in distributions(mc) {
            if statistics(d).iter().any(|(_, x)| !x.is_finite())
                || d.min < 0.0
                || d.std_dev < 0.0
                || !(d.min..=d.max).contains(&d.mean)
                || !(d.min <= d.p50 && d.p50 <= d.p95 && d.p95 <= d.p99 && d.p99 <= d.max)
                || d.lower_3sigma != d.mean - 3.0 * d.std_dev
                || d.upper_3sigma != d.mean + 3.0 * d.std_dev
            {
                return Err(PvtError::Inconsistent);
            }
        }
    }
    Ok(())
}

fn fields<const N: usize>(values: [Field; N]) -> String {
    values
        .map(|(key, x)| format!(r#""{key}":{}"#, json_number(x)))
        .join(",")
}

fn point(p: PvtPoint) -> String {
    format!(
        r#""process":"{}","vdd_scale":{},"temp_k":{},"cryo_extrapolation":{}"#,
        p.process.label(),
        p.vdd_scale,
        p.temp_k,
        p.temp_k < 120.0
    )
}

fn summary(mc: &PvtMonteCarloSummary) -> String {
    let stats = distributions(mc)
        .map(|(name, s)| format!(r#""{name}":{{{}}}"#, fields(statistics(s))))
        .join(",");
    let sensitivity = fields(std::array::from_fn::<_, 4, _>(|i| {
        (Driver::ALL[i].key(), mc.sensitivity[i])
    }));
    let dominant = mc
        .dominant
        .map_or_else(|| "null".into(), |d| json_string(d.key()));
    format!(
        r#"{{"passed":{},"total":{},"yield_rate":{},"verdict":"{:?}","dominant":{dominant},"sensitivity":{{{sensitivity}}},{stats}}}"#,
        mc.passed, mc.total, mc.yield_rate, mc.verdict
    )
}

fn scenario(name: &str, s: &Scenario) -> String {
    let c = s.config;
    let m = c.margins;
    let margins = fields([
        ("energy_fj_per_bit", m.energy_fj_per_bit),
        ("delay_ps", m.delay_ps),
        ("leakage_mw", m.leakage_mw),
        ("temp_k", m.temp_k),
        ("min_yield", m.min_yield),
    ]);
    let v = c.variation;
    let variation = fields([
        ("process_sigma", v.process_sigma),
        ("vdd_sigma", v.vdd_sigma),
        ("temp_sigma", v.temp_sigma),
        ("rc_sigma", v.rc_sigma),
    ]);
    let g = &s.grid;
    let corners = g
        .corners
        .iter()
        .map(|r| {
            format!(
                r#"{{{},{},"verdict":"{:?}"}}"#,
                point(r.point),
                fields(measures(r)),
                r.verdict
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        concat!(
            r#"{{"name":{},"fabric":"{}","nominal":{{{}}},"margins":{{{}}},"variation":{{{}}},"#,
            r#""corners":[{}],"corners_passed":{},"worst_energy":{},"worst_delay":{},"worst_leakage":{},"#,
            r#""worst_recovery":{},"worst_thermal":{},"delay_skew_ps":{},"verdict":"{:?}","monte_carlo":{}}}"#
        ),
        json_string(name),
        c.fabric.key(),
        point(c.nominal),
        margins,
        variation,
        corners,
        g.passed(),
        g.worst_energy,
        g.worst_delay,
        g.worst_leakage,
        g.worst_recovery,
        g.worst_thermal,
        g.delay_skew_ps,
        g.verdict,
        summary(&s.monte_carlo)
    )
}

#[doc = "RFC 8259 JSON with round-trip numbers and zero-based corner indices."]
pub fn render_json(report: &Report) -> Result<String, PvtError> {
    validate(report)?;
    let scenarios = report
        .iter()
        .map(|(name, s)| scenario(name, s))
        .collect::<Vec<_>>()
        .join(",");
    Ok(format!(
        "{{\"schema\":\"{SCHEMA}\",\"edition\":\"2028\",\"provenance\":\"{PROJECTION}\",\"calibrated\":false,\"basis\":{},\"scenarios\":[{scenarios}]}}\n",
        json_string(BASIS)
    ))
}

fn cells<const N: usize>(values: [Field; N]) -> String {
    values
        .map(|(_, x)| {
            if x != 0.0 && x.abs() < 0.001 {
                format!("{x:.8e}")
            } else {
                format!("{x:.8}")
            }
        })
        .join(" | ")
}

fn grid(out: &mut String, s: &Scenario) {
    let g = &s.grid;
    let m = s.config.margins;
    writeln!(
        out,
        "Limits are {} fJ/bit, {} ps, {} mW and {} K. The yield floor is {}.\n",
        m.energy_fj_per_bit, m.delay_ps, m.leakage_mw, m.temp_k, m.min_yield
    )
    .unwrap();
    writeln!(
        out,
        "Grid verdict **{:?}** with {}/{} corners within limits. Peak energy at row {}, delay at {}, leakage at {}. \
        Lowest recovery at row {} and thermal margin at {}. Delay skew is {:.8} ps.\n",
        g.verdict,
        g.passed(),
        g.corners.len(),
        g.worst_energy,
        g.worst_delay,
        g.worst_leakage,
        g.worst_recovery,
        g.worst_thermal,
        g.delay_skew_ps
    )
    .unwrap();
    writeln!(out, "| Row | Process | VDD scale | K | CV² fJ/bit | Recovery | Optical fJ/bit | Net fJ/bit | Delay ps | Leakage mW | Metal R ratio | Margin K | Verdict |\n\
        |---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|").unwrap();
    for (i, r) in g.corners.iter().enumerate() {
        let p = r.point;
        writeln!(
            out,
            "| {i} | {} | {} | {} | {} | {:?} |",
            p.process.label(),
            p.vdd_scale,
            p.temp_k,
            cells(measures(r)),
            r.verdict
        )
        .unwrap();
    }
}

fn yield_table(out: &mut String, s: &Scenario) {
    let mc = &s.monte_carlo;
    let p = s.config.nominal;
    let v = s.config.variation;
    writeln!(
        out,
        "\nSobol center {} at {} VDD scale and {} K. Standard deviations for process, \
        supply scale, temperature and RC are {}, {}, {} K and {}.\n",
        p.process.label(),
        p.vdd_scale,
        p.temp_k,
        v.process_sigma,
        v.vdd_sigma,
        v.temp_sigma,
        v.rc_sigma
    )
    .unwrap();
    writeln!(
        out,
        "Yield **{:?}** with {}/{} passes ({}). Dominant driver is {}.\n",
        mc.verdict,
        mc.passed,
        mc.total,
        mc.yield_rate,
        mc.dominant.map_or("none", Driver::key)
    )
    .unwrap();
    writeln!(
        out,
        "| Measure | Min | Mean | Std dev | P50 | P95 | P99 | Max | Mean − 3σ | Mean + 3σ |\n\
        |---|---:|---:|---:|---:|---:|---:|---:|---:|---:|"
    )
    .unwrap();
    for (name, stats) in distributions(mc) {
        writeln!(out, "| {name} | {} |", cells(statistics(stats))).unwrap();
    }
    writeln!(out, "\n| Driver | Absolute rank correlation |\n|---|---:|").unwrap();
    for (d, x) in Driver::ALL.into_iter().zip(mc.sensitivity) {
        writeln!(out, "| {} | {x:.8} |", d.key()).unwrap();
    }
}

#[doc = "GFM tables with escaped scenario names. Row indices match JSON."]
pub fn render_markdown(report: &Report) -> Result<String, PvtError> {
    validate(report)?;
    let mut out = format!("# Edition 2028 spatial PVT signoff — {PROJECTION}\n\n{BASIS}\n");
    for (name, s) in report {
        writeln!(
            out,
            "\n## {} — {PROJECTION}\n\n| Scenario | Fabric |\n|---|---|\n| {} | {} |\n",
            s.config.fabric.key(),
            markdown_cell(name),
            s.config.fabric.key()
        )
        .unwrap();
        grid(&mut out, s);
        yield_table(&mut out, s);
    }
    Ok(out)
}

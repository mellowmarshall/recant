use super::{
    Distribution, Draw, Outcome, PROJECTION, Rates, YieldReport,
    sobol::{self, Sensitivity},
    space::{Corner, FACTORS},
};
use crate::system_envelope::{json_string, markdown_cell};
use recant_sim::spatial_cosim::{Violation, solver::RunawayCause};
use std::fmt::Write;

const BASIS: &str = "Only Sobol A draws enter rates. Runaway takes precedence over local caps, \
    then link and clock margins. Individual violations can overlap. Temperatures and power ratios \
    use all converged A draws. Amplification is P(solved) / P(ambient) per draw. \
    Peak sensitivity alone assigns the solver cutoff to runaway. Usable thermal headroom is \
    the smallest island margin to its cap or the cutoff, floored at zero and zero on runaway. \
    Pass sensitivity uses 1 for full signoff and 0 otherwise. Constant responses have zero \
    effects. Estimates are unclipped.";
const LAW: &str = "Indices refer to independent innovations before correlation. Leakage process \
    contributes 20% of normalized clock loss and ambient contributes 20% of optical loss. \
    Frozen parents contribute their midpoint. Rail capacitance scales clock and active power. \
    WDM length, bends and crossings scale with loss. Above nominal loss, inverse pump efficiency \
    scales with loss at fixed launch. Bends, crossings, Cu pads and TSV counts round to integers.";

impl Rates {
    fn fields(self) -> [(&'static str, f64); 9] {
        [
            ("yield_pct", self.yield_pct),
            ("runaway_pct", self.runaway_pct),
            ("thermal_cap_pct", self.thermal_cap_pct),
            ("link_margin_pct", self.link_margin_pct),
            ("any_link_margin_pct", self.any_link_margin_pct),
            ("clock_q_pct", self.clock_q_pct),
            ("phase_pct", self.phase_pct),
            ("serdes_ber_pct", self.serdes_ber_pct),
            ("optical_budget_pct", self.optical_budget_pct),
        ]
    }
}

impl Distribution {
    fn fields(self) -> [(&'static str, f64); 7] {
        [
            ("mean_c", self.mean_c),
            ("p05_c", self.p05_c),
            ("p50_c", self.p50_c),
            ("p95_c", self.p95_c),
            ("worst_c", self.worst_c),
            ("mean_amplification", self.mean_amplification),
            ("p95_amplification", self.p95_amplification),
        ]
    }
}

fn validate(r: &YieldReport) -> Result<(), String> {
    sobol::validate(r.config.samples)?;
    r.config.space.validate()?;
    if r.draws.len() != r.config.samples || !r.cutoff_c.is_finite() {
        return Err("invalid sample count or cutoff".into());
    }
    let rates = r.rates.fields().map(|(_, x)| x);
    if rates.iter().any(|x| !(0.0..=100.0).contains(x))
        || (rates[..4].iter().sum::<f64>() - 100.0).abs() > 1e-10
        || r.rates.link_margin_pct > r.rates.any_link_margin_pct
    {
        return Err("invalid signoff rates".into());
    }
    if r.peak_indices
        .iter()
        .chain(&r.headroom_indices)
        .chain(&r.pass_indices)
        .any(|s| !s.s_i.is_finite() || !s.s_ti.is_finite())
    {
        return Err("non-finite sensitivity".into());
    }
    let mut converged = 0;
    for d in &r.draws {
        d.corner.validate()?;
        if !d.decoupled_w.is_finite()
            || d.decoupled_w <= 0.0
            || d.solved.is_none() != (d.outcome == Outcome::ThermalRunaway)
        {
            return Err("invalid draw".into());
        }
        if let Some(p) = d.solved {
            converged += 1;
            if !p.peak_c.is_finite()
                || !p.headroom_k.is_finite()
                || p.headroom_k < 0.0
                || !p.optical_w.is_finite()
                || p.optical_margin_db.is_some_and(|x| !x.is_finite())
                || !(p.coupled_w / d.decoupled_w).is_finite()
                || p.coupled_w <= 0.0
            {
                return Err("invalid operating point".into());
            }
        }
    }
    if r.distribution.map(|d| d.converged) != (converged > 0).then_some(converged) {
        return Err("inconsistent converged count".into());
    }
    if let Some(d) = r.distribution {
        d.worst_corner.validate()?;
        if d.fields().iter().any(|(_, x)| !x.is_finite())
            || d.p05_c > d.p50_c
            || d.p50_c > d.p95_c
            || d.p95_c > d.worst_c
        {
            return Err("invalid temperature or power summary".into());
        }
    }
    Ok(())
}

fn number(x: f64) -> String {
    if x == 0.0 { "0".into() } else { x.to_string() }
}

fn fields<const N: usize>(pairs: [(&str, f64); N]) -> String {
    pairs
        .map(|(key, x)| format!(r#""{key}":{}"#, number(x)))
        .join(",")
}

fn corner(c: Corner) -> String {
    let values = c.values();
    let body = fields(std::array::from_fn::<_, 5, _>(|i| (FACTORS[i], values[i])));
    format!("{{{body}}}")
}

fn indices(values: [Sensitivity; 5]) -> String {
    let body = FACTORS
        .into_iter()
        .zip(values)
        .map(|(name, s)| {
            let row = fields([("s_i", s.s_i), ("s_ti", s.s_ti)]);
            format!(r#""{name}":{{{row}}}"#)
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("{{{body}}}")
}

fn distribution(d: Distribution) -> String {
    format!(
        r#"{{"converged":{},{},"worst_corner":{}}}"#,
        d.converged,
        fields(d.fields()),
        corner(d.worst_corner)
    )
}

fn violation(v: Violation) -> String {
    match v {
        Violation::ThermalRunaway(cause) => match cause {
            RunawayCause::Cutoff => "cutoff".into(),
            RunawayCause::Divergence => "divergence".into(),
            RunawayCause::IterationLimit => "iteration_limit".into(),
        },
        Violation::Junction(id) => format!("junction({id})"),
        Violation::ClockQ(id) => format!("clock_q({id})"),
        Violation::Phase(id) => format!("phase({id})"),
        Violation::SerDesBer(id) => format!("serdes_ber({id})"),
        Violation::OpticalBudget(id) => format!("optical_budget({id})"),
    }
}

fn write_draw(out: &mut String, d: &Draw) {
    let outcome = match d.outcome {
        Outcome::Pass => "pass",
        Outcome::ThermalRunaway => "thermal_runaway",
        Outcome::ThermalCapViolation => "thermal_cap_violation",
        Outcome::LinkMarginViolation => "link_margin_violation",
    };
    let violations = d
        .violations
        .iter()
        .map(|&v| json_string(&violation(v)))
        .collect::<Vec<_>>()
        .join(",");
    write!(
        out,
        r#"{{"corner":{},"outcome":"{outcome}","violations":[{violations}],"decoupled_w":{},"solved":"#,
        corner(d.corner),
        number(d.decoupled_w)
    )
    .unwrap();
    if let Some(p) = d.solved {
        let body = fields([
            ("peak_c", p.peak_c),
            ("headroom_k", p.headroom_k),
            ("coupled_w", p.coupled_w),
            ("amplification", p.coupled_w / d.decoupled_w),
            ("optical_w", p.optical_w),
        ]);
        write!(out, "{{{body}").unwrap();
        if let Some(m) = p.optical_margin_db {
            write!(out, r#","optical_margin_db":{}"#, number(m)).unwrap();
        }
        out.push('}');
    } else {
        out.push_str("null");
    }
    out.push('}');
}

/// Strict RFC 8259 JSON with ordered base draws and unsigned zero.
pub fn render_json(reports: &[YieldReport]) -> Result<String, String> {
    let mut out = format!(
        concat!(
            r#"{{"schema":"recant.energy.spatial_thermal_yield.v1","calibrated":false,"#,
            r#""provenance_tag":{},"basis":{},"correlation":{},"topologies":["#
        ),
        json_string(PROJECTION),
        json_string(BASIS),
        json_string(LAW)
    );
    for (i, r) in reports.iter().enumerate() {
        validate(r)?;
        if i > 0 {
            out.push(',');
        }
        let space = r.config.space;
        write!(
            out,
            concat!(
                r#"{{"name":{},"samples":{},"space":{{"lo":{},"hi":{}}},"cutoff_c":{},"#,
                r#""rates":{{{}}},"distribution":{},"peak_indices":{},"#,
                r#""headroom_indices":{},"pass_indices":{},"draws":["#
            ),
            json_string(&r.name),
            r.config.samples,
            corner(space.lo),
            corner(space.hi),
            number(r.cutoff_c),
            fields(r.rates.fields()),
            r.distribution.map_or_else(|| "null".into(), distribution),
            indices(r.peak_indices),
            indices(r.headroom_indices),
            indices(r.pass_indices)
        )
        .unwrap();
        for (j, d) in r.draws.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            write_draw(&mut out, d);
        }
        out.push_str("]}");
    }
    out.push_str("]}");
    Ok(out)
}

fn short(x: f64) -> String {
    if x == 0.0 {
        "0".into()
    } else if x.abs() < 0.001 {
        format!("{x:.6e}")
    } else {
        format!("{x:.6}")
    }
}

fn coordinates(c: Corner) -> String {
    c.values().map(number).join(", ")
}

/// Tagged tables of signoff rates, converged observables and sensitivity.
pub fn render_markdown(reports: &[YieldReport]) -> Result<String, String> {
    let mut out = format!("# Spatial thermal yield — {PROJECTION}\n\n{BASIS}\n\n{LAW}\n\n");
    writeln!(
        out,
        "Physical coordinates in order are {}.\n",
        FACTORS.join(", ")
    )
    .unwrap();
    for r in reports {
        validate(r)?;
        let c = r.config;
        writeln!(
            out,
            "## {}\n\n{} base draws. Bounds ({}) to ({}). Cutoff {} °C.\n",
            markdown_cell(&r.name),
            c.samples,
            coordinates(c.space.lo),
            coordinates(c.space.hi),
            short(r.cutoff_c)
        )
        .unwrap();
        let rates = r.rates.fields().map(|(_, x)| short(x));
        writeln!(out, "### Primary outcomes (%) — {PROJECTION}\n\n| Pass | Runaway | Thermal cap | Link or clock |\n|---:|---:|---:|---:|\n| {} |\n", rates[..4].join(" | ")).unwrap();
        writeln!(out, "### Overlapping violations (%) — {PROJECTION}\n\n| Any link or clock | Clock Q | Phase | SerDes BER | WDM |\n|---:|---:|---:|---:|---:|\n| {} |\n", rates[4..].join(" | ")).unwrap();
        if let Some(d) = r.distribution {
            let values = d.fields().map(|(_, x)| short(x));
            writeln!(out, "### Converged draws — {PROJECTION}\n\n| Count | Mean °C | p05 °C | p50 °C | p95 °C | Worst °C | Mean amplification | p95 amplification |\n|---:|---:|---:|---:|---:|---:|---:|---:|\n| {} | {} |\n",
                d.converged, values.join(" | ")).unwrap();
            writeln!(
                out,
                "Worst peak {} °C at ({}).\n",
                number(d.worst_c),
                coordinates(d.worst_corner)
            )
            .unwrap();
        } else {
            out.push_str(
                "No converged draws. Temperature and amplification statistics are unavailable.\n\n",
            );
        }
        writeln!(out, "### Sobol effects — {PROJECTION}\n\n| Innovation | Peak S_i | Peak S_Ti | Headroom S_i | Headroom S_Ti | Pass S_i | Pass S_Ti |\n|---|---:|---:|---:|---:|---:|---:|").unwrap();
        for (i, name) in FACTORS.into_iter().enumerate() {
            let (t, h, p) = (r.peak_indices[i], r.headroom_indices[i], r.pass_indices[i]);
            let cells = [t.s_i, t.s_ti, h.s_i, h.s_ti, p.s_i, p.s_ti].map(short);
            writeln!(out, "| {name} | {} |", cells.join(" | ")).unwrap();
        }
        out.push('\n');
    }
    Ok(out)
}

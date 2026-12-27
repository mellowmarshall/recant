use super::{Device, Interconnect, Report, cryo::Regime, positive};
use crate::pvt_yield::PROJECTION;
use crate::system_envelope::{json_string, markdown_cell};
use recant_sim::spatial_transient::TransientVerdict;
use std::fmt::Write;

const BASIS: &str = "Yield uses paired Sobol A draws. Each pass requires steady and transient \
    signoff. Aged passes also passed at the start. EOL adds the Black MTTF screen on every link. \
    The load scales with the on-resistance ratio to model RC loss and clock Q. \
    Runaway rows describe only the accepted prefix and cannot certify a mission. \
    The four links model planar Cu wire, 2.5D SerDes on an interposer, 3D Cu-Cu pillars \
    and WDM ring heaters.";

fn status(v: TransientVerdict) -> &'static str {
    match v {
        TransientVerdict::Pass => "pass",
        TransientVerdict::ThermalCapViolation => "thermal_cap",
        TransientVerdict::ClockQViolation => "clock_q",
        TransientVerdict::LinkMarginViolation => "link_margin",
        TransientVerdict::ThermalRunaway { .. } => "runaway",
    }
}

type Field = (&'static str, f64);

fn device(d: &Device) -> [Field; 10] {
    let a = d.aging;
    [
        ("nbti_k", a.nbti_k),
        ("hci_k", a.hci_k),
        ("nbti_v", a.nbti_v),
        ("hci_v", a.hci_v),
        ("delta_vth_v", a.delta_vth_v()),
        ("r_on_ratio", a.r_on_ratio),
        ("leakage_ratio", a.leakage_ratio),
        ("bol_switch_j", d.bol_switch_j),
        ("eol_switch_j", d.eol_switch_j),
        ("bol_q", d.bol_q),
    ]
}

fn link(l: &Interconnect) -> [Field; 4] {
    [
        ("j_ma_cm2", l.j_ma_cm2),
        ("em_k", l.em_k),
        ("swing_k", l.swing_k),
        ("mttf_years", l.mttf_years),
    ]
}

fn regime(r: &Regime) -> [Field; 8] {
    [
        ("temperature_k", r.temperature_k),
        ("copper_ohm", r.copper_ohm),
        ("slope_v_dec", r.slope_v_dec),
        ("leakage_w", r.leakage_w),
        ("tank_q", r.tank_q),
        ("f_opt_hz", r.f_opt_hz),
        ("min_energy_j", r.min_energy_j),
        ("cmos_j", r.cmos_j),
    ]
}

fn validate(r: &Report) -> Result<(), String> {
    r.mission.validate()?;
    if r.scenarios.is_empty() || r.regimes.is_empty() {
        return Err("empty signoff report".into());
    }
    for s in &r.scenarios {
        let p = &s.nominal;
        if !(1..=super::MAX_SAMPLES).contains(&s.samples)
            || s.bol_pass > s.samples
            || s.aged_pass > s.bol_pass
            || s.eol_pass > s.aged_pass
            || p.eol.is_some() != (p.bol == TransientVerdict::Pass)
            || p.steps == 0
            || p.devices.is_empty()
            || p.links.is_empty()
        {
            return Err("inconsistent signoff counts".into());
        }
        for d in &p.devices {
            if d.eol_q.is_some() != p.eol.is_some() {
                return Err("inconsistent aged clock Q".into());
            }
            if let Some(q) = d.eol_q {
                positive(q, "aged clock Q")?;
            }
            for (name, x) in device(d) {
                if !matches!(name, "nbti_v" | "hci_v" | "delta_vth_v") || x != 0.0 {
                    positive(x, name)?;
                }
            }
        }
        for l in &p.links {
            for (name, x) in link(l) {
                if name != "swing_k" || x != 0.0 {
                    positive(x, name)?;
                }
            }
        }
    }
    for row in &r.regimes {
        for (name, x) in regime(row) {
            positive(x, name)?;
        }
        positive(row.savings(), "savings")?;
    }
    Ok(())
}

fn fields<const N: usize>(values: [Field; N]) -> String {
    values.map(|(key, x)| format!(r#""{key}":{x:e}"#)).join(",")
}

fn rows<T>(items: &[T], render: impl Fn(&T) -> String) -> String {
    items.iter().map(render).collect::<Vec<_>>().join(",")
}

/// RFC 8259 JSON. Keep round-trip precision and reject non-finite results.
pub fn render_json(r: &Report) -> Result<String, String> {
    validate(r)?;
    let m = r.mission;
    let mission = fields([
        ("mission_years", m.mission_years),
        ("duty", m.duty),
        ("nbti_ev", m.nbti_ev),
        ("hci_ev", m.hci_ev),
        ("em_ev", m.em_ev),
    ]);
    let scenarios = rows(&r.scenarios, |s| {
        let p = &s.nominal;
        let devices = rows(&p.devices, |d| {
            let q = d.eol_q.map_or_else(|| "null".into(), |q| q.to_string());
            format!(r#"{{"id":{},{},"eol_q":{q}}}"#, d.id, fields(device(d)))
        });
        let links = rows(&p.links, |l| {
            format!(
                r#"{{"id":{},"fabric":"{}",{},"meets_mission":{}}}"#,
                l.id,
                l.fabric.key(),
                fields(link(l)),
                l.mttf_years >= m.mission_years
            )
        });
        format!(
            concat!(
                r#"{{"name":{},"steps":{},"bol":"{}","eol":"{}","samples":{},"#,
                r#""bol_pass":{},"aged_pass":{},"eol_pass":{},"bol_pct":{},"eol_pct":{},"#,
                r#""loss_pp":{},"devices":[{}],"links":[{}]}}"#
            ),
            json_string(&s.name),
            p.steps,
            status(p.bol),
            p.eol.map_or("ineligible", status),
            s.samples,
            s.bol_pass,
            s.aged_pass,
            s.eol_pass,
            s.bol_pct(),
            s.eol_pct(),
            s.bol_pct() - s.eol_pct(),
            devices,
            links
        )
    });
    let regimes = rows(&r.regimes, |row| {
        format!(
            r#"{{{},"savings_vs_cmos":{}}}"#,
            fields(regime(row)),
            row.savings()
        )
    });
    Ok(format!(
        "{{\"edition\":\"2028\",\"provenance\":\"{PROJECTION}\",\"calibrated\":false,\
         \"mission\":{{{mission}}},\"scenarios\":[{scenarios}],\"regimes\":[{regimes}]}}\n"
    ))
}

fn cells<const N: usize>(values: [Field; N]) -> String {
    values
        .map(|(_, x)| {
            if x != 0.0 && !(0.001..1e5).contains(&x) {
                format!("{x:.6e}")
            } else {
                format!("{x:.6}")
            }
        })
        .join(" | ")
}

/// GFM tables in solver order. Encode all free text before insertion.
pub fn render_markdown(r: &Report) -> Result<String, String> {
    validate(r)?;
    let m = r.mission;
    let mut out = format!("# Edition 2028 spatial reliability — {PROJECTION}\n\n{BASIS}\n\n");
    writeln!(
        out,
        "The mission lasts {} years at duty {}. NBTI, HCI and EM activation \
        energies are {}, {} and {} eV.\n",
        m.mission_years, m.duty, m.nbti_ev, m.hci_ev, m.em_ev
    )
    .unwrap();
    writeln!(out, "## Spatial yield — {PROJECTION}\n\n\
        | Scenario | Steps | BOL transient | EOL transient | Draws | BOL passes | Aged passes | EOL passes | BOL % | EOL % | Loss (pp) |\n\
        |---|---:|---|---|---:|---:|---:|---:|---:|---:|---:|").unwrap();
    for s in &r.scenarios {
        writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {:.6} | {:.6} | {:.6} |",
            markdown_cell(&s.name),
            s.nominal.steps,
            status(s.nominal.bol),
            s.nominal.eol.map_or("ineligible", status),
            s.samples,
            s.bol_pass,
            s.aged_pass,
            s.eol_pass,
            s.bol_pct(),
            s.eol_pct(),
            s.bol_pct() - s.eol_pct()
        )
        .unwrap();
    }
    writeln!(out, "\n## Device aging — {PROJECTION}\n\n\
        | Scenario | Island | NBTI K | HCI K | NBTI V | HCI V | ΔVth V | R on ratio | Leakage ratio | BOL J/rail | EOL J/rail | BOL Q | EOL Q |\n\
        |---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|").unwrap();
    for s in &r.scenarios {
        for d in &s.nominal.devices {
            writeln!(
                out,
                "| {} | {} | {} | {} |",
                markdown_cell(&s.name),
                d.id,
                cells(device(d)),
                d.eol_q.map_or_else(|| "—".into(), |q| format!("{q:.6}"))
            )
            .unwrap();
        }
    }
    writeln!(
        out,
        "\n## Electromigration — {PROJECTION}\n\n\
        | Scenario | Link | Fabric | J (MA/cm²) | EM K | Swing K | MTTF years | MTTF ≥ mission |\n\
        |---|---:|---|---:|---:|---:|---:|---|"
    )
    .unwrap();
    for s in &r.scenarios {
        for l in &s.nominal.links {
            writeln!(
                out,
                "| {} | {} | {} | {} | {} |",
                markdown_cell(&s.name),
                l.id,
                l.fabric.key(),
                cells(link(l)),
                l.mttf_years >= m.mission_years
            )
            .unwrap();
        }
    }
    writeln!(out, "\n## Isothermal 2LAL data path — {PROJECTION}\n\n\
        The comparison uses one 32-bit word and excludes refrigeration. \
        The linear copper model uses RRR 20. The ideality factor is 1.4.\n\n\
        | K | Copper Ω | Swing V/dec | Leakage W/rail | Tank Q | Optimum Hz | Min J/op | CMOS J/op | CMOS / 2LAL |\n\
        |---:|---:|---:|---:|---:|---:|---:|---:|---:|").unwrap();
    for row in &r.regimes {
        writeln!(out, "| {} | {:.6} |", cells(regime(row)), row.savings()).unwrap();
    }
    Ok(out)
}

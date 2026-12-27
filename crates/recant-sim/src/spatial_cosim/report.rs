use super::benchmarks::canonical;
use super::links::Signal;
use super::model::SpatialSimTopology;
use super::solver::{
    OperatingPoint, RunawayCause, SignoffVerdict, SweepAxis, Violation, solve, sweep_headroom,
};
use crate::report::json_text;
use std::fmt::Write;

const LABEL: &str = "[I] UNCALIBRATED";

/// Both formats come from the same set of solutions and boundary sweeps.
#[derive(Default, Debug, PartialEq)]
pub struct Report {
    /// RFC 8259 document.
    pub json: String,
    /// Human-readable signoff tables.
    pub markdown: String,
}

fn reason(v: &Violation) -> String {
    match v {
        Violation::ThermalRunaway(cause) => match cause {
            RunawayCause::Cutoff => "thermal_runaway_cutoff".into(),
            RunawayCause::Divergence => "thermal_runaway_divergence".into(),
            RunawayCause::IterationLimit => "thermal_runaway_iteration_limit".into(),
        },
        Violation::Junction(id) => format!("junction({id})"),
        Violation::ClockQ(id) => format!("clock_q({id})"),
        Violation::Phase(id) => format!("phase({id})"),
        Violation::SerDesBer(id) => format!("serdes_ber({id})"),
        Violation::OpticalBudget(id) => format!("optical_budget({id})"),
    }
}

fn reasons(v: &[Violation]) -> String {
    v.iter().map(reason).collect::<Vec<_>>().join(", ")
}

/// Shortest round-tripping finite number with unsigned zero.
pub(crate) fn number(x: f64) -> String {
    if x == 0.0 {
        "0".into()
    } else {
        format!("{x:?}")
    }
}

impl Report {
    fn point(&mut self, topology: &SpatialSimTopology, point: &OperatingPoint) {
        let (json, md) = (&mut self.json, &mut self.markdown);
        let links_w: f64 = point.links.iter().map(|x| x.power_w()).sum();
        write!(
            json,
            r#"{{"total_w":{},"links_w":{},"sink_w":{},"residual_k":{},"islands":["#,
            number(point.power_w()),
            number(links_w),
            number(point.rejected_w),
            number(point.residual_k)
        )
        .unwrap();
        writeln!(
            md,
            "Total {:.6} W including {:.6} W for channels. Sink {:.6} W. Residual {:.3e} K.\n",
            point.power_w(),
            links_w,
            point.rejected_w,
            point.residual_k
        )
        .unwrap();
        md.push_str("| Island | Tier | Clock | Junction °C | Q | Recovery | Clock W | Active W | Leakage W | Links W |\n");
        md.push_str("|---:|---:|---|---:|---:|---:|---:|---:|---:|---:|\n");
        for (i, (a, p)) in topology.islands.iter().zip(&point.islands).enumerate() {
            if i > 0 {
                json.push(',');
            }
            write!(json, r#"{{"id":{},"tier":{},"arch":"{}","junction_c":{},"q":{},"eta":{},"clock_w":{},"active_w":{},"leakage_w":{},"links_w":{}}}"#,
                p.id, a.tier, a.arch.key(), number(p.junction_c), number(p.q), number(p.eta),
                number(p.clock_w), number(p.active_w), number(p.leakage_w), number(p.links_w)).unwrap();
            writeln!(
                md,
                "| {} | {} | {} | {:.6} | {:.4} | {:.6} | {:.6} | {:.6} | {:.6} | {:.6} |",
                p.id,
                a.tier,
                a.arch.key(),
                p.junction_c,
                p.q,
                p.eta,
                p.clock_w,
                p.active_w,
                p.leakage_w,
                p.links_w
            )
            .unwrap();
        }
        json.push_str(r#"],"links":["#);
        md.push_str("\n| Link | Path | Kind | Margin | E/O or O/E | Power W | Heater W | pJ/bit | Bond W/K |\n");
        md.push_str("|---:|---|---|---:|---:|---:|---:|---:|---:|\n");
        for (i, (l, p)) in topology.links.iter().zip(&point.links).enumerate() {
            if i > 0 {
                json.push(',');
            }
            write!(json, r#"{{"id":{},"src":{},"dst":{},"kind":"{}","bond_w_per_k":{},"conversions":{},"conversion_w":{},"endpoint_w":[{},{}],"heaters_w":[{},{}],"energy_j_per_bit":{},"#,
                p.id, l.src, l.dst, l.kind.key(), number(l.bond_conductance_w_per_k()), p.conversions,
                number(p.conversion_w), number(p.endpoint_w[0]), number(p.endpoint_w[1]),
                number(p.heaters_w[0]), number(p.heaters_w[1]), number(p.energy_j_per_bit)).unwrap();
            let margin = match p.signal {
                Signal::Synchronous {
                    delay_s,
                    skew_deg,
                    margin_deg,
                } => {
                    write!(
                        json,
                        r#""delay_s":{},"skew_deg":{},"margin_deg":{}"#,
                        number(delay_s),
                        number(skew_deg),
                        number(margin_deg)
                    )
                    .unwrap();
                    format!("{margin_deg:.4}°")
                }
                Signal::Serial {
                    loss_db,
                    snr_db,
                    margin_db,
                } => {
                    write!(
                        json,
                        r#""loss_db":{},"snr_db":{},"margin_db":{}"#,
                        number(loss_db),
                        number(snr_db),
                        number(margin_db)
                    )
                    .unwrap();
                    format!("{margin_db:.4} dB")
                }
                Signal::Optical {
                    loss_db,
                    margin_db,
                    ber,
                } => {
                    write!(
                        json,
                        r#""loss_db":{},"margin_db":{},"ber":{}"#,
                        number(loss_db),
                        number(margin_db),
                        number(ber)
                    )
                    .unwrap();
                    format!("{margin_db:.4} dB")
                }
            };
            json.push('}');
            writeln!(
                md,
                "| {} | {} → {} | {} | {} | {} | {:.6} | {:.6} | {:.6} | {:.6} |",
                p.id,
                l.src,
                l.dst,
                l.kind.key(),
                margin,
                p.conversions,
                p.power_w(),
                p.heaters_w.iter().sum::<f64>(),
                p.energy_j_per_bit * 1e12,
                l.bond_conductance_w_per_k()
            )
            .unwrap();
        }
        json.push_str("]}");
    }

    fn limits(&mut self, topology: &SpatialSimTopology) -> Result<(), &'static str> {
        let (json, md) = (&mut self.json, &mut self.markdown);
        md.push_str("\n| Sweep | Baseline | Last pass | First fail | Limiting condition |\n|---|---:|---:|---:|---|\n");
        for (i, (axis, key, label, upper)) in [
            (
                SweepAxis::AmbientC,
                "ambient_c",
                "Ambient °C",
                topology.config.t_runaway_c,
            ),
            (SweepAxis::AddedPowerW, "added_power_w", "Added W", 100.0),
            (
                SweepAxis::FrequencyScale,
                "frequency_scale",
                "Clock multiplier",
                100.0,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let h = sweep_headroom(topology, axis, upper)?;
            let why = reasons(&h.violations);
            if i > 0 {
                json.push(',');
            }
            write!(
                json,
                r#"{{"axis":"{key}","baseline":{},"last_pass":{},"first_fail":{},"reason":{}}}"#,
                number(h.baseline),
                number(h.last_pass),
                number(h.first_fail),
                json_text(&why)
            )
            .unwrap();
            writeln!(
                md,
                "| {label} | {} | {} | {} | {why} |",
                h.baseline, h.last_pass, h.first_fail
            )
            .unwrap();
        }
        Ok(())
    }
}

/// Run all canonical cases in a fixed order. Unresolved operating points are
/// null and have no headroom. The companion example writes both formats.
pub fn canonical_report() -> Result<Report, &'static str> {
    let mut out = Report {
        json: format!(r#"{{"provenance":"{LABEL}","benchmarks":["#),
        markdown: format!(
            "# {LABEL} spatial physical signoff\n\nEach sweep holds traffic constant. Adjacent floating-point bounds show solver resolution. Physical accuracy depends on the model inputs. The safety cutoff and convergence tolerance apply to all cases.\n"
        ),
    };
    for (i, (name, topology)) in canonical().into_iter().enumerate() {
        let sim = solve(&topology)?;
        let (verdict, why) = match &sim.verdict {
            SignoffVerdict::Pass => ("pass", String::new()),
            SignoffVerdict::Fail(v) => ("fail", reasons(v)),
        };
        if i > 0 {
            out.json.push(',');
        }
        write!(
            out.json,
            r#"{{"name":{},"verdict":"{verdict}","reason":{},"iterations":{},"point":"#,
            json_text(name),
            json_text(&why),
            sim.iterations
        )
        .unwrap();
        writeln!(
            out.markdown,
            "\n## {LABEL} {name}\n\n**{verdict}** after {} evaluations.\n",
            sim.iterations
        )
        .unwrap();
        if let Some(point) = sim.point {
            out.point(&topology, &point);
        } else {
            out.json.push_str("null");
        }
        out.json.push_str(r#","headroom":["#);
        if sim.verdict == SignoffVerdict::Pass {
            out.limits(&topology)?;
        } else {
            writeln!(out.markdown, "Signoff failed with `{why}`.").unwrap();
        }
        out.json.push_str("]}");
    }
    out.json.push_str("]}\n");
    Ok(out)
}

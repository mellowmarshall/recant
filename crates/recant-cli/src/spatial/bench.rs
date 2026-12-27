use super::args::Args;
use crate::bench::baseline_json::{Json, parse};
use recant_energy::spatial_thermal_yield::{
    PROJECTION, YieldConfig, YieldReport, space::FACTORS, spatial_thermal_yield_suite,
};
use recant_syntax::render::string;
use std::fmt::Write;

const SAMPLES: usize = 64;

struct Pipeline<'a> {
    name: &'a str,
    matches: u64,
    roundtrips: u64,
    depth: u64,
}

fn pipelines<'a>(report: &'a Json, filter: Option<&str>) -> Result<Vec<Pipeline<'a>>, String> {
    let missing = "incomplete spatial workload report";
    let rows = report
        .get("workloads")
        .and_then(Json::as_arr)
        .ok_or(missing)?;
    let mut selected = Vec::new();
    for row in rows {
        let name = row.get("name").and_then(Json::str).ok_or(missing)?;
        if filter.is_some_and(|f| name != f) {
            continue;
        }
        let count = |key| row.get(key).and_then(Json::u64).ok_or(missing);
        selected.push(Pipeline {
            name,
            matches: count("forward_parity")?,
            roundtrips: count("roundtrips")?,
            depth: count("N_min_live")?,
        });
    }
    if selected.is_empty() {
        return Err(missing.into());
    }
    Ok(selected)
}

pub(super) fn render(args: &Args) -> Result<String, String> {
    let verified = recant_workloads::spatial_pipelines::verify()
        .map_err(|e| format!("golden pipelines: {e:?}"))?;
    let report = parse(&verified.render_json())?;
    let rows = pipelines(&report, args.pipeline.as_deref())?;
    let signoff = spatial_thermal_yield_suite(YieldConfig {
        samples: SAMPLES,
        ..YieldConfig::default()
    })?;
    if args.json {
        return Ok(json(&rows, &signoff));
    }
    let mut out = if args.markdown {
        String::from(
            "# Spatial golden pipelines\n\n| Pipeline | Matches | Roundtrips | Minimum live depth |\n|---|---:|---:|---:|\n",
        )
    } else {
        String::from("Spatial golden pipelines\n")
    };
    for row in rows {
        let Pipeline {
            name,
            matches,
            roundtrips,
            depth,
        } = row;
        if args.markdown {
            let _ = writeln!(out, "| {name} | {matches} | {roundtrips} | {depth} |");
        } else {
            let _ = writeln!(
                out,
                "{name}  matches {matches}  roundtrips {roundtrips}  minimum live depth {depth}"
            );
        }
    }
    let heading = if args.markdown { "## " } else { "" };
    let _ = writeln!(
        out,
        "\n{heading}Thermal signoff {PROJECTION}\n\n{SAMPLES} Sobol samples per reference topology. Total effects on peak temperature in order of {}.\n",
        FACTORS.join(", ")
    );
    for r in signoff {
        let effects = r.peak_indices.map(|s| s.s_ti);
        let _ = writeln!(
            out,
            "- {}  yield {}%  runaway {}%  Sobol {effects:.4?}",
            r.name, r.rates.yield_pct, r.rates.runaway_pct
        );
    }
    Ok(out)
}

fn json(rows: &[Pipeline<'_>], signoff: &[YieldReport]) -> String {
    let workloads: Vec<_> = rows
        .iter()
        .map(|row| {
            format!(
                r#"{{"name":{},"forward_parity":{},"roundtrips":{},"N_min_live":{}}}"#,
                string(row.name),
                row.matches,
                row.roundtrips,
                row.depth
            )
        })
        .collect();
    let thermal: Vec<_> = signoff
        .iter()
        .map(|r| {
            let effects = r.peak_indices.map(|s| s.s_ti);
            format!(
                r#"{{"name":{},"yield_pct":{},"runaway_pct":{},"peak_sobol_total":{effects:?}}}"#,
                string(&r.name),
                r.rates.yield_pct,
                r.rates.runaway_pct
            )
        })
        .collect();
    format!(
        "{{\"pipelines\":[{}],\"thermal\":{{\"provenance\":{},\"samples\":{SAMPLES},\"factors\":{},\"topologies\":[{}]}}}}\n",
        workloads.join(","),
        string(PROJECTION),
        recant_syntax::laws::strings(&FACTORS),
        thermal.join(",")
    )
}

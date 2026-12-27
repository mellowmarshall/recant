//! Run the Edition 2028 differential suite and write JSON and Markdown to
//! the directory given as the first argument (default current directory).

#[path = "../tests/ed2028/parity.rs"]
mod parity;

use recant_mir::spatial::{LinkKind, cost};
use std::fmt::Write;
use std::path::PathBuf;

const SCOPE: &str = "[I] UNCALIBRATED. The throughput ceiling assumes independent links at peak bandwidth. It excludes compute, contention and stalls.";

/// The busiest channel sets a ceiling on millions of traversals per second.
fn ceiling(report: &cost::CostReport) -> f64 {
    report
        .links
        .iter()
        .filter(|row| row.words != 0)
        .map(|row| row.bandwidth_gbps * 1000.0 / f64::from(row.word_bits) / row.words as f64)
        .reduce(f64::min)
        .unwrap_or(0.0)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut json =
        format!(r#"{{"schema":"recant.mir.spatial_ast.v1","provenance":"{SCOPE}","programs":["#);
    let mut md = format!("# Edition 2028 spatial execution\n\n{SCOPE}\n\n");
    md.push_str("Each program runs its embedded vectors, eight boundary patterns and 32 seeded inputs. Reversals and horizon refusals count all forward and backward policy pairs. Guard checks include failures during initial credit validation.\n\n");
    md.push_str("| Program | Inputs | Forward matches | Reversals | Horizon refusals | Guard checks |\n|:---|---:|---:|---:|---:|---:|\n");
    let mut analysis = String::new();
    for (i, (name, src, n)) in parity::FIXTURES.into_iter().enumerate() {
        let (mut direct, counts) = parity::exercise(src, n);
        let parity::Counts {
            inputs,
            forward,
            reversed,
            refused,
            guards,
        } = counts;
        println!("{name} {counts:?}");
        writeln!(
            md,
            "| `{name}` | {inputs} | {forward} | {reversed} | {refused} | {guards} |"
        )?;
        let declared = cost::report(&direct.program)?;
        if i > 0 {
            json.push(',');
        }
        write!(
            json,
            r#"{{"program":"{name}","inputs":{inputs},"forward":{forward},"reversed":{reversed},"refused":{refused},"guards":{guards},"declared":{},"uniform_links":["#,
            declared.to_json()
        )?;
        writeln!(analysis, "\n## `{name}`\n")?;
        analysis.push_str(&declared.to_markdown().replacen(
            "# Spatial interconnect cost",
            "### Declared links",
            1,
        ));
        analysis.push_str("\n### Uniform link sweep · [I] UNCALIBRATED\n\n| Link | Words | Conversions | Energy (pJ) | Cumulative latency (ps) | Ceiling (M traversals/s) |\n|:---|---:|---:|---:|---:|---:|\n");
        for (j, kind) in LinkKind::ALL.into_iter().enumerate() {
            for channel in &mut direct.program.topology.channels {
                channel.link = kind;
            }
            let report = cost::report(&direct.program)?;
            assert_eq!(report.total_words, declared.total_words);
            let rate = ceiling(&report);
            assert!(rate.is_finite() && rate > 0.0);
            if j > 0 {
                json.push(',');
            }
            write!(
                json,
                r#"{{"link":"{}","ceiling_million_traversals_s":{rate},"cost":{}}}"#,
                kind.name(),
                report.to_json()
            )?;
            writeln!(
                analysis,
                "| `{}` | {} | {} | {} | {} | {rate:.3} |",
                kind.name(),
                report.total_words,
                report.total_conversions,
                report.total_pj,
                report.total_latency_ps
            )?;
        }
        json.push_str("]}");
    }
    json.push_str("]}\n");
    md.push_str(&analysis);
    std::fs::create_dir_all(&directory)?;
    std::fs::write(directory.join("spatial_ast_lower.json"), json)?;
    std::fs::write(directory.join("spatial_ast_lower.md"), md)?;
    Ok(())
}

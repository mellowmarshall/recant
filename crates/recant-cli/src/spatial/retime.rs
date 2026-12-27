use super::args::Args;
use crate::{exit::Exit, stages::fail};
use recant_mir::spatial::{SpatialProgram, SpatialState};
use recant_opt::spatial_retime::{Error, Timing, minimum_capacities, optimize};
use recant_syntax::render::string;
use std::fmt::Write;

fn reject(error: Error) -> Exit {
    match error {
        Error::Budget { minimum, available } => fail(
            Exit::Stop,
            format!("FIFO budget shortfall in words: minimum {minimum}, available {available}"),
        ),
        Error::SearchLimit { .. } | Error::Overflow => fail(Exit::Limit, error),
        Error::Mir(_) => fail(Exit::Stop, error),
        _ => fail(Exit::Internal, error),
    }
}

fn words(program: &SpatialProgram) -> usize {
    program.topology.channels.iter().map(|c| c.capacity).sum()
}

fn timing(t: Timing) -> String {
    format!(
        r#"{{"makespan_ps":{},"send_stalls":{},"stalls":{}}}"#,
        t.makespan_ps, t.send_stalls, t.stalls
    )
}

pub(super) fn render(
    program: &SpatialProgram,
    initial: &SpatialState,
    args: &Args,
) -> Result<String, Exit> {
    let budget = match args.budget {
        Some(n) => n,
        None => words(&minimum_capacities(program, initial).map_err(reject)?),
    };
    let result = optimize(program, initial, budget).map_err(reject)?;
    let minimum: usize = result.minimum.values().sum();
    let allocated = words(&result.optimized);
    let proof = result.proof;
    let roundtrip = proof.refused_pairs == 0;
    let mut channels = Vec::new();
    for (old, new) in program
        .topology
        .channels
        .iter()
        .zip(&result.optimized.topology.channels)
    {
        let name = &old.name;
        let (before, min, after) = (old.capacity, result.minimum[&old.id], new.capacity);
        channels.push(if args.json {
            format!(
                r#"{{"name":{},"before":{before},"minimum":{min},"after":{after}}}"#,
                string(name)
            )
        } else if args.markdown {
            format!("| {name} | {before} | {min} | {after} |")
        } else {
            format!("{name}  before {before}  minimum {min}  after {after}")
        });
    }
    if args.json {
        return Ok(format!(
            concat!(
                "{{\"schema\":\"recant.cli.spatial.retime.v1\",\"provenance\":\"[I] UNCALIBRATED\",",
                "\"budget\":{},\"minimum_words\":{},\"allocated_words\":{},\"channels\":[{}],",
                "\"before\":{},\"after\":{},\"forward_policies\":{},\"backward_pairs\":{},",
                "\"refused_pairs\":{},\"committed_words\":{},\"roundtrip\":{}}}\n"
            ),
            budget,
            minimum,
            allocated,
            channels.join(","),
            timing(result.before),
            timing(result.after),
            proof.forward_policies,
            proof.backward_pairs,
            proof.refused_pairs,
            proof.committed_words,
            roundtrip
        ));
    }
    let heading = if args.markdown { "# " } else { "" };
    let status = if roundtrip {
        "verified"
    } else {
        "blocked by commit horizon"
    };
    let mut out = format!(
        "{heading}Spatial retiming [I] UNCALIBRATED\n\nFIFO words  minimum {minimum}  budget {budget}  allocated {allocated}\n\n"
    );
    if args.markdown {
        out.push_str("| Channel | Before | Minimum | After |\n|---|---:|---:|---:|\n");
    }
    out.push_str(&channels.join("\n"));
    out.push_str("\n\n");
    for (when, t) in [("Before", result.before), ("After", result.after)] {
        let _ = writeln!(
            out,
            "- {when}  {} ps  {} send stalls  {} total stalls",
            t.makespan_ps, t.send_stalls, t.stalls
        );
    }
    let _ = writeln!(
        out,
        "\n{} schedules  {} inverse pairs  {} refused  roundtrip {status}",
        proof.forward_policies, proof.backward_pairs, proof.refused_pairs
    );
    Ok(out)
}

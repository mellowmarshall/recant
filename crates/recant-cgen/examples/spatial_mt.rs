#![doc = "Compile the C11 actor suite and write verification reports to an optional output directory."]

#[path = "spatial/fixtures.rs"]
mod fixtures;
#[path = "spatial_mt/native.rs"]
mod native;
#[path = "spatial_mt/verify.rs"]
mod verify;

use native::{Native, TSAN, available};
use recant_cgen::spatial_mt::emit_spatial_mt;
use recant_mir::spatial::ChannelOp;
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use verify::{REPEAT, cases, check_case};

const ASAN_UBSAN: &[&str] = &[
    "-O1",
    "-g",
    "-fsanitize=address,undefined",
    "-fno-sanitize-recover=all",
    "-fno-omit-frame-pointer",
];

fn main() -> std::io::Result<()> {
    let dir = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("scratch-cgen-spatial-mt"));
    let programs = cases();
    let mut md = format!(
        "# Spatial C11 actor verification\n\n\
        Each build uses `-std=c11 -pthread -Wall -Wextra -Werror -Wpedantic`. \
        Each region runs on one POSIX thread per traversal. \
        Each forward run and round trip repeats {REPEAT} times with shuffled launch orders. \
        The standalone inverse runs once.\n\n\
        The last state, FIFO contents, transfer logs, per-channel receipts and costs match MIR. \
        Every round trip checks all registers and slots. \
        Each configuration checks resident tokens, width overflow, live destinations and a full feedback loop in both directions. \
        A successful run requires empty standard error. Rejections require the exact diagnostic and exit code 1.\n\n\
        | Compiler | Options | Forward | Inverse | Round trips | Commit refusals | Deadlock exits |\n\
        |:---|:---|---:|---:|---:|---:|---:|\n"
    );
    let mut json =
        format!(r#"{{"schema":"recant.cgen.spatial_mt.v1","repeat":{REPEAT},"builds":["#);
    let mut builds = 0;
    let mut networks = String::new();
    for cc in ["gcc", "clang"] {
        let Ok(version) = Command::new(cc)
            .args(["-dumpfullversion", "-dumpversion"])
            .output()
        else {
            continue;
        };
        let version = String::from_utf8(version.stdout).unwrap();
        let version = version.trim();
        assert!(version.chars().all(|c| c.is_ascii_digit() || c == '.'));
        for flags in [&["-O0"][..], &["-O2"], &["-O3"], TSAN, ASAN_UBSAN] {
            if flags.len() > 1 && !available(cc, flags) {
                continue;
            }
            eprintln!("Checking {cc} {version} {}", flags.join(" "));
            if builds > 0 {
                json.push(',');
            }
            write!(
                json,
                r#"{{"compiler":"{cc}","version":"{version}","flags":{flags:?},"networks":["#
            )
            .unwrap();
            let mut reversible = 0;
            let mut deadlocks = 0;
            for (i, (name, p)) in programs.iter().enumerate() {
                let bin = Native::compile(&emit_spatial_mt(p).unwrap(), cc, flags).unwrap();
                let witness = check_case(&bin, name, p);
                let has_commit = p
                    .regions
                    .iter()
                    .flat_map(|r| &r.ops)
                    .any(|op| matches!(op, ChannelOp::Commit { .. }));
                reversible += usize::from(!has_commit);
                let deadlock = *name == "feedback";
                deadlocks += 2 * usize::from(deadlock);
                if i != 0 {
                    json.push(',');
                }
                write!(json, r#"{{"name":"{name}","commit_refused":{has_commit},"deadlock_checked":{deadlock},"witness":{witness}}}"#).unwrap();
                if builds == 0 {
                    let capacities = p
                        .topology
                        .channels
                        .iter()
                        .map(|c| c.capacity.to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    let steps = p.regions.iter().map(|r| r.ops.len()).sum::<usize>();
                    writeln!(
                        networks,
                        "| {name} | {} | {capacities} | {steps} |",
                        p.regions.len()
                    )
                    .unwrap();
                }
            }
            json.push_str("]}");
            builds += 1;
            let refused = (programs.len() - reversible) * 2;
            writeln!(
                md,
                "| {cc} {version} | `{}` | {} | {reversible} | {} | {refused} | {deadlocks} |",
                flags.join(" "),
                programs.len(),
                reversible * REPEAT as usize
            )
            .unwrap();
        }
    }
    assert!(builds > 0, "GCC or Clang required");
    json.push_str("]}\n");
    write!(md, "\nForward and inverse columns count networks. Round trips count iterations. \
        Both inverse modes refuse each irreversible network. The JSON witnesses include backpressure spins and \
        [I] UNCALIBRATED analytical link costs per traversal.\n\n\
        | Network | Threads per phase | FIFO capacities | Steps per phase |\n\
        |:---|---:|:---|---:|\n{networks}").unwrap();
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("spatial_mt.json"), json)?;
    fs::write(dir.join("spatial_mt.md"), md)
}

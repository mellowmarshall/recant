#![doc = "Build and verify standalone Law L13 networks. The optional argument is the report directory."]

#[path = "spatial/fixtures.rs"]
mod fixtures;
#[path = "spatial/native.rs"]
mod native;

use native::{LEVELS, Native};
use recant_mir::spatial::{SchedulePolicy, cost, exec_forward};
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;

fn main() -> std::io::Result<()> {
    let dir = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("scratch-cgen-spatial"));
    let compilers = native::compilers();
    let policies = SchedulePolicy::ALL.map(native::policy_name);
    let mut json = format!(
        r#"{{"schema":"recant.cgen.spatial.v1","compilers":{compilers:?},"levels":{LEVELS:?},"mir_policies":{policies:?},"issue_policies":{:?},"networks":["#,
        native::ISSUE_POLICIES
    );
    let mut md = format!(
        "# Spatial C99 verification\n\nStrict ISO C99 with {} at {}.\n\n\
        MIR policies in both directions are {}. Issue policies are {}.\n\n\
        Each network ran at every compiler and optimization level. Counts of policy checks are per build. MIR comparisons include issue order. \
        The issue matrix compares registers, queues, transfers and restoration across interleavings.\n\n\
        | Network | Steps | Native builds | Forward | Backward | MIR pairs | Issue pairs |\n\
        |:---|---:|---:|---:|---:|---:|---:|\n",
        compilers.join(" and "),
        LEVELS.join(", "),
        policies.join(", "),
        native::ISSUE_POLICIES.join(", ")
    );
    let mut details = String::new();
    for (i, (name, p)) in fixtures::suite().into_iter().enumerate() {
        let start = fixtures::initial(&p);
        let forward = exec_forward(&p, &start, SchedulePolicy::RoundRobin).unwrap();
        let reversible = forward.committed.is_empty();
        let mut builds = 0;
        let mut witness = String::new();
        let mut mir_pairs = 0;
        let mut issue_pairs = 0;
        for cc in &compilers {
            for level in LEVELS {
                let bin = Native::compile(&p, cc, &[level]);
                mir_pairs = native::verify(&bin, &p, &start);
                if builds == 0 {
                    witness = bin.success(&["--json", "--input", &native::input(&start)]);
                    assert_eq!(witness, native::expected(&p, &forward));
                }
                assert_eq!(mir_pairs, if reversible { 16 } else { 0 });
                if reversible {
                    issue_pairs = native::verify_issue_pairs(&bin, &p, &start);
                    assert_eq!(issue_pairs, 16);
                }
                builds += 1;
            }
        }
        let steps = forward.schedule.len();
        let backward = if reversible { "4/4" } else { "refused 4/4" };
        let pairs = if reversible {
            "16/16 | 16/16"
        } else {
            "n/a | n/a"
        };
        writeln!(
            md,
            "| {name} | {steps} | {builds} | 4/4 | {backward} | {pairs} |"
        )
        .unwrap();
        let costs = cost::report(&p).unwrap();
        let table = costs.to_markdown();
        writeln!(
            details,
            "\n## {name}\n\n[A] ANALYTICAL\n\n{}",
            table.split_once("\n\n").unwrap().1
        )
        .unwrap();
        if i > 0 {
            json.push(',');
        }
        write!(json,
            r#"{{"name":"{name}","builds":{builds},"reversible":{reversible},"mir_pairs_per_build":{mir_pairs},"issue_pairs_per_build":{issue_pairs},"round_robin":{witness}}}"#).unwrap();
    }
    json.push_str("]}\n");
    md.push_str(&details);
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("spatial_cgen.json"), json)?;
    fs::write(dir.join("spatial_cgen.md"), md)
}

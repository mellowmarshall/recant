#![doc = "Write all three stacks and six checked post-layout libraries to an optional output directory."]

use recant_layout::full_die_3d::{
    FullDie3d, PROVENANCE, Schedule, assemble_full_die_3d, benchmarks::canonical,
    render_floorplans, validate_spice_deck,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let dir = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/scratch-layout-full-die-3d"));
    if args.next().is_some() {
        return Err("expected at most one output directory".into());
    }
    let dies = canonical()
        .iter()
        .map(assemble_full_die_3d)
        .collect::<Result<Vec<_>, _>>()?;
    let mut names = BTreeSet::new();
    let mut spice = String::new();
    for die in &dies {
        for schedule in Schedule::BOTH {
            let deck = die.spice(schedule);
            for parsed in validate_spice_deck(die, schedule, &deck)? {
                if !names.insert(parsed.name.to_ascii_lowercase()) {
                    return Err("duplicate subcircuit in combined library".into());
                }
            }
            spice.push_str(&deck);
        }
    }
    let records = dies
        .iter()
        .map(FullDie3d::json)
        .collect::<Vec<_>>()
        .join(",\n");
    let json = format!(
        r#"{{"schema":"recant.layout.full_die_3d.batch.v1","provenance":"{PROVENANCE}","benchmarks":[{records}]}}"#
    );
    let markdown = dies
        .iter()
        .map(FullDie3d::markdown)
        .collect::<Vec<_>>()
        .join("\n");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("full_die_3d.json"), json)?;
    fs::write(dir.join("full_die_3d.md"), markdown)?;
    fs::write(dir.join("full_die_3d.svg"), render_floorplans(&dies))?;
    fs::write(dir.join("full_die_3d.sp"), spice)?;
    Ok(())
}

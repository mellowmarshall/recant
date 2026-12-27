#![doc = "Export four spatial link decks and their reports. Usage: spatial_links_signoff [DIR] [--run-ngspice]."]

use std::error::Error;
use std::fs;
use std::path::PathBuf;

use recant_spice::spatial_links::{
    LinkFabric, LinkSignoffVerdict, LinkSpec, evaluate_suite, suite_to_json, suite_to_markdown,
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut live = false;
    let mut directory = None;
    for arg in std::env::args_os().skip(1) {
        if arg == "--run-ngspice" && !live {
            live = true;
        } else if directory.is_none() && !arg.to_string_lossy().starts_with('-') {
            directory = Some(PathBuf::from(arg));
        } else {
            return Err("usage: spatial_links_signoff [DIR] [--run-ngspice]".into());
        }
    }
    let out = directory.unwrap_or_else(|| PathBuf::from("."));
    let suite = evaluate_suite(&LinkFabric::ALL.map(LinkSpec::nominal), live)?;
    fs::create_dir_all(&out)?;
    for (name, row) in &suite {
        fs::write(out.join(format!("{name}.cir")), &row.deck)?;
    }
    let markdown = suite_to_markdown(&suite);
    fs::write(out.join("spatial_links.json"), suite_to_json(&suite))?;
    fs::write(out.join("spatial_links.md"), &markdown)?;
    print!("{markdown}");
    if live
        && suite
            .values()
            .any(|row| row.verdict() != LinkSignoffVerdict::Pass)
    {
        return Err("spatial link signoff failed".into());
    }
    Ok(())
}

#![doc = "Run with one output directory to write both spatial SVGs, HTML5 page, and JSON telemetry."]

use recant_viz::spatial_dashboard::SpatialDashboard;
use std::{env, error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let (Some(dir), None) = (args.next(), args.next()) else {
        return Err("usage: spatial_dashboard OUTPUT_DIRECTORY".into());
    };
    let dir = PathBuf::from(dir);
    let result = SpatialDashboard::demo().render()?;
    fs::create_dir_all(&dir)?;
    for (name, contents) in [
        ("spatial_topo.svg", result.topo_svg),
        ("spatial_timeline.svg", result.timeline_svg),
        ("spatial_dashboard.html", result.html),
        ("spatial_summary.json", result.json),
    ] {
        fs::write(dir.join(name), contents)?;
    }
    Ok(())
}

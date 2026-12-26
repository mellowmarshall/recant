#![doc = "Run with one output directory to write both charts, the page and its telemetry."]

use recant_viz::signoff_dashboard::SignoffDashboard;
use std::{env, error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let (Some(dir), None) = (args.next(), args.next()) else {
        return Err("usage: signoff_dashboard OUTPUT_DIRECTORY".into());
    };
    let dir = PathBuf::from(dir);
    let result = SignoffDashboard::demo().render()?;
    fs::create_dir_all(&dir)?;
    for (name, contents) in [
        ("sobol_tornado.svg", result.sobol_svg),
        ("thermal_bifurcation.svg", result.thermal_svg),
        ("signoff_dashboard.html", result.html),
        ("signoff_summary.json", result.json),
    ] {
        fs::write(dir.join(name), contents)?;
    }
    Ok(())
}

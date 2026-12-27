#![doc = "Emit 4-link spatial interconnect JSON, Markdown, SVG, and SPICE signoff artifacts."]

use std::fs;
use std::path::PathBuf;

use recant_layout::spatial_links::benchmarks::edition_2028_3d_stack;
use recant_layout::spatial_links::{route_spatial_links, validate_spice_deck};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let dir = PathBuf::from(args.next().ok_or("expected an output directory")?);
    if args.next().is_some() {
        return Err("expected one output directory".into());
    }
    fs::create_dir_all(&dir)?;
    let spec = edition_2028_3d_stack();
    let assembly = route_spatial_links(&spec)?;
    let spice = assembly.spice();
    validate_spice_deck(&spice, assembly.links().len())?;
    fs::write(dir.join("spatial_links.json"), assembly.json())?;
    fs::write(dir.join("spatial_links.md"), assembly.markdown())?;
    fs::write(dir.join("spatial_links.svg"), assembly.svg())?;
    fs::write(dir.join("spatial_links.sp"), spice)?;
    Ok(())
}

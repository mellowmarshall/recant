#![doc = "Emit all canonical Edition 2028 stacks to a directory after binary and text readback."]

use recant_layout::full_die_3d::benchmarks::canonical;
use recant_layout::spatial_tapeout::{assemble, package};
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let dir = PathBuf::from(args.next().ok_or("expected an output directory")?);
    if args.next().is_some() {
        return Err("expected one output directory".into());
    }
    let dies = canonical()
        .iter()
        .map(assemble)
        .collect::<Result<Vec<_>, _>>()?;
    let files = package(&dies)?;
    fs::create_dir_all(&dir)?;
    for (name, data) in files {
        fs::write(dir.join(name), data)?;
    }
    Ok(())
}

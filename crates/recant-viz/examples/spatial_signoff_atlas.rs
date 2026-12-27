#![doc = "Export the Edition 2028 analytical dashboard to one directory."]

use recant_viz::spatial_signoff_atlas::{build_atlas, capture_canonical, export_dir};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let (Some(dir), None) = (args.next(), args.next()) else {
        return Err("usage: spatial_signoff_atlas OUTPUT_DIRECTORY".into());
    };
    let atlas = build_atlas(capture_canonical()?)?;
    export_dir(&atlas, dir)?;
    Ok(())
}

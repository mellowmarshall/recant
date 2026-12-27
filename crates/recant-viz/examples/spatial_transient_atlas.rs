#![doc = "Write the Edition 2028 spatial transient atlas to one output directory."]

use recant_viz::spatial_transient_atlas::Atlas;
use std::{env, error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let (Some(dir), None) = (args.next(), args.next()) else {
        return Err("usage: spatial_transient_atlas OUTPUT_DIRECTORY".into());
    };
    let dir = PathBuf::from(dir);
    let output = Atlas::capture(Default::default())?.render()?;
    fs::create_dir_all(&dir)?;
    for (name, svg) in output.svgs {
        fs::write(dir.join(name), svg)?;
    }
    fs::write(dir.join("spatial_transient_atlas.html"), output.html)?;
    fs::write(dir.join("spatial_transient_atlas.json"), output.json)?;
    Ok(())
}

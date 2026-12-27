#![doc = "Export the Edition 2028 clock and fabric matrix to one directory."]

use recant_netlist::spatial_bridges::{run_suite, suite_specs};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let dir = PathBuf::from(args.next().ok_or("expected an output directory")?);
    if args.next().is_some() {
        return Err("expected one output directory".into());
    }
    run_suite(&suite_specs())?.export(&dir)?;
    Ok(())
}

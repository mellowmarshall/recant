#![doc = "Write all three signoff packs to the supplied output directory."]

use std::fs;
use std::path::PathBuf;

use recant_layout::full_die::{Schedule, assemble_full_die, benchmarks};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let dir = PathBuf::from(args.next().ok_or("expected an output directory")?);
    if args.next().is_some() {
        return Err("expected one output directory".into());
    }
    fs::create_dir_all(&dir)?;
    for (stem, spec) in [
        ("full_die", benchmarks::fft8_q15()),
        ("adder", benchmarks::adder()),
        ("hetero_pipeline", benchmarks::hetero_pipeline()),
    ] {
        let die = assemble_full_die(&spec)?;
        fs::write(dir.join(format!("{stem}.json")), die.json())?;
        fs::write(dir.join(format!("{stem}.md")), die.markdown())?;
        fs::write(dir.join(format!("{stem}.svg")), die.svg())?;
        for schedule in Schedule::BOTH {
            fs::write(
                dir.join(format!("{stem}_{schedule:?}.sp")),
                die.spice(schedule),
            )?;
        }
    }
    Ok(())
}

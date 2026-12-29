use recant_em3d::{
    evaluate, export, optimize, solve_stack, solve_winding, sweep, thermal_validation, validate,
};
use serde::de::DeserializeOwned;
use serde_json::{from_reader, json};
use std::{
    env,
    error::Error,
    fs::File,
    io::{self, BufReader},
};

const USAGE: &str = "usage: recant-em3d export | validate JSON | thermal-validation | winding JSON | thermal JSON N | sweep HZ... | optimize HZ | evaluate JSON HZ";

fn read<T: DeserializeOwned>(path: &str) -> Result<T, Box<dyn Error>> {
    if path == "-" {
        Ok(from_reader(io::stdin().lock())?)
    } else {
        Ok(from_reader(BufReader::new(File::open(path)?))?)
    }
}

pub fn run() -> Result<(), Box<dyn Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let out = match args.as_slice() {
        [cmd] if cmd == "export" => export()?,
        [cmd, file] if cmd == "validate" => {
            let data = read(file)?;
            validate(&data)?;
            json!({
                "valid": true,
                "entries": 16
            })
        }
        [cmd] if cmd == "thermal-validation" => thermal_validation()?,
        [cmd, file] if cmd == "winding" => {
            let d = read(file)?;
            json!(solve_winding(&d)?)
        }
        [cmd, file, n] if cmd == "thermal" => {
            let d = read(file)?;
            json!(solve_stack(&d, n.parse()?)?)
        }
        [cmd, file, f] if cmd == "evaluate" => {
            let d = read(file)?;
            json!(evaluate(d, f.parse()?)?)
        }
        [cmd, f] if cmd == "optimize" => json!(optimize(f.parse()?)?),
        [cmd, frequencies @ ..] if cmd == "sweep" && !frequencies.is_empty() => {
            let hz = frequencies
                .iter()
                .map(|f| f.parse())
                .collect::<Result<Vec<_>, _>>()?;
            json!(sweep(&hz)?)
        }
        _ => return Err(USAGE.into()),
    };
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}

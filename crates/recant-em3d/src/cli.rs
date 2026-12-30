use recant_em3d::{
    Family, PlaneModel, ReferencePlane, evaluate, evaluate_with_plane, evaluate_with_plane_model,
    export, optimize, solve_stack, solve_winding, sweep, thermal_validation, validate,
};
use serde::de::DeserializeOwned;
use serde_json::{from_reader, json};
use std::{
    env,
    error::Error,
    fs::File,
    io::{self, BufReader},
};

const USAGE: &str = "usage: recant-em3d export | validate JSON | thermal-validation | winding JSON | thermal JSON N | sweep HZ... | optimize HZ | evaluate JSON HZ | qualify-planes | compare-planes";

fn compare_planes() -> Result<serde_json::Value, &'static str> {
    let mut rows = Vec::new();
    for f in [500e3, 1e6, 10e6, 50e6, 100e6, 500e6] {
        for search in optimize(f)? {
            let height_m = match search.family {
                Family::Package => 250e-6,
                Family::Pcb => 1.6e-3,
                _ => continue,
            };
            let keep_out = search.best.ok_or("no qualified spiral")?;
            for thickness_m in [10e-9, 1e-6, 35e-6] {
                let plane = ReferencePlane::SolidCopper {
                    height_m,
                    thickness_m,
                };
                let dodd_deeds =
                    evaluate_with_plane_model(keep_out.design, f, plane, PlaneModel::DoddDeeds)?;
                let leontovich = match evaluate_with_plane_model(
                    keep_out.design,
                    f,
                    plane,
                    PlaneModel::Leontovich,
                ) {
                    Ok(perf) => json!({ "status": "ok", "performance": perf }),
                    Err(err) => json!({ "status": "rejected", "error": err }),
                };
                rows.push(json!({
                    "family": search.family,
                    "f_hz": f,
                    "height_m": height_m,
                    "thickness_m": thickness_m,
                    "keep_out": keep_out,
                    "dodd_deeds": dodd_deeds,
                    "leontovich": leontovich
                }));
            }
        }
    }
    Ok(json!({ "rows": rows }))
}

fn qualify_planes() -> Result<serde_json::Value, &'static str> {
    let mut comparisons = Vec::new();
    for f in [10e6, 50e6, 100e6, 250e6, 500e6] {
        for search in optimize(f)? {
            let height_m = match search.family {
                Family::Package => 250e-6,
                Family::Pcb => 1.6e-3,
                _ => continue,
            };
            let keep_out = search.best.ok_or("no qualified spiral")?;
            let thickness_m = 35e-6;
            let plane = ReferencePlane::SolidCopper {
                height_m,
                thickness_m,
            };
            let solid = evaluate_with_plane(keep_out.design, f, plane)?;
            comparisons.push(json!({
                "family": search.family,
                "f_hz": f,
                "height_m": height_m,
                "thickness_m": thickness_m,
                "keep_out": keep_out,
                "solid_copper": solid
            }));
        }
    }
    Ok(json!({ "comparisons": comparisons }))
}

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
        [cmd] if cmd == "qualify-planes" => qualify_planes()?,
        [cmd] if cmd == "compare-planes" => compare_planes()?,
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

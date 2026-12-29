use crate::{
    Result, analyze, coils,
    raw::{JSON_LIMIT, Trace, read_bounded},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

const USAGE: &str = "recant-vlab analyze TRACE CASE.json | replay TRACES_OR_FILE [CASE.json] | check-interface-b CATALOG.json [ID] | self-check
Replay reads each NAME.npz or NAME.raw with NAME.json beside the trace or in the parent runs directory.
Exit 0 for all checks passed, 1 for a measured rejection, 2 for an input error.";

fn document(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&read_bounded(path, JSON_LIMIT)?)?)
}

fn one(path: &Path, case: Option<&Path>) -> Result<Value> {
    let mut config = path.with_extension("json");
    if case.is_none()
        && !config.try_exists()?
        && let Some(parent) = path.parent().and_then(Path::parent)
    {
        config = parent.join(config.file_name().ok_or("invalid trace path")?);
    }
    let input = document(case.unwrap_or(&config))?;
    analyze(&Trace::load(path)?, &input)
}

fn batch(dir: &Path) -> Result<Vec<Value>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("npz" | "raw")
        ) {
            files.push(path);
        }
    }
    if files.is_empty() {
        return Err("no waveform files".into());
    }
    files.sort();
    files
        .iter()
        .map(|p| one(p, None).map_err(|e| format!("{}: {e}", p.display()).into()))
        .collect()
}

fn self_check() -> Result<Value> {
    let mut catalog = recant_em3d::interface_b::export()?;
    let entries = coils::check(&catalog)?;
    let q = catalog["entries"][0]["q_eff"].as_f64().ok_or("missing Q")?;
    catalog["entries"][0]["q_eff"] = json!(q * 1.01);
    if coils::check(&catalog).is_ok()
        || crate::energy::closes(0., 1.)
        || crate::energy::closes(1., 0.)
    {
        return Err("failed rejection self-check".into());
    }
    Ok(json!({"passed":true,"entries":entries}))
}

#[doc = "Write JSON and return whether every measured case passed."]
pub fn run(args: &[String]) -> Result<bool> {
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["--help" | "-h"] => {
            println!("{USAGE}");
            return Ok(true);
        }
        ["self-check"] => self_check()?,
        ["check-interface-b", file] => {
            json!({"entries":coils::check(&document(Path::new(file))?)?,"passed":true})
        }
        ["check-interface-b", file, id] => {
            json!({"coil":coils::load(&document(Path::new(file))?,Some(id),27.)?,"passed":true})
        }
        ["analyze" | "replay", file, config] => one(Path::new(file), Some(Path::new(config)))?,
        ["replay", file] => {
            let path = PathBuf::from(file);
            if path.is_dir() {
                Value::Array(batch(&path)?)
            } else {
                one(&path, None)?
            }
        }
        _ => return Err(USAGE.into()),
    };
    let pass = result.as_array().map_or_else(
        || result["passed"] == true,
        |rows| rows.iter().all(|r| r["passed"] == true),
    );
    println!("{result}");
    Ok(pass)
}

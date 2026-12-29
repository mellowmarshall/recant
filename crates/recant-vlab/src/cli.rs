use crate::{
    Result, analyze, coils, lab_gate,
    raw::{JSON_LIMIT, Trace, read_bounded},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

const USAGE: &str = "recant-vlab analyze TRACE CASE.json [--lab-root DIR] [--allow-blocked] [--log-lab DIR [--run-id ID] [--reopen-reason TEXT]]
recant-vlab screen CASE.json --lab-root DIR
recant-vlab replay TRACES_OR_FILE [CASE.json] | check-interface-b CATALOG.json [ID] | self-check
Replay reads each NAME.npz or NAME.raw with NAME.json beside the trace or in the parent runs directory.
Exit 0 for all checks passed, 1 for a measured rejection or lab block, 2 for an input or lab error.";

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

fn take_value<'a>(
    flag: &str,
    inline: Option<&'a str>,
    rest: &mut std::slice::Iter<'a, &'a str>,
    slot: &mut Option<&'a str>,
) -> Result<()> {
    if slot.is_some() {
        return Err(format!("duplicate flag {flag}").into());
    }
    let value = match inline {
        Some(v) => v,
        None => match rest.next() {
            Some(&v) if !v.starts_with('-') => v,
            _ => return Err(format!("missing value for {flag}").into()),
        },
    };
    if value.trim().is_empty() {
        return Err(format!("empty value for {flag}").into());
    }
    *slot = Some(value);
    Ok(())
}

fn split_flag(arg: &str) -> (&str, Option<&str>) {
    arg.split_once('=')
        .map_or((arg, None), |(name, val)| (name, Some(val)))
}

fn run_screen(args: &[&str]) -> Result<Value> {
    let mut case_path: Option<&str> = None;
    let mut lab_root: Option<&str> = None;
    let mut it = args.iter();
    while let Some(&arg) = it.next() {
        if arg.starts_with('-') {
            let (flag, inline) = split_flag(arg);
            match flag {
                "--lab-root" => take_value("--lab-root", inline, &mut it, &mut lab_root)?,
                _ => return Err(format!("unknown or malformed flag {arg}").into()),
            }
        } else if case_path.is_none() {
            case_path = Some(arg);
        } else {
            return Err("unexpected extra argument for screen".into());
        }
    }
    let case_file = case_path.ok_or("screen requires CASE.json")?;
    let root = lab_root.ok_or("screen requires --lab-root DIR")?;
    let input = document(Path::new(case_file))?;
    let result = lab_gate::screen(Path::new(root), &input)?;
    let blocked = result["blocked"] == true;
    Ok(json!({
        "passed": !blocked,
        "blocked": blocked,
        "params_hash": result["params_hash"],
        "dead_cards": result["dead_cards"],
        "failed_runs": result["failed_runs"],
    }))
}

fn run_analyze(args: &[&str]) -> Result<Value> {
    let mut positional: Vec<&str> = Vec::new();
    let mut lab_root: Option<&str> = None;
    let mut allow_blocked = false;
    let mut log_lab: Option<&str> = None;
    let mut run_id: Option<&str> = None;
    let mut reopen_reason: Option<&str> = None;
    let mut it = args.iter();
    while let Some(&arg) = it.next() {
        if arg.starts_with('-') {
            let (flag, inline) = split_flag(arg);
            match flag {
                "--lab-root" => take_value("--lab-root", inline, &mut it, &mut lab_root)?,
                "--log-lab" => take_value("--log-lab", inline, &mut it, &mut log_lab)?,
                "--run-id" => take_value("--run-id", inline, &mut it, &mut run_id)?,
                "--reopen-reason" => {
                    take_value("--reopen-reason", inline, &mut it, &mut reopen_reason)?;
                }
                "--allow-blocked" => {
                    if inline.is_some() {
                        return Err("--allow-blocked does not take a value".into());
                    }
                    if allow_blocked {
                        return Err("duplicate flag --allow-blocked".into());
                    }
                    allow_blocked = true;
                }
                _ => return Err(format!("unknown or malformed flag {arg}").into()),
            }
        } else {
            positional.push(arg);
        }
    }
    let [trace_file, case_file] = positional.as_slice() else {
        return Err("analyze requires TRACE and CASE.json".into());
    };
    if allow_blocked && lab_root.is_none() {
        return Err("--allow-blocked requires --lab-root DIR".into());
    }
    if (run_id.is_some() || reopen_reason.is_some()) && log_lab.is_none() {
        return Err("--run-id and --reopen-reason require --log-lab DIR".into());
    }
    if lab_root.is_none() && log_lab.is_none() {
        return one(Path::new(trace_file), Some(Path::new(case_file)));
    }
    let input = document(Path::new(case_file))?;
    let mut screen_info = None;
    if let Some(root) = lab_root {
        let screened = lab_gate::screen(Path::new(root), &input)?;
        let blocked = screened["blocked"] == true;
        if blocked && !allow_blocked {
            let tag = lab_gate::extract_inputs(&input)?.tag;
            return Ok(json!({
                "tag": tag,
                "passed": false,
                "lab_blocked": true,
                "lab_screen": screened,
            }));
        }
        screen_info = Some((blocked, screened));
    }
    let mut report = analyze(&Trace::load(Path::new(trace_file))?, &input)?;
    if let Some((blocked, screened)) = screen_info {
        report["lab_blocked"] = json!(blocked);
        report["lab_screen"] = screened;
    }
    if let Some(dir) = log_lab {
        let id = match run_id {
            Some(id) => id.to_owned(),
            None => lab_gate::default_run_id(&input, &report)?,
        };
        let logged = lab_gate::log_verdict(
            Path::new(dir),
            &id,
            &input,
            &report,
            reopen_reason.is_some(),
            reopen_reason,
        )?;
        report["lab_log"] = json!({
            "run_id": logged["run"]["run_id"],
            "verdict": logged["run"]["verdict"],
            "params_hash": logged["run"]["params_hash"],
            "changed": logged["changed"],
        });
    }
    Ok(report)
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
        ["screen", rest @ ..] => run_screen(rest)?,
        ["analyze", rest @ ..] => run_analyze(rest)?,
        ["replay", file, config] => one(Path::new(file), Some(Path::new(config)))?,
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

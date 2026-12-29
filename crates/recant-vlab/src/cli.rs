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
recant-vlab replay TRACES_OR_FILE [CASE.json] [--lab-root DIR] [--allow-blocked]
recant-vlab check-interface-b CATALOG.json [ID] | self-check
Replay reads each NAME.npz or NAME.raw with NAME.json beside the trace or in the parent runs directory.
Exit 0 for all checks passed, 1 for a measured rejection or lab block, 2 for an input or lab error.";

fn document(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&read_bounded(path, JSON_LIMIT)?)?)
}

fn resolve_path(path: &Path) -> PathBuf {
    if path.is_relative()
        && let Ok(cwd) = std::env::current_dir()
    {
        return cwd.join(path);
    }
    path.to_path_buf()
}

fn resolve_case_path(trace: &Path, case: Option<&Path>) -> Result<PathBuf> {
    if let Some(path) = case {
        return Ok(path.to_path_buf());
    }
    let mut config = trace.with_extension("json");
    if !config.try_exists()?
        && let Some(parent) = trace.parent().and_then(Path::parent)
    {
        config = parent.join(config.file_name().ok_or("invalid trace path")?);
    }
    Ok(config)
}

fn variant_source(config: &Path, trace: &Path, explicit_case: bool) -> PathBuf {
    let resolved_case = resolve_path(config);
    if !explicit_case && recant_lab::virtual_lab_variant(&resolved_case).is_none() {
        resolve_path(trace)
    } else {
        resolved_case
    }
}

fn one(
    path: &Path,
    case: Option<&Path>,
    lab_root: Option<&Path>,
    allow_blocked: bool,
) -> Result<Value> {
    let config = resolve_case_path(path, case)?;
    let input = document(&config)?;
    let Some(root) = lab_root else {
        return analyze(&Trace::load(path)?, &input);
    };
    let variant_path = variant_source(&config, path, case.is_some());
    let screened = lab_gate::screen(root, &input, Some(&variant_path))?;
    let blocked = screened["blocked"] == true;
    if blocked && !allow_blocked {
        let tag = lab_gate::extract_inputs(&input, Some(&variant_path))?.tag;
        return Ok(json!({
            "tag": tag,
            "passed": false,
            "lab_blocked": true,
            "lab_screen": screened,
        }));
    }
    let mut report = analyze(&Trace::load(path)?, &input)?;
    report["lab_blocked"] = json!(blocked);
    report["lab_screen"] = screened;
    Ok(report)
}

fn batch(dir: &Path, lab_root: Option<&Path>, allow_blocked: bool) -> Result<Vec<Value>> {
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
        .map(|p| {
            one(p, None, lab_root, allow_blocked)
                .map_err(|e| format!("{}: {e}", p.display()).into())
        })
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
    let case_resolved = resolve_path(Path::new(case_file));
    let input = document(Path::new(case_file))?;
    let result = lab_gate::screen(Path::new(root), &input, Some(&case_resolved))?;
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
        return one(
            Path::new(trace_file),
            Some(Path::new(case_file)),
            None,
            false,
        );
    }
    let case_resolved = resolve_path(Path::new(case_file));
    let input = document(Path::new(case_file))?;
    let mut screen_info = None;
    if let Some(root) = lab_root {
        let screened = lab_gate::screen(Path::new(root), &input, Some(&case_resolved))?;
        let blocked = screened["blocked"] == true;
        if blocked && !allow_blocked {
            let tag = lab_gate::extract_inputs(&input, Some(&case_resolved))?.tag;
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
            None => lab_gate::default_run_id(&input, &report, Some(&case_resolved))?,
        };
        let logged = lab_gate::log_verdict(
            Path::new(dir),
            &id,
            &input,
            Some(&case_resolved),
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

fn run_replay(args: &[&str]) -> Result<Value> {
    let mut positional: Vec<&str> = Vec::new();
    let mut lab_root: Option<&str> = None;
    let mut allow_blocked = false;
    let mut it = args.iter();
    while let Some(&arg) = it.next() {
        if arg.starts_with('-') {
            let (flag, inline) = split_flag(arg);
            match flag {
                "--lab-root" => take_value("--lab-root", inline, &mut it, &mut lab_root)?,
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
    if allow_blocked && lab_root.is_none() {
        return Err("--allow-blocked requires --lab-root DIR".into());
    }
    let root = lab_root.map(Path::new);
    match positional.as_slice() {
        [target] => {
            let path = Path::new(target);
            if path.is_dir() {
                Ok(Value::Array(batch(path, root, allow_blocked)?))
            } else {
                one(path, None, root, allow_blocked)
            }
        }
        [target, case_file] => {
            let path = Path::new(target);
            if path.is_dir() {
                return Err("replay with CASE.json requires a trace file".into());
            }
            one(path, Some(Path::new(case_file)), root, allow_blocked)
        }
        _ => Err("replay requires TRACES_OR_FILE [CASE.json]".into()),
    }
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
        ["replay", rest @ ..] => run_replay(rest)?,
        _ => return Err(USAGE.into()),
    };
    let pass = result.as_array().map_or_else(
        || result["passed"] == true,
        |rows| rows.iter().all(|r| r["passed"] == true),
    );
    println!("{result}");
    Ok(pass)
}

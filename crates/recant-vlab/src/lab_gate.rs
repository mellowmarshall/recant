use crate::case::Case;
use recant_lab::{
    check_retry, compute_params_hash, log_run_strict, validate_reopen_reason, virtual_lab_params,
    virtual_lab_variant,
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fmt, fs, fs::File, io::ErrorKind, path::Path};

#[doc = "Stderr notice emitted when lab.db is absent in an existing empty store directory."]
pub const MISSING_LAB_NOTICE: &str =
    "No workspace lab.db found. Virtual lab will skip lab retry screening.";

const MIRRORS: [&str; 3] = ["lab_runs.jsonl", "lab_cards.jsonl", "lab_edges.jsonl"];
const SIDECARS: [&str; 3] = ["lab.db-wal", "lab.db-shm", "lab.db-journal"];

#[derive(Debug)]
#[doc = "Fail-closed error from virtual-lab research memory screening or verdict logging."]
pub enum LabGateError {
    #[doc = "Missing lab.db with populated, invalid, unreadable mirrors, cards, or orphaned sidecars."]
    MissingDbWithMirrors(String),
    #[doc = "Nonexistent or invalid lab root, corrupt lab.db, or unreadable mirror."]
    CorruptOrUnreadableStore(String),
    #[doc = "Malformed virtual-lab case, tags, run ID, or verdict report."]
    InvalidInput(String),
    #[doc = "Write blocked by an active DEAD card, prior FAIL run, or existing failed run_id without a valid reopen reason."]
    BlockedWrite(String),
}

impl fmt::Display for LabGateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingDbWithMirrors(s)
            | Self::CorruptOrUnreadableStore(s)
            | Self::InvalidInput(s)
            | Self::BlockedWrite(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for LabGateError {}

#[doc = "Deterministic screening inputs extracted from a virtual-lab case document."]
pub struct ScreenInputs {
    #[doc = "Research memory domain, defaulting to virtual-lab."]
    pub domain: String,
    #[doc = "Process design kit identifier, defaulting to gf180."]
    pub pdk: String,
    #[doc = "Process corner label."]
    pub corner: String,
    #[doc = "Case tag label."]
    pub tag: String,
    #[doc = "Canonical normalized Engine 4 parameter map matching recant-lab ingest."]
    pub params: Value,
    #[doc = "Explicit screening tags."]
    pub tags: Vec<String>,
}

type GateResult<T> = Result<T, LabGateError>;
use LabGateError::{BlockedWrite, CorruptOrUnreadableStore, InvalidInput, MissingDbWithMirrors};

fn missing(why: &str) -> LabGateError {
    MissingDbWithMirrors(format!(
        "lab screening failed: lab.db missing and {why}, run recant-lab rebuild"
    ))
}

fn opt_str(doc: &Value, key: &str, default: &str) -> GateResult<String> {
    match doc.get(key) {
        None | Some(Value::Null) => Ok(default.into()),
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.trim().into()),
        _ => Err(InvalidInput(format!("invalid {key}"))),
    }
}

fn parse_tags(doc: &Value) -> GateResult<Vec<String>> {
    let raw: Vec<&str> = match doc.get("tags") {
        None | Some(Value::Null) => return Ok(vec![]),
        Some(Value::String(s)) => s.split(',').collect(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| {
                v.as_str()
                    .ok_or_else(|| InvalidInput("invalid tags".into()))
            })
            .collect::<GateResult<_>>()?,
        Some(_) => return Err(InvalidInput("invalid tags".into())),
    };
    let mut seen = BTreeSet::new();
    Ok(raw
        .into_iter()
        .map(str::trim)
        .filter(|t| !t.is_empty() && seen.insert(t.to_lowercase()))
        .map(str::to_owned)
        .collect())
}

#[doc = "Extract deterministic domain, PDK, corner, canonical Engine 4 params, and tags from a case JSON."]
pub fn extract_inputs(case_json: &Value, case_path: Option<&Path>) -> GateResult<ScreenInputs> {
    if !case_json.is_object() {
        return Err(InvalidInput("expected case object".into()));
    }
    let wrapped = case_json.get("case").is_some();
    let settings = case_json.get("case").unwrap_or(case_json);
    let case =
        Case::parse(settings.clone()).map_err(|e| InvalidInput(format!("invalid case: {e}")))?;
    let (domain, pdk, tags) = if wrapped {
        (
            opt_str(case_json, "domain", "virtual-lab")?,
            opt_str(case_json, "pdk", "gf180")?,
            parse_tags(case_json)?,
        )
    } else {
        ("virtual-lab".into(), "gf180".into(), vec![])
    };
    let variant = case_path.and_then(virtual_lab_variant);
    let params = virtual_lab_params(case_json, variant.as_deref())
        .map_err(|e| InvalidInput(format!("{e:#}")))?;
    Ok(ScreenInputs {
        domain,
        pdk,
        corner: case.corner,
        tag: case.tag,
        params,
        tags,
    })
}

fn check_missing_mirrors(root: &Path) -> GateResult<()> {
    for name in MIRRORS {
        let p = root.join(name);
        match p.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Ok(m)
                if m.is_file()
                    && m.len() == 0
                    && fs::metadata(&p).is_ok_and(|fm| fm.is_file() && fm.len() == 0)
                    && File::open(&p).is_ok() => {}
            _ => return Err(missing(&format!("{name} is populated or unreadable"))),
        }
    }
    for name in SIDECARS {
        let p = root.join(name);
        match p.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            _ => return Err(missing(&format!("orphaned {name} is present"))),
        }
    }
    let cards = root.join("cards");
    match cards.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Ok(m) if m.is_dir() => {
            let err = |_| missing("cards/ is unreadable");
            for entry in fs::read_dir(&cards).map_err(err)? {
                if entry.map_err(err)?.path().extension() == Some("json".as_ref()) {
                    return Err(missing("cards/*.json is populated"));
                }
            }
            Ok(())
        }
        _ => Err(missing("cards/ is invalid or unreadable")),
    }
}

#[doc = "Screen a virtual-lab case JSON in-process against an existing recant-lab root directory."]
pub fn screen(root: &Path, case_json: &Value, case_path: Option<&Path>) -> GateResult<Value> {
    let inputs = extract_inputs(case_json, case_path)?;
    let fail = |e: String| CorruptOrUnreadableStore(format!("lab screening failed: {e}"));
    match root.symlink_metadata() {
        Err(e) => return Err(fail(format!("{}: {e}", root.display()))),
        Ok(m) if m.is_dir() || (m.is_symlink() && fs::metadata(root).is_ok_and(|t| t.is_dir())) => {
        }
        Ok(_) => return Err(fail("lab root is not a directory".into())),
    }
    let lock = root.join(".lab.lock");
    match lock.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Ok(m) if m.is_file() && fs::metadata(&lock).is_ok_and(|fm| fm.is_file()) => {}
        Ok(_) => return Err(fail(format!("{} is not a regular file", lock.display()))),
        Err(e) => return Err(fail(format!("{}: {e}", lock.display()))),
    }
    let db = root.join("lab.db");
    match db.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            check_missing_mirrors(root)?;
            eprintln!("{MISSING_LAB_NOTICE}");
            let h =
                compute_params_hash(&inputs.params).map_err(|e| InvalidInput(format!("{e:#}")))?;
            Ok(json!({"blocked":false,"params_hash":h,"dead_cards":[],"failed_runs":[]}))
        }
        Err(e) => Err(fail(format!("{}: {e}", db.display()))),
        Ok(m) if !m.is_file() => Err(fail(format!("{} is not a regular file", db.display()))),
        Ok(_) => check_retry(root, &inputs.domain, &inputs.params, &inputs.tags)
            .map_err(|e| fail(format!("{e:#}"))),
    }
}

fn slug(raw: &str, fallback: &str) -> String {
    let lower = raw.to_lowercase();
    let parts: Vec<_> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        fallback.into()
    } else {
        parts.join("-")
    }
}

#[doc = "Derive a deterministic run_id from a case JSON and measured report."]
pub fn default_run_id(
    case_json: &Value,
    report_json: &Value,
    case_path: Option<&Path>,
) -> GateResult<String> {
    let inputs = extract_inputs(case_json, case_path)?;
    let prefix = slug(&inputs.tag, "case");
    let params_hash =
        compute_params_hash(&inputs.params).map_err(|e| InvalidInput(format!("{e:#}")))?;
    let hash = match report_json["settings_sha256"].as_str() {
        Some(s) if s.len() >= 12 && s.bytes().all(|b| b.is_ascii_hexdigit()) => s[..12].to_owned(),
        _ => params_hash[..12].to_owned(),
    };
    match inputs.params.get("netlist_variant").and_then(Value::as_str) {
        Some(variant) => {
            let v = slug(variant, "variant");
            let vhash = &params_hash[..8];
            Ok(format!("vlab-{v}-{vhash}-{prefix}-{hash}"))
        }
        None => Ok(format!("vlab-{prefix}-{hash}")),
    }
}

fn extract_metrics(report: &Value, passed: bool) -> Value {
    let mut m = json!({"passed": passed});
    for k in ["endurance_verified", "tank_stable"] {
        if let Some(v) = report[k].as_bool() {
            m[k] = json!(v);
        }
    }
    if let Some(c) = report["window_cycles"].as_u64() {
        m["window_cycles"] = json!(c);
    }
    for k in ["residual_pct", "residual_bat_pct"] {
        if let Some(v) = report["energy"][k]
            .as_f64()
            .or_else(|| report["stability"][k].as_f64())
            .filter(|x| x.is_finite())
        {
            m[k] = json!(v);
        }
    }
    m
}

#[doc = "Persist a measured virtual-lab verdict atomically under one recant-lab store lock."]
pub fn log_verdict(
    root: &Path,
    run_id: &str,
    case_json: &Value,
    case_path: Option<&Path>,
    report_json: &Value,
    force: bool,
    reopen_reason: Option<&str>,
) -> GateResult<Value> {
    let run_id = run_id.trim();
    if run_id.is_empty() || run_id.contains(['\n', '\r', '\0']) {
        return Err(InvalidInput("invalid run_id".into()));
    }
    let passed = report_json["passed"]
        .as_bool()
        .ok_or_else(|| InvalidInput("missing passed".into()))?;
    let reason = match (force, reopen_reason) {
        (true, Some(r)) => {
            Some(validate_reopen_reason(r).map_err(|e| BlockedWrite(format!("{e:#}")))?)
        }
        (true, None) => return Err(BlockedWrite("force requires reopen_reason".into())),
        (false, Some(_)) => return Err(InvalidInput("reopen_reason requires force=true".into())),
        (false, None) => None,
    };
    let inputs = extract_inputs(case_json, case_path)?;
    let verdict = if passed { "PASS" } else { "FAIL" };
    let notes = format!("recant-vlab {} ({verdict})", inputs.tag);
    let raw = json!({
        "run_id": run_id,
        "engine": "engine4-virtual-lab",
        "domain": inputs.domain,
        "pdk": inputs.pdk,
        "corner": inputs.corner,
        "params": inputs.params,
        "metrics": extract_metrics(report_json, passed),
        "verdict": verdict,
        "notes": notes,
    });
    log_run_strict(root, raw, &inputs.tags, reason.as_deref()).map_err(|e| {
        let msg = format!("{e:#}");
        if msg.contains("refusing to log")
            || msg.contains("refusing to weaken")
            || msg.contains("reopen condition")
        {
            BlockedWrite(msg)
        } else if msg.contains("lab.db missing with") {
            MissingDbWithMirrors(msg)
        } else {
            CorruptOrUnreadableStore(format!("lab logging failed: {msg}"))
        }
    })
}

use crate::case::Case;
use recant_lab::{RetryScreen, check_retry, compute_params_hash, log_run, normalize_params};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fmt, fs, fs::File, io::ErrorKind, path::Path};

/// Stderr notice emitted when `lab.db` is absent and mirrors are empty or absent.
pub const MISSING_LAB_NOTICE: &str =
    "No workspace lab.db found. Virtual lab will skip lab retry screening.";

const MIRRORS: [&str; 3] = ["lab_runs.jsonl", "lab_cards.jsonl", "lab_edges.jsonl"];
const PLACEHOLDERS: &str =
    "placeholder unknown fixme never false true empty none null tbd todo na n/a nil";

/// Fail-closed error from virtual-lab research memory screening or verdict logging.
#[derive(Debug)]
pub enum LabGateError {
    /// Missing `lab.db` with populated, invalid, or unreadable mirrors.
    MissingDbWithMirrors(String),
    /// Corrupt `lab.db` or missing, unreadable, or out-of-sync mirror.
    CorruptOrUnreadableStore(String),
    /// Malformed virtual-lab case, tags, run ID, or verdict report.
    InvalidInput(String),
    /// Write blocked by an active `DEAD` card or prior `FAIL` run without a reopen reason.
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

/// Deterministic screening inputs extracted from a virtual-lab case document.
pub struct ScreenInputs {
    /// Research memory domain, defaulting to `virtual-lab`.
    pub domain: String,
    /// Process design kit identifier, defaulting to `gf180`.
    pub pdk: String,
    /// Process corner label.
    pub corner: String,
    /// Case tag label.
    pub tag: String,
    /// Canonical normalized operating parameter map.
    pub params: Value,
    /// Explicit screening tags.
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

/// Extract deterministic domain, PDK, corner, canonical params, and tags from a case JSON.
pub fn extract_inputs(case_json: &Value) -> GateResult<ScreenInputs> {
    if !case_json.is_object() {
        return Err(InvalidInput("expected case object".into()));
    }
    let domain = opt_str(case_json, "domain", "virtual-lab")?;
    let pdk = opt_str(case_json, "pdk", "gf180")?;
    let tags = parse_tags(case_json)?;
    let mut settings = case_json.get("case").unwrap_or(case_json).clone();
    if case_json.get("case").is_none()
        && let Some(m) = settings.as_object_mut()
    {
        m.retain(|k, _| !matches!(k.as_str(), "domain" | "pdk" | "tags"));
    }
    let case = Case::parse(settings).map_err(|e| InvalidInput(format!("invalid case: {e}")))?;
    let temp_c = case
        .resolved_temp_c()
        .map_err(|e| InvalidInput(e.to_string()))?;
    let mut raw = serde_json::to_value(&case).map_err(|e| InvalidInput(e.to_string()))?;
    let map = raw.as_object_mut().unwrap();
    map.retain(|k, _| !matches!(k.as_str(), "tag" | "coil_json" | "temp"));
    map.insert("pdk".into(), json!(pdk));
    map.insert("f_hz".into(), json!(case.freq_hz));
    if let Some(t) = temp_c {
        map.insert("temp_c".into(), json!(t));
    }
    if let Some(id) = &case.coil_id {
        map.insert("coil_id".into(), json!(id));
        map.insert("resonator".into(), json!(id));
    }
    let params = normalize_params(&raw).map_err(|e| InvalidInput(format!("{e:#}")))?;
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
            Ok(m) if m.is_file() && m.len() == 0 && File::open(&p).is_ok() => {}
            _ => return Err(missing(&format!("{name} is populated or unreadable"))),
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

fn screen_inputs(root: &Path, inputs: &ScreenInputs, notice: bool) -> GateResult<Value> {
    let fail = |e: String| CorruptOrUnreadableStore(format!("lab screening failed: {e}"));
    match root.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(fail(format!("{}: {e}", root.display()))),
        Ok(m) if m.is_dir() || (m.is_symlink() && fs::metadata(root).is_ok_and(|t| t.is_dir())) => {
        }
        Ok(_) => return Err(fail("lab root is not a directory".into())),
    }
    let db = root.join("lab.db");
    match db.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            check_missing_mirrors(root)?;
            if notice {
                eprintln!("{MISSING_LAB_NOTICE}");
            }
            let h =
                compute_params_hash(&inputs.params).map_err(|e| InvalidInput(format!("{e:#}")))?;
            Ok(json!({"blocked":false,"params_hash":h,"dead_cards":[],"failed_runs":[]}))
        }
        Err(e) => Err(fail(format!("{}: {e}", db.display()))),
        Ok(_) => {
            for (i, name) in MIRRORS.iter().enumerate() {
                let p = root.join(name);
                let ok = match p.symlink_metadata() {
                    Err(e) if i == 2 && e.kind() == ErrorKind::NotFound => true,
                    Ok(m) => m.is_file() && File::open(&p).is_ok(),
                    Err(_) => false,
                };
                if !ok {
                    return Err(fail(format!(
                        "{name} missing or unreadable, run recant-lab rebuild"
                    )));
                }
            }
            RetryScreen::open(&db).map_err(|e| fail(format!("{e:#}")))?;
            check_retry(root, &inputs.domain, &inputs.params, &inputs.tags)
                .map_err(|e| fail(format!("{e:#}")))
        }
    }
}

/// Screen a virtual-lab case JSON in-process against a `recant-lab` root directory.
pub fn screen(root: &Path, case_json: &Value) -> GateResult<Value> {
    screen_inputs(root, &extract_inputs(case_json)?, true)
}

/// Derive a deterministic `run_id` from a case JSON and measured report.
pub fn default_run_id(case_json: &Value, report_json: &Value) -> GateResult<String> {
    let inputs = extract_inputs(case_json)?;
    let lower = inputs.tag.to_lowercase();
    let tag: Vec<_> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    let prefix = if tag.is_empty() {
        "case".into()
    } else {
        tag.join("-")
    };
    let hash = match report_json["settings_sha256"].as_str() {
        Some(s) if s.len() >= 12 && s.bytes().all(|b| b.is_ascii_hexdigit()) => s[..12].into(),
        _ => compute_params_hash(&inputs.params).map_err(|e| InvalidInput(format!("{e:#}")))?[..12]
            .to_owned(),
    };
    Ok(format!("vlab-{prefix}-{hash}"))
}

fn meaningful_reason(value: &str) -> GateResult<String> {
    let cleaned: String = value.chars().filter(|c| !c.is_control()).collect();
    let compact: String = cleaned
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_' | '.'))
        .collect();
    if cleaned.chars().filter(|c| c.is_alphanumeric()).count() < 8
        || PLACEHOLDERS.split_whitespace().any(|p| p == compact)
    {
        return Err(BlockedWrite(
            "reopen reason requires >= 8 alphanumeric non-placeholder chars".into(),
        ));
    }
    Ok(cleaned.trim().into())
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

/// Persist a measured virtual-lab verdict into a `recant-lab` store in-process.
pub fn log_verdict(
    root: &Path,
    run_id: &str,
    case_json: &Value,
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
        (true, Some(r)) => Some(meaningful_reason(r)?),
        (true, None) => return Err(BlockedWrite("force requires reopen_reason".into())),
        (false, Some(_)) => return Err(InvalidInput("reopen_reason requires force=true".into())),
        (false, None) => None,
    };
    let inputs = extract_inputs(case_json)?;
    let prior = screen_inputs(root, &inputs, false)?;
    let pick = |f: &str, k: &str| -> Vec<&str> {
        prior[f]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v[k].as_str())
            .collect()
    };
    let (cards, runs) = (pick("dead_cards", "card_id"), pick("failed_runs", "run_id"));
    let other: Vec<_> = runs.iter().copied().filter(|&id| id != run_id).collect();
    let has_block = !cards.is_empty() || !other.is_empty();
    if has_block && !force {
        return Err(BlockedWrite(format!(
            "refusing to log {run_id}: blocked by DEAD {cards:?} and FAIL {other:?}; pass --reopen-reason"
        )));
    }
    let verdict = if passed { "PASS" } else { "FAIL" };
    let mut notes = format!("recant-vlab {} ({verdict})", inputs.tag);
    if let Some(r) = &reason
        && has_block
        && !(runs.contains(&run_id) && passed)
    {
        notes.push_str(&format!(" [reopened: {r}]"));
    }
    let raw = json!({
        "run_id": run_id, "engine": "engine4-virtual-lab", "domain": inputs.domain,
        "pdk": inputs.pdk, "corner": inputs.corner, "params": inputs.params,
        "metrics": extract_metrics(report_json, passed), "verdict": verdict, "notes": notes,
    });
    log_run(root, raw, &inputs.tags, reason.as_deref()).map_err(|e| {
        let msg = format!("{e:#}");
        if msg.contains("refusing to weaken") || msg.contains("reopen condition") {
            BlockedWrite(msg)
        } else {
            CorruptOrUnreadableStore(format!("lab logging failed: {msg}"))
        }
    })
}

use crate::guard::Update;
use crate::normalize::text;
use crate::schema::{TABLES, Table};
use crate::store::Store;
use crate::{catalog, engine1, engine3, reports};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs::{self, File};
use std::path::{Component, Path, PathBuf};

pub struct Source<'a> {
    pub root: &'a Path,
    pub host: String,
    pub runs: Vec<Value>,
    skipped: Vec<PathBuf>,
}

pub fn slug(name: &str) -> String {
    let s = name
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if s.is_empty() { "item".into() } else { s }
}

pub fn files(dir: &Path, ext: &str, depth: usize) -> Result<Vec<PathBuf>> {
    let mut result = vec![];
    if !dir.try_exists()? {
        return Ok(result);
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() && depth > 0 {
            result.extend(files(&path, ext, depth - 1)?);
        } else if path.extension().is_some_and(|e| e == ext) && path.is_file() {
            result.push(path);
        }
    }
    result.sort();
    Ok(result)
}

pub fn select(data: &Value, fields: &[&str]) -> Value {
    let mut result = json!({});
    for key in fields {
        if !data[*key].is_null() {
            result[*key] = data[*key].clone();
        }
    }
    result
}

pub fn compact(data: &Value) -> Value {
    let mut out = json!({});
    if let Some(items) = data.as_array() {
        out["record_count"] = items.len().into();
    }
    for (k, v) in data.as_object().into_iter().flatten() {
        if out.as_object().unwrap().len() >= 12 {
            break;
        }
        if v.is_number() || v.is_boolean() || v.as_str().is_some_and(|s| s.chars().count() <= 80) {
            out[k] = v.clone();
        } else if let Some(m) = v.as_object() {
            for (key, value) in m {
                if out.as_object().unwrap().len() >= 12 {
                    break;
                }
                if value.is_number() || value.is_boolean() {
                    out[format!("{k}.{key}")] = value.clone();
                }
            }
        }
    }
    out
}

fn virtual_lab_variant_from_path(path: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for comp in path.parent()?.components() {
        match comp {
            Component::Normal(s) => {
                if let Some(name) = s.to_str() {
                    parts.push(name);
                }
            }
            Component::ParentDir => {
                parts.pop();
            }
            _ => {}
        }
    }
    if let Some(idx) = parts
        .windows(2)
        .rposition(|w| w == ["sim-engine4-virtual-lab", "runs"])
    {
        if let Some(first) = parts.get(idx + 2) {
            return first.starts_with("invalid_").then(|| (*first).to_owned());
        }
        return path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|name| name.starts_with("invalid_"))
            .map(str::to_owned);
    }
    match parts.last().copied() {
        Some(dir) if dir.starts_with("invalid_") => Some(dir.to_owned()),
        Some("traces") => parts
            .iter()
            .rev()
            .nth(1)
            .copied()
            .filter(|dir| dir.starts_with("invalid_"))
            .map(str::to_owned),
        _ => None,
    }
}

#[doc = "Derive an Engine 4 netlist_variant from the run layout or immediate invalid_* directory."]
pub fn virtual_lab_variant(path: &Path) -> Option<String> {
    if let Some(variant) = virtual_lab_variant_from_path(path) {
        return Some(variant);
    }
    let parent = path.parent()?;
    let canon_parent = if parent.as_os_str().is_empty() {
        fs::canonicalize(".").ok()?
    } else {
        fs::canonicalize(parent).ok()?
    };
    let resolved = match path.file_name() {
        Some(name) => canon_parent.join(name),
        None => canon_parent,
    };
    virtual_lab_variant_from_path(&resolved)
}

#[doc = "Extract and normalize Engine 4 virtual-lab parameters identically to program ingest."]
pub fn virtual_lab_params(case_doc: &Value, variant: Option<&str>) -> Result<Value> {
    let mut case = case_doc.get("case").unwrap_or(case_doc).clone();
    ensure!(case.is_object(), "virtual-lab case must be an object");
    if let Some(first) = variant.filter(|s| s.starts_with("invalid_")) {
        case["netlist_variant"] = first.into();
    }
    crate::normalize_params(&case)
}

impl Source<'_> {
    pub fn load(&mut self, path: &Path, limited: bool) -> Result<Option<Value>> {
        if !path.try_exists()? {
            return Ok(None);
        }
        let meta = path.metadata()?;
        if !meta.is_file() || (limited && meta.len() > 2_000_000) {
            return Ok(None);
        }
        let v = File::open(path)
            .ok()
            .and_then(|f| serde_json::from_reader(f).ok());
        if v.is_none() {
            self.skipped.push(path.to_owned());
        }
        Ok(v)
    }

    fn engine4(&mut self) -> Result<()> {
        let dir = self.root.join("sim-engine4-virtual-lab/runs");
        for path in files(&dir, "json", usize::MAX)? {
            let Some(data) = self.load(&path, true)? else {
                continue;
            };
            if !data["case"].is_object() {
                continue;
            }
            let rel = path.strip_prefix(&dir)?.with_extension("");
            let name = rel.to_string_lossy();
            let variant = virtual_lab_variant(&path);
            let params = virtual_lab_params(&data, variant.as_deref())?;
            let mut metrics = select(
                &data,
                &[
                    "started",
                    "launch_pulse",
                    "cycles_seen",
                    "freq_MHz",
                    "slips",
                ],
            );
            for (section, keys) in [
                ("energy", ["source_battery_fJ", "ports_core_fJ"]),
                ("logic", ["word_errors", "bad_rails"]),
            ] {
                for k in keys {
                    if !data[section][k].is_null() {
                        metrics[k] = data[section][k].clone();
                    }
                }
            }
            let mut notes = format!("Engine 4 Virtual Lab run {name}");
            let error = text(&data, "error");
            if !error.is_empty() {
                metrics["error"] = error.chars().take(240).collect::<String>().into();
                notes.push_str(": ");
                notes.extend(error.chars().take(180));
            }
            self.runs.push(json!({
                "run_id":format!("e4-{}",slug(&name)),"host":self.host,"engine":"engine4-virtual-lab",
                "domain":"virtual-lab","pdk":"gf180","corner":data["case"]["corner"],"params":params,
                "metrics":metrics,"verdict":if data["passed"]==true {"PASS"} else {"FAIL"},
                "artifact_paths":[path],"notes":notes
            }));
        }
        Ok(())
    }
}

#[doc = "Import engine and report evidence after validating the complete batch."]
pub fn ingest(root: &Path, source: &Path, include_cards: bool, overwrite: bool) -> Result<Value> {
    let mut src = Source {
        root: source,
        host: crate::host()?,
        runs: vec![],
        skipped: vec![],
    };
    let e1 = engine1::collect(&mut src)?;
    let n1 = src.runs.len();
    let e3 = engine3::collect(&mut src)?;
    let n3 = src.runs.len() - n1;
    src.engine4()?;
    let n4 = src.runs.len() - n1 - n3;
    reports::collect(&mut src)?;
    let (cards, edges) = if include_cards {
        catalog::build(&src.runs, e1, e3)?
    } else {
        Default::default()
    };
    let mut result = json!({"source_root":source,"data_root":root,"runs_scanned":src.runs.len(),
        "engine1_runs":n1,"engine3_runs":n3,"engine4_runs":n4,"track_moonshot_runs":src.runs.len()-n1-n3-n4,
        "cards_total":cards.len(),"edges_total":edges.len(),"skipped_unparseable_json":src.skipped.len(),"skipped_json_paths":src.skipped});
    let mut store = Store::open(root, true)?;
    let mut batch = vec![];
    let mut ids = HashSet::new();
    for (table, records) in TABLES.into_iter().zip([src.runs, cards, edges]) {
        let mut changed = 0;
        let mut preserved = 0;
        for raw in records {
            if table == Table::Runs {
                ensure!(
                    ids.insert(text(&raw, "run_id").to_owned()),
                    "duplicate run_id {}",
                    raw["run_id"]
                );
            }
            let change = store.prepare(
                table,
                raw,
                Update {
                    preserve: !overwrite,
                    ..Update::default()
                },
            )?;
            changed += usize::from(change.changed);
            preserved += usize::from(change.preserved);
            batch.push(change);
        }
        result[format!("{}_changed", table.name())] = changed.into();
        result[format!("{}_preserved", table.name())] = preserved.into();
    }
    store.apply(&batch)?;
    Ok(result)
}

use anyhow::{Context, Result, ensure};
use serde_json::{Number, Value, json};
use sha2::{Digest, Sha256};
use std::fmt::Write;

pub(crate) fn number(n: &Number, integral: bool) -> Result<Number> {
    if n.as_str() == "-0" {
        return Ok(0.into());
    }
    if !n.as_str().contains(['.', 'e', 'E']) {
        return Ok(n.clone());
    }
    let f = n.as_f64().context("non-finite number")?;
    if integral && f.fract() == 0.0 {
        return Ok(if f == 0.0 {
            0.into()
        } else {
            format!("{f:.0}").parse()?
        });
    }
    let shortest = Number::from_f64(f).context("non-finite number")?;
    let text = shortest.as_str();
    if let Some((mantissa, exp)) = text.split_once('e') {
        let exp: i32 = exp.parse()?;
        return Ok(format!("{mantissa}e{exp:+03}").parse()?);
    }
    if let Some(digits) = text.trim_start_matches('-').strip_prefix("0.0000") {
        let rest = digits.trim_start_matches('0');
        if !rest.is_empty() {
            let exp = 5 + digits.len() - rest.len();
            let sign = if f < 0.0 { "-" } else { "" };
            let point = if rest.len() > 1 { "." } else { "" };
            return Ok(format!("{sign}{}{point}{}e-{exp:02}", &rest[..1], &rest[1..]).parse()?);
        }
    }
    Ok(shortest)
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Canonical,
    Parameters,
    Equality,
}

fn transform(v: &Value, mode: Mode) -> Result<Value> {
    let physical = mode == Mode::Parameters;
    Ok(match v {
        Value::Object(map) => {
            let mut result = json!({});
            for (key, value) in map {
                let k = if physical {
                    key.trim().to_lowercase()
                } else {
                    key.clone()
                };
                if physical
                    && (k.is_empty()
                        || value.is_null()
                        || matches!(
                            k.as_str(),
                            "rel_case"
                                | "tag"
                                | "run_tag"
                                | "run_id"
                                | "path"
                                | "artifact_path"
                                | "timestamp"
                                | "created_at"
                                | "file"
                                | "coil_json"
                                | "coil_id"
                        ))
                {
                    continue;
                }
                let val = transform(value, mode)?;
                if !physical || val != "" {
                    result[k] = val;
                }
            }
            result.as_object_mut().unwrap().sort_keys();
            result
        }
        Value::Array(values) => Value::Array(
            values
                .iter()
                .map(|x| transform(x, mode))
                .collect::<Result<_>>()?,
        ),
        Value::String(s) if physical => Value::from(s.trim()),
        Value::Number(n) => Value::Number(number(n, mode != Mode::Canonical)?),
        _ => v.clone(),
    })
}

fn ascii_json(v: &Value, pretty: bool) -> Result<String> {
    let raw = if pretty {
        serde_json::to_string_pretty(v)?
    } else {
        serde_json::to_string(v)?
    };
    let mut result = String::with_capacity(raw.len());
    for c in raw.chars() {
        if c < '\u{7f}' {
            result.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                write!(result, "\\u{unit:04x}")?;
            }
        }
    }
    Ok(result)
}

pub(crate) fn canonical(v: &Value) -> Result<String> {
    ascii_json(&transform(v, Mode::Canonical)?, false)
}

pub(crate) fn pretty(v: &Value) -> Result<String> {
    ascii_json(&transform(v, Mode::Canonical)?, true)
}

#[doc = "Return only the physical parameters, in canonical key order."]
pub fn normalize_params(v: &Value) -> Result<Value> {
    transform(v, Mode::Parameters)
}

pub(crate) fn equality_target(v: &Value) -> Result<Value> {
    transform(v, Mode::Equality)
}

pub(crate) fn scalar_text(v: &Value, key: &str) -> Result<String> {
    match &v[key] {
        Value::Number(n) => Ok(number(n, false)?.to_string()),
        _ => Ok(text(v, key).to_owned()),
    }
}

pub(crate) fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

#[doc = "Compute the SHA-256 key used for new runs and retry checks."]
pub fn compute_params_hash(v: &Value) -> Result<String> {
    normalized_hash(&normalize_params(v)?)
}

pub(crate) fn normalized_hash(clean: &Value) -> Result<String> {
    Ok(digest(&ascii_json(clean, false)?))
}

pub(crate) fn stored_params(raw: &Value, replay: bool) -> Result<String> {
    let v = field(raw, "params", json!({}))?;
    ensure!(v.is_object() || replay, "params must be an object");
    ascii_json(&normalize_params(&v)?, false)
}

pub(crate) fn field(v: &Value, key: &str, default: Value) -> Result<Value> {
    match v.get(key).or_else(|| v.get(format!("{key}_json"))) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::String(s)) if s.is_empty() => Ok(default),
        Some(Value::String(s)) => {
            serde_json::from_str(s).with_context(|| format!("invalid JSON for {key}"))
        }
        Some(other) => Ok(other.clone()),
    }
}

pub(crate) fn csv(s: &str) -> Vec<String> {
    s.split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(String::from)
        .collect()
}

pub(crate) fn strings(v: &Value, key: &str) -> Result<Vec<String>> {
    let parsed = field(v, key, json!([]))?;
    let list = match parsed {
        Value::String(s) => csv(&s),
        Value::Array(items) => items
            .into_iter()
            .map(|x| match x {
                Value::String(s) => s.trim().to_owned(),
                Value::Bool(true) => "True".into(),
                Value::Bool(false) => "False".into(),
                Value::Null => "None".into(),
                _ => x.to_string(),
            })
            .collect(),
        _ => anyhow::bail!("{key} must be an array or a comma-separated string"),
    };
    let mut seen = std::collections::HashSet::new();
    Ok(list
        .into_iter()
        .filter(|s| !s.is_empty() && seen.insert(s.clone()))
        .collect())
}

pub(crate) fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("").trim()
}

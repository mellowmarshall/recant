#![doc = "Native virtual lab analysis of measured transient waveforms."]
mod archive;
mod board;
mod case;
#[doc = "Command line entry point."]
pub mod cli;
#[doc = "Interface B resonator selection and load validation."]
pub mod coils;
mod deflate;
mod endurance;
#[doc = "Energy closure checks."]
pub mod energy;
#[doc = "In-process research memory retry screening and verdict persistence."]
pub mod lab_gate;
mod metrology;
mod package;
#[doc = "Waveform readers."]
pub mod raw;
mod reversal;
mod wind;

use board::ledger;
use case::{Case, Tank};
use coils::Coil;
use energy::{Energy, Window};
use metrology::{Cycle, Logic, crossings, cycles, read};
use raw::Trace;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[doc = "Analysis or input error."]
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn measured(
    t: &Trace,
    c: &Case,
    coil: Option<Coil>,
    rows: &[Cycle],
    oscillating: bool,
    out: &mut Value,
) -> Result<Option<Energy>> {
    let full = if rows.len() >= 3 {
        Some(ledger(
            Window::new(t, rows[0].a, rows[rows.len() - 1].b)?,
            c,
            coil,
        )?)
    } else {
        None
    };
    out["stability"] = endurance::stability(t, c, rows, oscillating, full.as_ref())?;
    Ok(full)
}

fn autonomous(t: &Trace, c: &Case, coil: Option<Coil>, out: &mut Value) -> Result<Logic> {
    let drop = |name| -> Result<Option<f64>> {
        Ok(crossings(t, name, c.vdd / 2., false, c.enable_s)?
            .last()
            .copied())
    };
    let (init, ld) = (drop("init")?, drop("ld")?);
    let launch = init.is_some() && ld.is_some();
    out["verdicts"]["launch"] = json!(launch);
    out["release_s"] = json!({"init":init,"ld":ld});
    let release = init.filter(|_| launch).map_or(c.ramp_s, |x| x - 5e-9);
    let edges = cycles(t, c, release)?;
    out["cycles_seen"] = json!(edges.rows.len());
    let used = edges.rows.get(8..).unwrap_or_default();
    let full = measured(t, c, coil, used, edges.oscillating, out)?;
    let mut logic = Logic::default();
    if let Some(book) = full
        && used.iter().all(|r| r.peak.is_some())
    {
        let (a, b) = (used[0].a, used[used.len() - 1].b);
        let freq = used.len() as f64 / (b - a);
        out["window_cycles"] = json!(used.len());
        out["freq_MHz"] = json!(freq * 1e-6);
        out["phase_error_deg"] = json!(metrology::phase_error(Window::new(t, a, b)?, freq)?);
        for (n, row) in used.iter().enumerate() {
            logic.record(read(t, row.peak.unwrap(), c.vdd)?, c.stimulus, n as isize);
        }
        let energy = if used.len() <= 12 {
            book
        } else {
            ledger(Window::new(t, a, used[11].b)?, c, coil)?
        };
        let slips = used.iter().filter(|r| !r.clean).count();
        out["slips"] = json!(slips);
        out["verdicts"]["edges"] = json!(slips == 0);
        out["verdicts"]["logic"] = json!(logic.valid());
        out["verdicts"]["energy"] = json!(energy.closed());
        out["energy"] = json!(energy);
    } else {
        out["verdicts"]["window"] = json!(false);
    }
    if c.reverse_s < 1e-3 {
        let (home, path) = reversal::direction(t, c, &edges.rows, init.is_some())?;
        out["verdicts"]["returned"] = json!(home.returned_home);
        out["direction"] = json!(home);
        if let Some(path) = path {
            let slips = edges.rows.iter().skip(2).filter(|r| !r.clean).count();
            out["slips"] = json!(slips);
            out["verdicts"]["edges"] = json!(slips == 0);
            out["verdicts"]["logic"] = json!(path.valid());
            logic = path;
        }
    }
    Ok(logic)
}

fn driven(t: &Trace, c: &Case, coil: Option<Coil>, out: &mut Value) -> Result<Logic> {
    let period = 1. / c.freq_hz;
    let first = ((c.enable_s / period).ceil() + 3.) * period;
    let count = ((t.end() - first) / period) as usize;
    let mut logic = Logic::default();
    if count < 1 || count > t.t.len() {
        out["verdicts"]["window"] = json!(false);
        return Ok(logic);
    }
    let w = Window::new(t, first, first + count as f64 * period)?;
    let mut ports = vec![];
    let mut calibrated = true;
    for k in 0..4 {
        let sh = t.wave(&format!("sh{k}"))?;
        let node = if c.jumper {
            format!("tk{k}")
        } else {
            format!("cj{k}")
        };
        let board = t.wave(&node)?;
        let ground = t.wave("pgnd")?;
        let (a, b) = metrology::fundamental(w, c.freq_hz, |i| (sh[i] - board[i]) / c.shunt_ohm);
        let (x, y) = metrology::fundamental(w, c.freq_hz, |i| board[i] - ground[i]);
        let denom = x * x + y * y;
        let cap = (b * x - a * y) / denom / (std::f64::consts::TAU * c.freq_hz) * 1e12;
        let conductance = (a * x + b * y) / denom * 1e6;
        calibrated &= cap.is_finite() && cap > 0. && conductance.is_finite();
        ports.push(json!({"C_pF":cap,"G_uS":conductance}));
    }
    for n in 0..count {
        logic.record(
            read(t, first + (n as f64 + 0.25) * period, c.vdd)?,
            c.stimulus,
            n as isize,
        );
    }
    let energy = ledger(w, c, coil)?;
    out["window_cycles"] = json!(count);
    out["ports"] = json!(ports);
    out["energy"] = json!(energy);
    out["verdicts"] = json!({"logic":logic.valid(),"energy":energy.closed()});
    if c.jumper {
        out["verdicts"]["calibration"] = json!(calibrated);
    }
    if c.gated() || c.tank != Tank::None {
        let edges = cycles(t, c, first)?;
        measured(t, c, coil, &edges.rows, edges.oscillating, out)?;
    }
    Ok(logic)
}

#[doc = "Compute trim values in pF only from a fully accepted four-port calibration."]
pub fn trim(result: &Value) -> Result<[f64; 4]> {
    if result["passed"] != true
        || ["calibration", "energy", "logic"]
            .iter()
            .any(|key| result["verdicts"][key] != true)
    {
        return Err("calibration did not pass".into());
    }
    let ports = result["ports"]
        .as_array()
        .filter(|p| p.len() == 4)
        .ok_or("expected four ports")?;
    let mut caps = [0.; 4];
    for (value, port) in caps.iter_mut().zip(ports) {
        *value = port["C_pF"]
            .as_f64()
            .filter(|v| v.is_finite() && *v > 0.)
            .ok_or("invalid calibration")?;
    }
    let max = caps.into_iter().fold(0., f64::max);
    Ok(caps.map(|x| ((max - x) * 1000.).round_ties_even() / 1000.))
}

fn write_canonical_json(value: &Value, out: &mut Vec<u8>) -> Result<()> {
    match value {
        Value::Null => out.extend_from_slice(b"null"),
        Value::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Value::String(s) => serde_json::to_writer(&mut *out, s)?,
        Value::Number(n) => {
            let raw = n.as_str();
            if raw == "-0" {
                serde_json::to_writer(&mut *out, &-0.0_f64)?;
            } else if !raw.contains(['.', 'e', 'E']) {
                if let Ok(u) = raw.parse::<u64>() {
                    serde_json::to_writer(&mut *out, &u)?;
                } else if let Ok(i) = raw.parse::<i64>() {
                    serde_json::to_writer(&mut *out, &i)?;
                } else {
                    let f: f64 = raw.parse()?;
                    if !f.is_finite() {
                        return Err("non-finite JSON number".into());
                    }
                    serde_json::to_writer(&mut *out, &f)?;
                }
            } else {
                let f: f64 = raw.parse()?;
                if !f.is_finite() {
                    return Err("non-finite JSON number".into());
                }
                serde_json::to_writer(&mut *out, &f)?;
            }
        }
        Value::Array(items) => {
            out.push(b'[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(b',');
                }
                write_canonical_json(item, out)?;
            }
            out.push(b']');
        }
        Value::Object(map) => {
            let sorted: std::collections::BTreeMap<&str, &Value> =
                map.iter().map(|(k, v)| (k.as_str(), v)).collect();
            out.push(b'{');
            for (idx, (k, v)) in sorted.into_iter().enumerate() {
                if idx > 0 {
                    out.push(b',');
                }
                serde_json::to_writer(&mut *out, k)?;
                out.push(b':');
                write_canonical_json(v, out)?;
            }
            out.push(b'}');
        }
    }
    Ok(())
}

#[doc = "Recompute verdicts from a trace and its case JSON. Cached verdicts are never reused."]
pub fn analyze(t: &Trace, config: &Value) -> Result<Value> {
    let settings = config.get("case").unwrap_or(config);
    let c = Case::parse(settings.clone())?;
    if let Some(key) = &t.key
        && config["input_sha256"] != *key
    {
        return Err("case and trace input hashes differ".into());
    }
    if let Some(meta) = &t.meta
        && (meta["tag"] != c.tag || config["meta"]["deck_sha256"] != meta["deck_sha256"])
    {
        return Err("capture metadata mismatch".into());
    }
    let mut hash = Sha256::new();
    let coil = c.winding(&mut hash)?;
    let mut canonical = Vec::new();
    write_canonical_json(settings, &mut canonical)?;
    hash.update(&canonical);
    hash.update(serde_json::to_vec(&coil)?);
    hash.update(t.key.as_deref().unwrap_or_default());
    let mut out =
        json!({"tag":c.tag,"settings_sha256":format!("{:x}",hash.finalize()),"verdicts":{}});
    let logic = if c.drive {
        driven(t, &c, coil, &mut out)?
    } else {
        autonomous(t, &c, coil, &mut out)?
    };
    if logic.words > 0 {
        out["logic"] = json!(logic);
    }
    endurance::judge(&mut out, &c, &logic);
    Ok(out)
}

#[cfg(test)]
mod tests;

#[doc = "Validate the constant-zero load switches of an extracted row. Each tuple is (drain, gate, source)."]
pub fn check_zero_load<'a>(
    devices: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>,
) -> Result<()> {
    let mut loaded = std::collections::BTreeSet::new();
    for (drain, gate, source) in devices {
        if !matches!(gate, "ld" | "ldb") || source == "0" {
            continue;
        }
        let (prefix, suffix) = drain.split_once('c').ok_or("invalid load drain")?;
        if !matches!(suffix, "0z0h" | "1z0h") || !loaded.insert((gate, prefix, source)) {
            return Err("wrong or repeated zero-load switch".into());
        }
    }
    for gate in ["ld", "ldb"] {
        for phase in 0..4 {
            let source = format!("s{phase}_int");
            for bit in 0..18 {
                let prefix = format!("x{phase}b{bit:02}");
                if !loaded.contains(&(gate, prefix.as_str(), source.as_str())) {
                    return Err("missing zero-load switch".into());
                }
            }
        }
    }
    if loaded.len() != 2 * 4 * 18 {
        return Err("unexpected zero-load switch".into());
    }
    Ok(())
}

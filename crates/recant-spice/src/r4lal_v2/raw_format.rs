#![doc = "Fail-closed pure-Rust ngspice binary .raw reader and waveform interpolation/integration primitives."]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use super::{MAX_RAW_BYTES, R4lalV2Error};

#[doc = "Parsed real-valued ngspice binary `.raw` transient table."]
#[derive(Clone, Debug, PartialEq)]
pub struct RawTable {
    #[doc = "Number of transient points."]
    pub points: usize,
    #[doc = "Column vectors keyed by normalized lowercase variable name (`time`, `p0`, `@vbat`, ...)."]
    pub cols: BTreeMap<String, Vec<f64>>,
}

#[doc = "Parse a real binary ngspice `.raw` file from disk under strict size and finiteness bounds."]
pub fn read_raw_file(path: &Path) -> Result<RawTable, R4lalV2Error> {
    let meta = fs::metadata(path).map_err(|_| R4lalV2Error::InvalidRaw("missing raw file"))?;
    if !meta.is_file() || meta.len() > MAX_RAW_BYTES as u64 {
        return Err(R4lalV2Error::InvalidRaw("raw file size out of bounds"));
    }
    let bytes = fs::read(path).map_err(|_| R4lalV2Error::InvalidRaw("failed to read raw file"))?;
    parse_raw_bytes(&bytes)
}

#[doc = "Parse in-memory bytes of a real binary ngspice `.raw` file."]
pub fn parse_raw_bytes(bytes: &[u8]) -> Result<RawTable, R4lalV2Error> {
    if bytes.len() > MAX_RAW_BYTES {
        return Err(R4lalV2Error::InvalidRaw(
            "raw payload exceeds MAX_RAW_BYTES",
        ));
    }
    let marker = b"Binary:\n";
    let marker_pos = bytes
        .windows(marker.len())
        .position(|w| w == marker)
        .ok_or(R4lalV2Error::InvalidRaw("missing Binary header"))?;
    let header_str = std::str::from_utf8(&bytes[..marker_pos])
        .map_err(|_| R4lalV2Error::InvalidRaw("non-utf8 raw header"))?;

    let mut flags_real = false;
    let mut n_vars: Option<usize> = None;
    let mut n_pts: Option<usize> = None;
    let mut in_vars = false;
    let mut var_names = Vec::new();

    for raw_line in header_str.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if in_vars {
            let mut toks = line.split_whitespace();
            let _idx = toks
                .next()
                .ok_or(R4lalV2Error::InvalidRaw("malformed var row"))?;
            let raw_name = toks
                .next()
                .ok_or(R4lalV2Error::InvalidRaw("missing var name"))?;
            var_names.push(normalize_var_name(raw_name));
            continue;
        }
        if let Some(rest) = line.strip_prefix("Flags:") {
            let f = rest.trim().to_ascii_lowercase();
            if f.contains("complex") || !f.contains("real") {
                return Err(R4lalV2Error::InvalidRaw("non-real raw flags"));
            }
            flags_real = true;
        } else if let Some(rest) = line.strip_prefix("No. Variables:") {
            n_vars = Some(
                rest.trim()
                    .parse::<usize>()
                    .map_err(|_| R4lalV2Error::InvalidRaw("invalid var count"))?,
            );
        } else if let Some(rest) = line.strip_prefix("No. Points:") {
            n_pts = Some(
                rest.trim()
                    .parse::<usize>()
                    .map_err(|_| R4lalV2Error::InvalidRaw("invalid point count"))?,
            );
        } else if line == "Variables:" {
            in_vars = true;
        }
    }

    let nv = n_vars.ok_or(R4lalV2Error::InvalidRaw("missing No. Variables"))?;
    let np = n_pts.ok_or(R4lalV2Error::InvalidRaw("missing No. Points"))?;
    if !flags_real || nv == 0 || np < 10 || var_names.len() != nv {
        return Err(R4lalV2Error::InvalidRaw("header metadata mismatch"));
    }

    let payload = &bytes[marker_pos + marker.len()..];
    let expected_bytes = np
        .checked_mul(nv)
        .and_then(|c| c.checked_mul(8))
        .ok_or(R4lalV2Error::InvalidRaw("payload size overflow"))?;
    if payload.len() != expected_bytes {
        return Err(R4lalV2Error::InvalidRaw(
            "truncated or oversized binary payload",
        ));
    }

    let mut cols: Vec<Vec<f64>> = (0..nv).map(|_| Vec::with_capacity(np)).collect();
    for p in 0..np {
        let base = p * nv * 8;
        for (v, col_v) in cols.iter_mut().enumerate() {
            let off = base + v * 8;
            let val = f64::from_le_bytes([
                payload[off],
                payload[off + 1],
                payload[off + 2],
                payload[off + 3],
                payload[off + 4],
                payload[off + 5],
                payload[off + 6],
                payload[off + 7],
            ]);
            if !val.is_finite() {
                return Err(R4lalV2Error::InvalidRaw(
                    "non-finite sample in raw waveform",
                ));
            }
            col_v.push(val);
        }
    }

    let mut map = BTreeMap::new();
    for (name, vec) in var_names.into_iter().zip(cols) {
        if map.insert(name, vec).is_some() {
            return Err(R4lalV2Error::InvalidRaw("duplicate variable name"));
        }
    }
    let time = map
        .get("time")
        .ok_or(R4lalV2Error::InvalidRaw("missing time vector"))?;
    if time[0] < 0.0 {
        return Err(R4lalV2Error::InvalidRaw("negative initial time"));
    }
    for pair in time.windows(2) {
        if pair[1] < pair[0] {
            return Err(R4lalV2Error::InvalidRaw("non-monotonic time vector"));
        }
    }
    Ok(RawTable {
        points: np,
        cols: map,
    })
}

fn normalize_var_name(raw: &str) -> String {
    let lo = raw.to_ascii_lowercase();
    if let Some(inner) = lo.strip_prefix("v(").and_then(|s| s.strip_suffix(')')) {
        return inner.to_string();
    }
    if let Some(inner) = lo.strip_prefix("i(").and_then(|s| s.strip_suffix(')')) {
        return format!("@{inner}");
    }
    lo
}

pub(super) fn col<'a>(raw: &'a RawTable, name: &'static str) -> Result<&'a [f64], R4lalV2Error> {
    raw.cols
        .get(name)
        .map(Vec::as_slice)
        .ok_or(R4lalV2Error::MissingMeasurement(name))
}

pub(super) fn interp(t: &[f64], y: &[f64], x: f64) -> f64 {
    if x <= t[0] {
        return y[0];
    }
    let last = t.len() - 1;
    if x >= t[last] {
        return y[last];
    }
    let pos = t.partition_point(|&tv| tv < x);
    if pos == 0 {
        return y[0];
    }
    let t0 = t[pos - 1];
    let t1 = t[pos];
    if t1 <= t0 {
        return y[pos];
    }
    let frac = (x - t0) / (t1 - t0);
    y[pos - 1] + frac * (y[pos] - y[pos - 1])
}

pub(super) fn integrate(t: &[f64], y: &[f64], a: f64, b: f64) -> f64 {
    if b <= a {
        return 0.0;
    }
    let start = t.partition_point(|&tv| tv <= a);
    let end = t.partition_point(|&tv| tv < b);
    let mut prev_t = a;
    let mut prev_y = interp(t, y, a);
    let mut acc = 0.0;
    for i in start..end {
        let cur_t = t[i];
        let cur_y = y[i];
        acc += 0.5 * (prev_y + cur_y) * (cur_t - prev_t);
        prev_t = cur_t;
        prev_y = cur_y;
    }
    let end_y = interp(t, y, b);
    acc += 0.5 * (prev_y + end_y) * (b - prev_t);
    acc
}

pub(super) fn crossings(
    t: &[f64],
    y: &[f64],
    threshold: f64,
    rising: bool,
    t_min: f64,
) -> Vec<f64> {
    let mut out = Vec::new();
    for i in 0..t.len().saturating_sub(1) {
        if t[i + 1] < t_min {
            continue;
        }
        let y0 = y[i];
        let y1 = y[i + 1];
        let hit = if rising {
            y0 < threshold && y1 >= threshold
        } else {
            y0 > threshold && y1 <= threshold
        };
        if hit && (y1 - y0).abs() > 0.0 {
            let tc = t[i] + (t[i + 1] - t[i]) * (threshold - y0) / (y1 - y0);
            if tc >= t_min {
                out.push(tc);
            }
        }
    }
    out
}

#![doc = "Fail-closed pure-Rust ngspice binary .raw reader and waveform interpolation/integration primitives."]

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use super::{MAX_RAW_BYTES, R4lalV2Error};

const MAX_RAW_HEADER_BYTES: usize = 64 * 1024;
const MAX_RAW_VARS: usize = 512;

#[doc = "Validated real-valued ngspice binary `.raw` transient table."]
#[derive(Clone, Debug, PartialEq)]
pub struct RawTable {
    title: String,
    points: usize,
    cols: BTreeMap<String, Vec<f64>>,
}

impl RawTable {
    #[doc = "Construct a validated `RawTable` from a non-empty title and equal-length finite columns."]
    pub fn from_columns(
        title: impl Into<String>,
        cols: BTreeMap<String, Vec<f64>>,
    ) -> Result<Self, R4lalV2Error> {
        let title = title.into().trim().to_string();
        let time = cols
            .get("time")
            .ok_or(R4lalV2Error::InvalidRaw("missing time vector"))?;
        let points = time.len();
        let table = Self {
            title,
            points,
            cols,
        };
        table.validate_invariants()?;
        Ok(table)
    }

    #[doc = "Transient `.raw` header title."]
    pub fn title(&self) -> &str {
        &self.title
    }

    #[doc = "Number of transient points across every column."]
    pub fn points(&self) -> usize {
        self.points
    }

    #[doc = "Read a column vector by normalized lowercase variable name (`time`, `p0`, `@vbat`, ...)."]
    pub fn col(&self, name: &str) -> Option<&[f64]> {
        self.cols.get(name).map(Vec::as_slice)
    }

    #[doc = "Iterate over all normalized column names in deterministic order."]
    pub fn column_names(&self) -> impl Iterator<Item = &str> {
        self.cols.keys().map(String::as_str)
    }

    #[doc = "Whether the `.raw` header title matches `expected_deck_title` (with or without leading `* `)."]
    pub fn title_matches(&self, expected_deck_title: &str) -> bool {
        let actual = self.title.trim().to_ascii_lowercase();
        let plain = expected_deck_title.trim().to_ascii_lowercase();
        let starred = format!("* {plain}");
        actual == plain || actual == starred
    }

    pub(super) fn validate_invariants(&self) -> Result<(), R4lalV2Error> {
        if self.title.trim().is_empty() {
            return Err(R4lalV2Error::InvalidRaw("missing raw title"));
        }
        if self.points < 10 {
            return Err(R4lalV2Error::InvalidRaw("insufficient raw points"));
        }
        if self.cols.is_empty() || self.cols.len() > MAX_RAW_VARS {
            return Err(R4lalV2Error::InvalidRaw("invalid raw column count"));
        }
        for vec in self.cols.values() {
            if vec.len() != self.points {
                return Err(R4lalV2Error::InvalidRaw("ragged raw table columns"));
            }
            if !vec.iter().all(|v| v.is_finite()) {
                return Err(R4lalV2Error::InvalidRaw(
                    "non-finite sample in raw waveform",
                ));
            }
        }
        let time = self
            .cols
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
        if time[self.points - 1] <= time[0] {
            return Err(R4lalV2Error::InvalidRaw("zero-span time vector"));
        }
        Ok(())
    }
}

#[doc = "Parse a real binary ngspice `.raw` file from disk under strict streaming size and finiteness bounds."]
pub fn read_raw_file(path: &Path) -> Result<RawTable, R4lalV2Error> {
    let file = File::open(path).map_err(|_| R4lalV2Error::InvalidRaw("missing raw file"))?;
    let meta = file
        .metadata()
        .map_err(|_| R4lalV2Error::InvalidRaw("missing raw file"))?;
    if !meta.is_file() || meta.len() > MAX_RAW_BYTES as u64 {
        return Err(R4lalV2Error::InvalidRaw("raw file size out of bounds"));
    }
    let mut bytes = Vec::with_capacity((meta.len() as usize).min(MAX_RAW_BYTES));
    file.take((MAX_RAW_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| R4lalV2Error::InvalidRaw("failed to read raw file"))?;
    if bytes.len() > MAX_RAW_BYTES {
        return Err(R4lalV2Error::InvalidRaw("raw file size out of bounds"));
    }
    parse_raw_bytes(&bytes)
}

#[doc = "Parse in-memory bytes of a real binary ngspice transient `.raw` file."]
pub fn parse_raw_bytes(bytes: &[u8]) -> Result<RawTable, R4lalV2Error> {
    if bytes.len() > MAX_RAW_BYTES {
        return Err(R4lalV2Error::InvalidRaw(
            "raw payload exceeds MAX_RAW_BYTES",
        ));
    }
    let marker = b"Binary:\n";
    let header_scan = &bytes[..bytes.len().min(MAX_RAW_HEADER_BYTES)];
    let marker_pos = header_scan
        .windows(marker.len())
        .position(|w| w == marker)
        .ok_or(R4lalV2Error::InvalidRaw("missing Binary header"))?;
    let header_str = std::str::from_utf8(&bytes[..marker_pos])
        .map_err(|_| R4lalV2Error::InvalidRaw("non-utf8 raw header"))?;

    let mut title: Option<String> = None;
    let mut plotname_seen = false;
    let mut flags_seen = false;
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
            let idx_tok = toks
                .next()
                .ok_or(R4lalV2Error::InvalidRaw("malformed var row"))?;
            let idx = idx_tok
                .parse::<usize>()
                .map_err(|_| R4lalV2Error::InvalidRaw("invalid var index"))?;
            if idx != var_names.len() {
                return Err(R4lalV2Error::InvalidRaw("out-of-sequence var index"));
            }
            let raw_name = toks
                .next()
                .ok_or(R4lalV2Error::InvalidRaw("missing var name"))?;
            let _var_type = toks
                .next()
                .ok_or(R4lalV2Error::InvalidRaw("missing var type"))?;
            var_names.push(normalize_var_name(raw_name));
            continue;
        }
        if let Some(rest) = line.strip_prefix("Title:") {
            let t = rest.trim();
            if title.is_some() || t.is_empty() {
                return Err(R4lalV2Error::InvalidRaw("invalid or duplicate Title"));
            }
            title = Some(t.to_string());
        } else if let Some(rest) = line.strip_prefix("Plotname:") {
            if plotname_seen || !rest.trim().eq_ignore_ascii_case("transient analysis") {
                return Err(R4lalV2Error::InvalidRaw("non-transient raw plotname"));
            }
            plotname_seen = true;
        } else if let Some(rest) = line.strip_prefix("Flags:") {
            if flags_seen {
                return Err(R4lalV2Error::InvalidRaw("duplicate raw Flags"));
            }
            let tokens: Vec<String> = rest
                .split_whitespace()
                .map(|s| s.to_ascii_lowercase())
                .collect();
            if tokens.as_slice() != ["real"] {
                return Err(R4lalV2Error::InvalidRaw("non-real raw flags"));
            }
            flags_seen = true;
        } else if let Some(rest) = line.strip_prefix("No. Variables:") {
            if n_vars.is_some() {
                return Err(R4lalV2Error::InvalidRaw("duplicate No. Variables"));
            }
            n_vars = Some(
                rest.trim()
                    .parse::<usize>()
                    .map_err(|_| R4lalV2Error::InvalidRaw("invalid var count"))?,
            );
        } else if let Some(rest) = line.strip_prefix("No. Points:") {
            if n_pts.is_some() {
                return Err(R4lalV2Error::InvalidRaw("duplicate No. Points"));
            }
            n_pts = Some(
                rest.trim()
                    .parse::<usize>()
                    .map_err(|_| R4lalV2Error::InvalidRaw("invalid point count"))?,
            );
        } else if line == "Variables:" {
            in_vars = true;
        }
    }

    let title = title.ok_or(R4lalV2Error::InvalidRaw("missing Title"))?;
    let nv = n_vars.ok_or(R4lalV2Error::InvalidRaw("missing No. Variables"))?;
    let np = n_pts.ok_or(R4lalV2Error::InvalidRaw("missing No. Points"))?;
    if !plotname_seen
        || !flags_seen
        || nv == 0
        || nv > MAX_RAW_VARS
        || np < 10
        || var_names.len() != nv
    {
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
    RawTable::from_columns(title, map)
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
    raw.col(name).ok_or(R4lalV2Error::MissingMeasurement(name))
}

pub(super) fn interp(t: &[f64], y: &[f64], x: f64) -> f64 {
    let hi = t.partition_point(|&tv| tv <= x);
    if hi == 0 {
        return y[0];
    }
    let lo = hi - 1;
    if t[lo] == x || hi == t.len() {
        return y[lo];
    }
    let frac = (x - t[lo]) / (t[hi] - t[lo]);
    y[lo] + frac * (y[hi] - y[lo])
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
        let dt = cur_t - prev_t;
        if dt > 0.0 {
            acc += 0.5 * (prev_y + cur_y) * dt;
        }
        prev_t = cur_t;
        prev_y = cur_y;
    }
    let end_y = interp(t, y, b);
    let dt = b - prev_t;
    if dt > 0.0 {
        acc += 0.5 * (prev_y + end_y) * dt;
    }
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

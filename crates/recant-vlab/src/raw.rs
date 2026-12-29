use crate::{
    Result,
    archive::{Array, array, members},
};
use serde_json::Value;
use std::{collections::HashMap, fs::File, io::Read, path::Path};

pub(crate) const JSON_LIMIT: u64 = 4 * 1024 * 1024;

pub(crate) fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let lmeta = std::fs::symlink_metadata(path)?;
    let pre = if lmeta.is_symlink() {
        std::fs::metadata(path)?
    } else {
        lmeta
    };
    if !pre.is_file() || pre.len() > limit {
        return Err(format!("expected a regular file of at most {limit} bytes").into());
    }
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > limit {
        return Err(format!("expected a regular file of at most {limit} bytes").into());
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    file.take(limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(format!("input exceeds {limit} bytes").into());
    }
    Ok(data)
}

#[doc = "Transient samples on one strictly increasing time axis, in seconds."]
#[derive(Debug)]
pub struct Trace {
    pub(crate) t: Vec<f64>,
    waves: HashMap<String, Vec<f64>>,
    pub(crate) key: Option<String>,
    pub(crate) meta: Option<Value>,
}

impl Trace {
    #[doc = "Validate a set of named real waveforms including time."]
    pub fn new(mut data: HashMap<String, Vec<f64>>) -> Result<Self> {
        let t = data.remove("time").ok_or("missing time")?;
        if t.len() < 2
            || data.is_empty()
            || !t.iter().all(|x| x.is_finite())
            || t.windows(2).any(|x| x[1] <= x[0])
        {
            return Err("invalid time grid".into());
        }
        for (name, wave) in &data {
            if name.is_empty()
                || name == "0"
                || wave.len() != t.len()
                || wave.iter().any(|x| !x.is_finite())
            {
                return Err(format!("invalid waveform {name}").into());
            }
        }
        data.insert("0".into(), vec![0.; t.len()]);
        Ok(Self {
            t,
            waves: data,
            key: None,
            meta: None,
        })
    }

    #[doc = "Return a voltage by node or a current by i(element) name."]
    pub fn wave(&self, name: &str) -> Result<&[f64]> {
        if name == "time" {
            return Ok(&self.t);
        }
        self.waves
            .get(name)
            .map(Vec::as_slice)
            .ok_or_else(|| format!("missing waveform {name}").into())
    }

    #[doc = "Read an Engine 4 NPZ or ngspice real transient binary."]
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let bytes = read_bounded(path.as_ref(), 512 * 1024 * 1024)?;
        if bytes.starts_with(b"PK") {
            Self::npz(&bytes)
        } else {
            Self::binary(&bytes)
        }
    }

    #[doc = "Read little-endian, point-major ngspice binary samples."]
    pub fn binary(bytes: &[u8]) -> Result<Self> {
        let mut pos = 0;
        let mut names = vec![];
        let (mut n, mut points, mut real, mut variables) = (None, None, false, false);
        loop {
            let row = bytes[pos..]
                .split_inclusive(|&x| x == b'\n')
                .next()
                .ok_or("missing Binary marker")?;
            pos += row.len();
            let text = std::str::from_utf8(row)?.trim();
            if text == "Binary:" {
                break;
            }
            if variables {
                let mut items = text.split_whitespace();
                if items.next().ok_or("empty row")?.parse::<usize>()? != names.len() {
                    return Err("invalid variable index".into());
                }
                let key = items.next().ok_or("missing name")?.to_ascii_lowercase();
                names.push(
                    key.strip_prefix("v(")
                        .and_then(|x| x.strip_suffix(')'))
                        .unwrap_or(&key)
                        .to_owned(),
                );
            } else if text == "Variables:" {
                variables = true;
            } else if let Some((field, value)) = text.split_once(':') {
                match field {
                    "No. Variables" => n = Some(value.trim().parse::<usize>()?),
                    "No. Points" => points = Some(value.trim().parse::<usize>()?),
                    "Flags" => real = value.trim() == "real",
                    _ => (),
                }
            }
        }
        let count = points.ok_or("missing point count")?;
        let payload = &bytes[pos..];
        if !real
            || n != Some(names.len())
            || names.len() < 2
            || count
                .checked_mul(names.len())
                .and_then(|v| v.checked_mul(8))
                != Some(payload.len())
        {
            return Err("unsupported format or raw length mismatch".into());
        }
        let mut columns: Vec<_> = names.iter().map(|_| Vec::with_capacity(count)).collect();
        for row in payload.chunks_exact(names.len() * 8) {
            for (col, cell) in columns.iter_mut().zip(row.as_chunks::<8>().0) {
                col.push(f64::from_le_bytes(*cell));
            }
        }
        let data: HashMap<_, _> = names.into_iter().zip(columns).collect();
        if Some(data.len()) != n {
            return Err("duplicate waveform".into());
        }
        Self::new(data)
    }

    #[doc = "Read stored or deflated NumPy waveform arrays and optional capture metadata."]
    pub fn npz(bytes: &[u8]) -> Result<Self> {
        let (mut data, mut key, mut meta) = (HashMap::new(), None, None);
        members(bytes, |name, payload| {
            match (name, array(payload)?) {
                ("input_sha256", Array::Text(x))
                    if key.is_none()
                        && x.len() == 64
                        && x.bytes().all(|b| b.is_ascii_hexdigit()) =>
                {
                    key = Some(x)
                }
                ("meta", Array::Text(x)) if meta.is_none() => {
                    meta = Some(serde_json::from_str::<Value>(&x)?)
                }
                (_, Array::Wave(x)) => {
                    let name = name.strip_prefix("s_").unwrap_or(name).to_ascii_lowercase();
                    if data.insert(name, x).is_some() {
                        return Err("duplicate NPZ waveform".into());
                    }
                }
                _ => return Err("invalid NPZ entry".into()),
            }
            Ok(())
        })?;
        let mut trace = Self::new(data)?;
        if let Some(m) = &meta
            && m["points"].as_u64() != Some(trace.t.len() as u64)
        {
            return Err("capture length mismatch".into());
        }
        trace.key = key;
        trace.meta = meta;
        Ok(trace)
    }

    pub(crate) fn at(&self, when: f64) -> Sample {
        let i = self
            .t
            .partition_point(|&v| v < when)
            .clamp(1, self.t.len() - 1);
        Sample {
            left: i - 1,
            offset: when - self.t[i - 1],
            span: self.t[i] - self.t[i - 1],
        }
    }

    pub(crate) fn end(&self) -> f64 {
        self.t[self.t.len() - 1]
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Sample {
    left: usize,
    offset: f64,
    span: f64,
}
impl Sample {
    pub fn eval(self, f: impl Fn(usize) -> f64) -> f64 {
        let a = f(self.left);
        let b = f(self.left + 1);
        if self.offset <= 0. {
            a
        } else if self.offset >= self.span {
            b
        } else {
            a + (b - a) / self.span * self.offset
        }
    }
    pub fn get(self, w: &[f64]) -> f64 {
        self.eval(|i| w[i])
    }
}

use crate::{
    Result, Run, deck,
    ledger::{Ledger, stored},
};
use std::collections::HashMap;

struct Raw<'a> {
    map: HashMap<String, usize>,
    data: &'a [u8],
    times: Vec<f64>,
}

impl<'a> Raw<'a> {
    fn parse(bytes: &'a [u8]) -> Result<Self> {
        let end = bytes
            .windows(8)
            .position(|w| w == b"Binary:\n")
            .ok_or("missing raw header")?;
        let header = std::str::from_utf8(&bytes[..end]).map_err(|_| "invalid header")?;
        let count = |key: &str| {
            header
                .lines()
                .find_map(|l| l.strip_prefix(key))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .ok_or("invalid raw dimensions")
        };
        let n = count("No. Variables:")?;
        let len = count("No. Points:")?;
        let data = &bytes[end + 8..];
        if !header.contains("Plotname: Transient Analysis")
            || !header.contains("Flags: real")
            || len < 2
            || n == 0
            || n.checked_mul(len).and_then(|x| x.checked_mul(8)) != Some(data.len())
            || data
                .as_chunks::<8>()
                .0
                .iter()
                .any(|v| !f64::from_ne_bytes(*v).is_finite())
        {
            return Err("incomplete or invalid transient".into());
        }
        let mut map = HashMap::new();
        for (i, line) in header
            .split_once("Variables:\n")
            .ok_or("missing vectors")?
            .1
            .lines()
            .enumerate()
        {
            let mut fields = line.split_whitespace();
            if fields.next().and_then(|s| s.parse::<usize>().ok()) != Some(i) {
                return Err("bad vector index".into());
            }
            let name = fields.next().ok_or("unnamed vector")?.to_ascii_lowercase();
            if map.insert(name, i).is_some() {
                return Err("duplicate vector".into());
            }
        }
        if map.len() != n || map.get("time") != Some(&0) {
            return Err("missing time axis".into());
        }
        let mut raw = Self {
            map,
            data,
            times: Vec::new(),
        };
        for i in 0..len {
            let t = raw.read(i, 0);
            if !t.is_finite() || raw.times.last().is_some_and(|&p| p >= t) {
                return Err("invalid time axis".into());
            }
            raw.times.push(t);
        }
        Ok(raw)
    }

    fn index(&self, key: &str) -> Result<usize> {
        self.map
            .get(key)
            .or_else(|| self.map.get(&format!("i({key})")))
            .copied()
            .ok_or_else(|| format!("missing {key}"))
    }

    fn read(&self, row: usize, col: usize) -> f64 {
        let offset = 8 * (row * self.map.len() + col);
        f64::from_ne_bytes(self.data[offset..offset + 8].try_into().unwrap())
    }

    fn sample(&self, t: f64) -> Sample<'_> {
        let i = self
            .times
            .partition_point(|&x| x < t)
            .clamp(1, self.times.len() - 1);
        let w = (t - self.times[i - 1]) / (self.times[i] - self.times[i - 1]);
        Sample { raw: self, i, w }
    }
}

struct Sample<'a> {
    raw: &'a Raw<'a>,
    i: usize,
    w: f64,
}
impl Sample<'_> {
    fn at(&self, col: usize) -> f64 {
        let a = self.raw.read(self.i - 1, col);
        a + (self.raw.read(self.i, col) - a) * self.w
    }
}

pub struct Reference {
    pub trace: Vec<Vec<f64>>,
    pub period: f64,
    pub ledger: Ledger,
    pub closure: f64,
    pub elapsed: f64,
    pub extra_bits: usize,
}

fn window(o: &Run, raw: &Raw) -> Result<(f64, f64)> {
    let c = &o.cell;
    let end = o.cycles as f64 / c.hz;
    if (raw.times.last().unwrap() - end).abs() > 1e-6 / c.hz {
        return Err("transient ended early".into());
    }
    if c.tank.is_none() {
        return Ok((end - c.orbit as f64 / c.hz, end));
    }
    let p = raw.index("v(p0)")?;
    let mut edges = Vec::new();
    for (i, t) in raw.times.windows(2).enumerate() {
        let a = raw.read(i, p);
        let b = raw.read(i + 1, p);
        let mid = c.vdd / 2.;
        if a < mid && b >= mid && t[0] > 0.5 / c.hz {
            edges.push(t[0] + (mid - a) * (t[1] - t[0]) / (b - a));
        }
    }
    let n = edges.len() / c.orbit * c.orbit;
    if n < 2 * c.orbit {
        return Err("too few complete tank orbits".into());
    }
    Ok((edges[n - c.orbit - 1], edges[n - 1]))
}

pub fn measure(o: &Run, bytes: &[u8], elapsed: f64) -> Result<Reference> {
    let raw = Raw::parse(bytes)?;
    let c = &o.cell;
    let (start, end) = window(o, &raw)?;
    let period = (end - start) / c.orbit as f64;
    let asap = o.kind == "asap7";
    let explicit = asap || o.expanded;
    let scale = if explicit { c.copies as f64 } else { 1. };
    let mut indices = vec![0; 2];
    for (i, name) in c.names.iter().enumerate().skip(2) {
        indices.push(match i {
            8..12 if c.tank.is_none() => 0,
            8..12 => raw.index(&format!("i(l{})", i - 8))?,
            16.. => raw.index(&format!("v({name}_0)"))?,
            _ => raw.index(&format!("v({name})"))?,
        });
    }
    let nodes = |s: &Sample| {
        let mut v: Vec<_> = indices.iter().map(|&i| s.at(i)).collect();
        v[0] = 0.;
        v[1] = c.vdd;
        for y in &mut v[8..12] {
            *y *= c.tank.as_ref().map_or(0., |t| t.z);
        }
        if c.shifted {
            v[crate::waveform::CLAMP] = c.low;
        }
        v
    };
    let channels = (0..c.mos.len())
        .map(|i| raw.index(&deck::channel(i, asap)))
        .collect::<Result<Vec<_>>>()?;
    let four = |prefix: &str| {
        (0..4)
            .map(|k| raw.index(&format!("{prefix}{k})")))
            .collect::<Result<Vec<_>>>()
    };
    let taps = four("i(vtap")?;
    let drive = four(if c.tank.is_some() { "v(cmd" } else { "i(vp" })?;
    let sources = ["i(vcore)", "i(vld)", "i(vldb)"]
        .map(|s| raw.index(s))
        .into_iter()
        .collect::<Result<Vec<_>>>()?;
    let battery = if c.tank.is_some() {
        Some((raw.index("i(vbat)")?, raw.index("i(vmid)")?))
    } else {
        None
    };
    let ret = c.shifted.then(|| raw.index("i(vret)")).transpose()?;
    let audit = o
        .corner
        .is_some()
        .then(|| Audit::new(&raw, c))
        .transpose()?;
    let mut times = vec![start];
    times.extend(raw.times.iter().filter(|&&t| t > start && t < end));
    times.push(end);
    let mut e = Ledger::default();
    for (i, &t) in times.iter().enumerate() {
        let dt = (times[(i + 1).min(times.len() - 1)] - times[i.saturating_sub(1)])
            / (2. * c.orbit as f64);
        let s = raw.sample(t);
        let v = nodes(&s);
        let mut dc = -(1..4).map(|j| v[j] * s.at(sources[j - 1])).sum::<f64>() * dt;
        if let Some(idx) = ret {
            dc -= c.low * s.at(idx) * dt;
        }
        if let Some(meter) = &audit {
            meter.step(&mut e, c, &v, &s, dt);
        }
        e.core += dc;
        e.battery += dc;
        if let Some((bat, mid)) = battery {
            e.battery -= c.vdd * (s.at(bat) + 0.5 * s.at(mid)) * dt;
        }
        for k in 0..4 {
            let tree = s.at(taps[k]);
            e.port(v[12 + k] * tree * dt);
            e.tree += c.r[k] * tree * tree * dt;
            let cmd = s.at(drive[k]);
            if let Some(tank) = &c.tank {
                e.pilot += (c.vdd * cmd.max(0.) - v[4 + k] * cmd) * dt;
                e.coil += tank.loss * v[8 + k].powi(2) / tank.z * dt;
            } else {
                e.battery -= v[4 + k] * cmd * dt;
            }
        }
        for (m, &idx) in c.mos.iter().zip(&channels) {
            let [g, d, source] = m.nodes.map(|j| v[j]);
            let bias = if m.body == 1 {
                d.max(source) - g
            } else {
                g - d.min(source)
            };
            let drop = (d - source).abs();
            let loss = s.at(idx).abs() * drop * scale * dt;
            let bucket = if bias < 0.1 * c.vdd {
                1
            } else if drop > 0.1 * c.vdd {
                2
            } else {
                0
            };
            e.channel[bucket] += loss;
            if m.weak {
                e.weak += loss;
                if d < source {
                    e.reverse += loss;
                }
            }
        }
    }
    if audit.is_some() {
        e.mos_work -= e.conduction() + e.junction;
        e.validate()
            .map_err(|why| format!("SPICE {why}, junction {} J", e.junction))?;
    }
    let initial = nodes(&raw.sample(start));
    let last = nodes(&raw.sample(end));
    e.storage = (stored(c, &last) - stored(c, &initial)) / c.orbit as f64;
    let closure = initial
        .iter()
        .zip(&last)
        .map(|(a, b)| (a - b).abs())
        .fold(0., f64::max);
    let trace = (1..=o.steps * c.orbit)
        .map(|i| nodes(&raw.sample(start + period * i as f64 / o.steps as f64)))
        .collect();
    let mut extra_bits = 0;
    if explicit {
        for copy in 1..c.copies {
            for bit in &c.bits {
                let [a, b] = bit
                    .pair
                    .map(|j| raw.index(&format!("v({}_{copy})", c.names[j])));
                let (a, b) = (a?, b?);
                for cycle in 0..c.orbit {
                    let s =
                        raw.sample(start + period * (cycle as f64 + (bit.phase + 1) as f64 / 4.));
                    let sign = if bit.values[cycle % bit.values.len()] == 1 {
                        1.
                    } else {
                        -1.
                    };
                    if ((s.at(b) - s.at(a)) * sign).partial_cmp(&(0.5 * c.vdd))
                        != Some(std::cmp::Ordering::Greater)
                    {
                        return Err(format!("bad word in replica {copy}"));
                    }
                    extra_bits += 1;
                }
            }
        }
    }
    Ok(Reference {
        trace,
        period,
        ledger: e,
        closure,
        elapsed,
        extra_bits,
    })
}

struct Audit {
    probes: Vec<(usize, usize)>,
    caps: Vec<usize>,
    junction: Vec<(usize, usize)>,
}

impl Audit {
    fn new(raw: &Raw, c: &crate::circuit::Circuit) -> Result<Self> {
        let probes = deck::sensed_nodes(c)
            .into_iter()
            .map(|i| Ok((i, raw.index(&format!("i(vsense{i})"))?)))
            .collect::<Result<_>>()?;
        let caps = (0..c.caps.len())
            .map(|i| raw.index(&format!("@c0_{i}[i]")))
            .collect::<Result<_>>()?;
        let junction = (0..c.mos.len())
            .map(|i| {
                Ok((
                    raw.index(&format!("@m0_{i}[ibd]"))?,
                    raw.index(&format!("@m0_{i}[ibs]"))?,
                ))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            probes,
            caps,
            junction,
        })
    }

    fn step(&self, e: &mut Ledger, c: &crate::circuit::Circuit, v: &[f64], s: &Sample, dt: f64) {
        for &(i, col) in &self.probes {
            e.mos_work += v[i] * s.at(col) * dt;
        }
        for (&(a, b, _), &col) in c.caps.iter().zip(&self.caps) {
            e.cap_work += (v[a] - v[b]) * s.at(col) * dt;
        }
        for (m, &(bd, bs)) in c.mos.iter().zip(&self.junction) {
            let [_, d, source] = m.nodes;
            let sign = if m.body == 1 { -1. } else { 1. };
            e.junction +=
                sign * ((v[m.body] - v[d]) * s.at(bd) + (v[m.body] - v[source]) * s.at(bs)) * dt;
        }
    }
}

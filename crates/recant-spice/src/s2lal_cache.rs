//! A resumable result cache for the S2LAL sweep (issue #88): each finished
//! simulation is appended as one line to a text file, so a sweep that is
//! stopped (the host may restart) resumes where it was. One line is a kind,
//! a key and the values, tab-separated; numbers are written in Rust's
//! shortest round-trip form, so a cached result reads back bit for bit.
//! The key holds every input of the run; the cache must be discarded when
//! the code that produces the results changes. An entry that does not parse
//! (a line cut short when a run was stopped) counts as missing.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::PathBuf;

use crate::energy::Flow;
use crate::s2lal_bench::Outcome;
use crate::s2lal_leakage::Leak;
use crate::s2lal_reference::Cmos;

/// The cache: its file (if any) and the entries read or added.
#[derive(Debug, Default)]
pub struct Cache {
    path: Option<PathBuf>,
    map: HashMap<String, Vec<String>>,
    frozen: bool,
}

fn clean(s: &str) -> String {
    s.replace(['\t', '\n'], " ")
}

fn num(v: &[String], k: usize) -> Result<f64, String> {
    v.get(k)
        .ok_or("short cache line")?
        .parse()
        .map_err(|e| format!("cache value {k}: {e}"))
}

/// `Outcome` as cache values.
fn outcome_values(o: &Outcome) -> Vec<String> {
    let mut v = vec![o.ops.to_string()];
    for f in o.phases.iter().chain([&o.data, &o.supply]) {
        v.extend([f.delivered.to_string(), f.returned.to_string()]);
    }
    v.push(o.swing_error.to_string());
    v.push(clean(&o.worst));
    match &o.track {
        Some((e, at)) => v.extend([e.to_string(), clean(at)]),
        None => v.extend(["none".into(), String::new()]),
    }
    v.push(o.devices.map_or("none".into(), |d| d.to_string()));
    v.extend([
        o.loads.to_string(),
        o.transistors.to_string(),
        o.points.to_string(),
    ]);
    // appended by issue #269 (lines written before have no clamps)
    v.extend([
        o.clamps.delivered.to_string(),
        o.clamps.returned.to_string(),
    ]);
    v
}

fn outcome_from(v: &[String]) -> Result<Outcome, String> {
    let flow = |k: usize| -> Result<Flow, String> {
        Ok(Flow {
            delivered: num(v, k)?,
            returned: num(v, k + 1)?,
        })
    };
    let phases = (0..8)
        .map(|i| flow(1 + 2 * i))
        .collect::<Result<Vec<_>, _>>()?;
    let opt = |k: usize| -> Result<Option<f64>, String> {
        if v.get(k).map(String::as_str) == Some("none") {
            Ok(None)
        } else {
            num(v, k).map(Some)
        }
    };
    Ok(Outcome {
        ops: num(v, 0)? as usize,
        phases,
        data: flow(17)?,
        supply: flow(19)?,
        swing_error: num(v, 21)?,
        worst: v.get(22).cloned().unwrap_or_default(),
        track: opt(23)?.map(|e| (e, v.get(24).cloned().unwrap_or_default())),
        devices: opt(25)?,
        loads: num(v, 26)?,
        transistors: num(v, 27)? as usize,
        points: num(v, 28)? as usize,
        clamps: if v.len() > 29 {
            flow(29)?
        } else {
            Flow::default()
        },
    })
}

impl Cache {
    /// A cache backed by `path` (read if it exists), or in memory only.
    pub fn open(path: Option<PathBuf>) -> Result<Cache, String> {
        let mut map = HashMap::new();
        if let Some(p) = &path
            && let Ok(text) = std::fs::read_to_string(p)
        {
            for line in text.lines() {
                let mut w = line.split('\t').map(String::from);
                if let (Some(kind), Some(key)) = (w.next(), w.next()) {
                    map.insert(format!("{kind}\t{key}"), w.collect());
                }
            }
        }
        Ok(Cache {
            path,
            map,
            frozen: false,
        })
    }

    /// From now on, compute nothing: a missing entry is an error
    /// (a report from finished runs only).
    pub fn freeze(&mut self) {
        self.frozen = true;
    }

    /// Whether [`Cache::freeze`] was called.
    pub fn frozen(&self) -> bool {
        self.frozen
    }

    fn missing<T>(&self, key: &str) -> Result<T, String> {
        Err(format!("{key}: not in the frozen cache"))
    }

    /// Entries held.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Whether the cache is empty.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    fn put(&mut self, kind: &str, key: &str, v: Vec<String>) -> Result<(), String> {
        let k = format!("{kind}\t{}", clean(key));
        if let Some(p) = &self.path {
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .map_err(|e| format!("{}: {e}", p.display()))?;
            // one write per line, so a stopped run leaves at most one
            // truncated last line, which fails to parse and is recomputed
            f.write_all(format!("{k}\t{}\n", v.join("\t")).as_bytes())
                .map_err(|e| e.to_string())?;
        }
        self.map.insert(k, v);
        Ok(())
    }

    fn get(&self, kind: &str, key: &str) -> Option<&Vec<String>> {
        self.map.get(&format!("{kind}\t{}", clean(key)))
    }

    /// The cached cell run `key`, or `run` it and cache the result.
    pub fn outcome(
        &mut self,
        key: &str,
        run: impl FnOnce() -> Result<Outcome, String>,
    ) -> Result<Outcome, String> {
        if let Some(Ok(o)) = self.get("cell", key).map(|v| outcome_from(v)) {
            return Ok(o);
        }
        if self.frozen {
            return self.missing(key);
        }
        let o = run()?;
        self.put("cell", key, outcome_values(&o))?;
        Ok(o)
    }

    /// The cached conventional inverter run `key`.
    pub fn cmos(
        &mut self,
        key: &str,
        run: impl FnOnce() -> Result<Cmos, String>,
    ) -> Result<Cmos, String> {
        if let Some(v) = self.get("cmos", key)
            && let (Ok(per_cycle), Ok(supply), Ok(swing_error)) = (num(v, 0), num(v, 1), num(v, 2))
        {
            return Ok(Cmos {
                per_cycle,
                supply,
                swing_error,
            });
        }
        if self.frozen {
            return self.missing(key);
        }
        let c = run()?;
        let v = [c.per_cycle, c.supply, c.swing_error]
            .map(|x| x.to_string())
            .to_vec();
        self.put("cmos", key, v)?;
        Ok(c)
    }

    /// The cached leakage measurement `key`.
    pub fn leak(
        &mut self,
        key: &str,
        run: impl FnOnce() -> Result<Leak, String>,
    ) -> Result<Leak, String> {
        if let Some(v) = self.get("leak", key)
            && let (Ok(power), Ok(lo), Ok(hi), Ok(states)) =
                (num(v, 0), num(v, 1), num(v, 2), num(v, 3))
        {
            return Ok(Leak {
                power,
                range: (lo, hi),
                states: states as usize,
            });
        }
        if self.frozen {
            return self.missing(key);
        }
        let l = run()?;
        let v = [l.power, l.range.0, l.range.1, l.states as f64]
            .map(|x| x.to_string())
            .to_vec();
        self.put("leak", key, v)?;
        Ok(l)
    }

    /// The reason a run `key` could not finish (a tool error, not a
    /// result), if one was recorded.
    pub fn error(&self, key: &str) -> Option<String> {
        self.get("err", key).map(|v| v.join(" "))
    }

    /// Record why run `key` could not finish.
    pub fn put_error(&mut self, key: &str, reason: &str) -> Result<(), String> {
        if self.frozen {
            return Ok(());
        }
        let first = reason.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        self.put("err", key, vec![clean(first)])
    }

    /// The cached numbers `key` (RC flows, inverter leakage).
    pub fn numbers(
        &mut self,
        key: &str,
        run: impl FnOnce() -> Result<Vec<f64>, String>,
    ) -> Result<Vec<f64>, String> {
        if let Some(Ok(x)) = self
            .get("num", key)
            .map(|v| (0..v.len()).map(|k| num(v, k)).collect())
        {
            return Ok(x);
        }
        if self.frozen {
            return self.missing(key);
        }
        let x = run()?;
        self.put("num", key, x.iter().map(|x| x.to_string()).collect())?;
        Ok(x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_through_the_file() {
        let path =
            std::env::temp_dir().join(format!("recant-s2lal-cache-{}.tsv", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let f = |d: f64| Flow {
            delivered: d,
            returned: d / 3.0,
        };
        let o = Outcome {
            ops: 4,
            phases: (0..8).map(|i| f(1e-16 * (i + 1) as f64)).collect(),
            data: f(2e-19),
            supply: f(1.0 / 7.0),
            clamps: f(3e-18),
            swing_error: 1.2e-4,
            worst: "q0h\tbad\nline".into(),
            track: Some((0.01, "at x".into())),
            devices: None,
            loads: -1e-40,
            transistors: 156,
            points: 4321,
        };
        let mut c = Cache::open(Some(path.clone())).unwrap();
        let got = c.outcome("cswap LVT", || Ok(o.clone())).unwrap();
        assert_eq!(got, o);
        c.numbers("rc 1", || Ok(vec![0.1, 1.0 / 3.0])).unwrap();
        let mut d = Cache::open(Some(path.clone())).unwrap();
        assert_eq!(d.len(), 2);
        let back = d
            .outcome("cswap LVT", || Err("must not run".into()))
            .unwrap();
        assert_eq!(
            back,
            Outcome {
                worst: "q0h bad line".into(),
                ..o
            }
        );
        assert_eq!(
            d.numbers("rc 1", || Err("no".into())).unwrap(),
            [0.1, 1.0 / 3.0]
        );
        d.put_error("tg 1", "\nngspice: timestep too small\nmore")
            .unwrap();
        assert_eq!(
            d.error("tg 1").as_deref(),
            Some("ngspice: timestep too small")
        );
        let e = Cache::open(Some(path.clone())).unwrap();
        assert_eq!(
            e.error("tg 1").as_deref(),
            Some("ngspice: timestep too small")
        );
        assert!(e.error("rc 1").is_none());
        let mut f = Cache::open(Some(path.clone())).unwrap();
        f.freeze();
        assert!(f.frozen() && f.numbers("rc 2", || Ok(vec![1.0])).is_err());
        assert_eq!(
            f.numbers("rc 1", || Err("no".into())).unwrap(),
            [0.1, 1.0 / 3.0]
        );
        let _ = std::fs::remove_file(&path);
    }
}

//! Toggle counts from a VCD file, and the activity factor α_CMOS.
//!
//! A net is one bit of one VCD identifier code declared as a `wire` or
//! `reg` in the counted scope: signals that share a code (a port and the
//! wire it drives) are the same net and count once; parameters, integers,
//! reals and events are not nets. A toggle is a change between 0 and 1;
//! changes to or from X or Z, and the initial values of the `$dumpvars`
//! block, are not toggles.
//!
//! Definitions, over the window from the first to the last time stamp,
//! with `N` nets, `T` toggles in all and `C` clock periods in the window:
//!
//! - toggle density `D = T / (N C)`: toggles per net per cycle;
//! - `α_CMOS = D / 2`: rising (0→1) transitions per net per cycle, the α
//!   of `P = α C V² f`.
//!
//! Both are given for the data nets, which leave out the clock network
//! (the nets [`crate::netlist::ClockTree`] finds: the `clk` port, the
//! clock-tree nets and the gated clocks), and for all nets.
//!
//! The file is read as a stream, line by line: a timed gate-level VCD of
//! this flow is about 1 GB.

use std::collections::HashMap;
use std::io::BufRead;

/// Toggle counts of one VCD file.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Toggles {
    /// Data nets (not the clock network).
    pub data_nets: u64,
    /// Toggles of the data nets.
    pub data_toggles: u64,
    /// Clock-network nets.
    pub clock_nets: u64,
    /// Toggles of the clock-network nets.
    pub clock_toggles: u64,
    /// Toggles of each clock-network net, by every name it has in the
    /// scope ([`crate::netlist::canonical`]).
    pub clock_by_net: HashMap<String, u64>,
    /// First and last time stamp, in the file's time unit.
    pub time: (u64, u64),
    /// The file's time unit in seconds.
    pub timescale_s: f64,
}

impl Toggles {
    /// The window from the first to the last time stamp, seconds.
    pub fn seconds(&self) -> f64 {
        (self.time.1 - self.time.0) as f64 * self.timescale_s
    }

    /// Data-net toggle density per cycle over `cycles` clock periods.
    pub fn data_density(&self, cycles: f64) -> f64 {
        self.data_toggles as f64 / (self.data_nets as f64 * cycles)
    }

    /// α_CMOS of the data nets.
    pub fn alpha(&self, cycles: f64) -> f64 {
        self.data_density(cycles) / 2.0
    }

    /// Toggle density over all nets, the clock network included.
    pub fn all_density(&self, cycles: f64) -> f64 {
        (self.data_toggles + self.clock_toggles) as f64
            / ((self.data_nets + self.clock_nets) as f64 * cycles)
    }
}

fn timescale(spec: &str) -> Result<f64, String> {
    let unit_at = spec
        .find(|c: char| c.is_ascii_alphabetic())
        .ok_or(format!("timescale {spec:?}"))?;
    let n: f64 = spec[..unit_at]
        .parse()
        .map_err(|_| format!("timescale {spec:?}"))?;
    let unit = match &spec[unit_at..] {
        "s" => 1.0,
        "ms" => 1e-3,
        "us" => 1e-6,
        "ns" => 1e-9,
        "ps" => 1e-12,
        "fs" => 1e-15,
        u => return Err(format!("timescale unit {u:?}")),
    };
    Ok(n * unit)
}

/// One counted net group (a VCD identifier code).
struct Var {
    clock: bool,
    names: Vec<String>,
    value: Vec<u8>,
    toggles: u64,
}

/// The whitespace-separated words of a line-oriented reader.
struct Words<R> {
    reader: R,
    line: String,
    words: Vec<String>,
}

impl<R: BufRead> Words<R> {
    fn next(&mut self) -> Result<Option<String>, String> {
        while self.words.is_empty() {
            self.line.clear();
            if self
                .reader
                .read_line(&mut self.line)
                .map_err(|e| e.to_string())?
                == 0
            {
                return Ok(None);
            }
            self.words = self
                .line
                .split_ascii_whitespace()
                .rev()
                .map(str::to_string)
                .collect();
        }
        Ok(self.words.pop())
    }

    fn need(&mut self, what: &str) -> Result<String, String> {
        self.next()?.ok_or(format!("VCD ends inside {what}"))
    }

    /// Words up to the next `$end`, which is consumed.
    fn until_end(&mut self, what: &str) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        loop {
            let w = self.need(what)?;
            if w == "$end" {
                return Ok(out);
            }
            out.push(w);
        }
    }
}

/// The toggles of every VCD file of `paths`, by path, as [`count`] gives
/// them for the scope `tb.dut`, `jobs` files at a time (the summary reads
/// tens of gigabytes). Every file must exist: none is read otherwise. A
/// reader's panic reaches the caller through the thread scope.
pub fn count_files(
    paths: &[std::path::PathBuf],
    jobs: usize,
    is_clock: &(dyn Fn(&str) -> bool + Sync),
) -> Result<HashMap<std::path::PathBuf, Toggles>, String> {
    if let Some(p) = paths.iter().find(|p| !p.exists()) {
        return Err(format!("{}: no such file", p.display()));
    }
    let out = std::sync::Mutex::new(HashMap::new());
    crate::flow::each(jobs, paths, &|p| {
        let file = std::fs::File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let t = count(std::io::BufReader::new(file), &["tb", "dut"], is_clock)
            .map_err(|e| format!("{}: {e}", p.display()))?;
        out.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(p.clone(), t);
        Ok(())
    })?;
    Ok(out
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner))
}

/// Count the toggles of the nets declared in `scope` (for example
/// `["tb", "dut"]`) of a VCD stream; the supply nets `VDD` and `VSS` are
/// left out, and a net whose name `is_clock` accepts is a clock net.
pub fn count<R: BufRead>(
    reader: R,
    scope: &[&str],
    is_clock: &dyn Fn(&str) -> bool,
) -> Result<Toggles, String> {
    let mut words = Words {
        reader,
        line: String::new(),
        words: Vec::new(),
    };
    let mut path: Vec<String> = Vec::new();
    // identifier code -> counted net group; widths of every code
    let mut vars: HashMap<String, Var> = HashMap::new();
    let mut widths: HashMap<String, usize> = HashMap::new();
    let mut out = Toggles::default();
    while let Some(w) = words.next()? {
        match w.as_str() {
            "$timescale" => out.timescale_s = timescale(&words.until_end("$timescale")?.concat())?,
            "$scope" => {
                let f = words.until_end("$scope")?;
                path.push(f.get(1).ok_or("$scope without a name")?.clone());
            }
            "$upscope" => {
                words.until_end("$upscope")?;
                path.pop();
            }
            "$var" => {
                let f = words.until_end("$var")?;
                let [kind, width, id, name, ..] = f.as_slice() else {
                    return Err(format!("truncated $var {f:?}"));
                };
                let width: usize = width.parse().map_err(|_| format!("$var width {width:?}"))?;
                widths.insert(id.clone(), width);
                let net = matches!(
                    kind.as_str(),
                    "wire" | "reg" | "tri" | "wand" | "wor" | "supply0" | "supply1"
                );
                if net && path == scope && !matches!(name.as_str(), "VDD" | "VSS") {
                    let v = vars.entry(id.clone()).or_insert(Var {
                        clock: false,
                        names: Vec::new(),
                        value: vec![b'x'; width],
                        toggles: 0,
                    });
                    if is_clock(name) {
                        v.clock = true;
                        v.names.push(crate::netlist::canonical(name));
                    }
                }
            }
            "$enddefinitions" => {
                words.until_end("$enddefinitions")?;
                break;
            }
            _ if w.starts_with('$') => {
                words.until_end(&w)?;
            }
            _ => return Err(format!("unexpected VCD header word {w:?}")),
        }
    }
    let mut first = None;
    let mut initial = false;
    while let Some(w) = words.next()? {
        let b = w.as_bytes();
        match b[0] {
            b'#' => {
                let t: u64 = w[1..].parse().map_err(|_| format!("time {w:?}"))?;
                let t0 = *first.get_or_insert(t);
                out.time = (t0, t);
            }
            b'$' => match w.as_str() {
                "$comment" => {
                    words.until_end("$comment")?;
                }
                "$dumpvars" | "$dumpon" | "$dumpoff" | "$dumpall" => initial = true,
                "$end" => initial = false,
                _ => {}
            },
            b'0' | b'1' | b'x' | b'X' | b'z' | b'Z' => {
                if !widths.contains_key(&w[1..]) {
                    return Err(format!("unknown VCD id {:?}", &w[1..]));
                }
                change(&mut vars, &w[1..], &b[..1], initial);
            }
            b'b' | b'B' => {
                let id = words.need("a vector change")?;
                if !widths.contains_key(&id) {
                    return Err(format!("unknown VCD id {id:?}"));
                }
                change(&mut vars, &id, &b[1..], initial);
            }
            b'r' | b'R' | b's' | b'S' => {
                words.need("a real or string change")?;
            }
            _ => return Err(format!("unexpected VCD word {w:?}")),
        }
    }
    for v in vars.values() {
        let (nets, toggles) = if v.clock {
            (&mut out.clock_nets, &mut out.clock_toggles)
        } else {
            (&mut out.data_nets, &mut out.data_toggles)
        };
        *nets += v.value.len() as u64;
        *toggles += v.toggles;
        for n in &v.names {
            out.clock_by_net.insert(n.clone(), v.toggles);
        }
    }
    Ok(out)
}

fn change(vars: &mut HashMap<String, Var>, id: &str, bits: &[u8], initial: bool) {
    let Some(v) = vars.get_mut(id) else { return };
    let w = v.value.len();
    // a vector value is left-extended with 0, or with its X or Z
    let pad = match bits.first() {
        Some(b'x' | b'X') => b'x',
        Some(b'z' | b'Z') => b'z',
        _ => b'0',
    };
    for i in 0..w {
        let new = if i + bits.len() >= w {
            bits[i + bits.len() - w]
        } else {
            pad
        }
        .to_ascii_lowercase();
        let old = std::mem::replace(&mut v.value[i], new);
        if !initial && matches!((old, new), (b'0', b'1') | (b'1', b'0')) {
            v.toggles += 1;
        }
    }
}

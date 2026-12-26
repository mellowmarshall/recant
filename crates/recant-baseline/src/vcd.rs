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
        self.time.1.saturating_sub(self.time.0) as f64 * self.timescale_s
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

enum Value {
    Bit(u8),
    Bits(Vec<u8>),
}

impl Value {
    fn new(width: usize) -> Self {
        if width == 1 {
            Self::Bit(b'x')
        } else {
            Self::Bits(vec![b'x'; width])
        }
    }

    fn width(&self) -> usize {
        match self {
            Self::Bit(_) => 1,
            Self::Bits(v) => v.len(),
        }
    }
}

/// One counted net group (a VCD identifier code).
struct Var {
    clock: bool,
    names: Vec<String>,
    value: Value,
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

const UNKNOWN: u32 = 0;
const IGNORED: u32 = 1;
const ASCII_BASE: u8 = b'!';
const ASCII_SPAN: usize = 94;
const ASCII_SPAN2: usize = ASCII_SPAN * ASCII_SPAN;
const ASCII_SPAN3: usize = ASCII_SPAN2 * ASCII_SPAN;

fn idx2(a: u8, b: u8) -> usize {
    (a - ASCII_BASE) as usize * ASCII_SPAN + (b - ASCII_BASE) as usize
}

fn idx3(a: u8, b: u8, c: u8) -> usize {
    idx2(a, b) * ASCII_SPAN + (c - ASCII_BASE) as usize
}

struct IdTable {
    one: [u32; ASCII_SPAN],
    two: Vec<u32>,
    three: Vec<u32>,
    other: HashMap<Box<[u8]>, u32>,
}

impl IdTable {
    fn get(&self, id: &[u8]) -> u32 {
        match id {
            [a] if a.is_ascii_graphic() => self.one[(*a - ASCII_BASE) as usize],
            [a, b] if a.is_ascii_graphic() && b.is_ascii_graphic() => {
                let idx = idx2(*a, *b);
                self.two.get(idx).copied().unwrap_or(UNKNOWN)
            }
            [a, b, c] if id.iter().all(u8::is_ascii_graphic) => {
                let idx = idx3(*a, *b, *c);
                self.three.get(idx).copied().unwrap_or(UNKNOWN)
            }
            _ => self.other.get(id).copied().unwrap_or(UNKNOWN),
        }
    }

    fn set(&mut self, id: &[u8], slot: u32) {
        match id {
            [a] if a.is_ascii_graphic() => self.one[(*a - ASCII_BASE) as usize] = slot,
            [a, b] if a.is_ascii_graphic() && b.is_ascii_graphic() => {
                if self.two.is_empty() {
                    self.two.resize(ASCII_SPAN2, UNKNOWN);
                }
                self.two[idx2(*a, *b)] = slot;
            }
            [a, b, c] if id.iter().all(u8::is_ascii_graphic) => {
                if self.three.is_empty() {
                    self.three.resize(ASCII_SPAN3, UNKNOWN);
                }
                self.three[idx3(*a, *b, *c)] = slot;
            }
            _ => {
                self.other.insert(Box::from(id), slot);
            }
        }
    }

    fn declare_known(&mut self, id: &[u8]) {
        if self.get(id) == UNKNOWN {
            self.set(id, IGNORED);
        }
    }

    fn var_mut<'a>(&mut self, id: &[u8], vars: &'a mut Vec<Var>, width: usize) -> &'a mut Var {
        let slot = self.get(id);
        let idx = if slot >= 2 {
            (slot - 2) as usize
        } else {
            let idx = vars.len();
            vars.push(Var {
                clock: false,
                names: Vec::new(),
                value: Value::new(width),
                toggles: 0,
            });
            let slot = u32::try_from(idx + 2).expect("VCD var count");
            self.set(id, slot);
            idx
        };
        &mut vars[idx]
    }
}

enum Pending {
    None,
    Comment,
    Vector,
    SkipId,
}

fn next_word<'a>(line: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    let rest = &line[*pos..];
    let skip = rest.iter().position(|b| !b.is_ascii_whitespace())?;
    let start = *pos + skip;
    let len = line[start..]
        .iter()
        .position(u8::is_ascii_whitespace)
        .unwrap_or(line.len() - start);
    *pos = start + len;
    Some(&line[start..*pos])
}

fn parse_time(tok: &[u8]) -> Result<u64, String> {
    if let Ok(s) = std::str::from_utf8(&tok[1..])
        && let Ok(t) = s.parse::<u64>()
    {
        return Ok(t);
    }
    let w = String::from_utf8_lossy(tok);
    Err(format!("time {w:?}"))
}

fn apply_slot(v: &mut [Var], slot: u32, id: &[u8], bits: &[u8], init: bool) -> Result<(), String> {
    if slot == UNKNOWN {
        let s = String::from_utf8_lossy(id);
        return Err(format!("unknown VCD id {s:?}"));
    }
    if slot >= 2 {
        change(&mut v[(slot - 2) as usize], bits, init);
    }
    Ok(())
}

fn count_body<R: BufRead>(
    mut reader: R,
    mut tail: Vec<String>,
    ids: &IdTable,
    vars: &mut [Var],
) -> Result<(u64, u64), String> {
    let mut first = None;
    let mut time = (0, 0);
    let mut initial = false;
    let mut pending = Pending::None;
    let mut pending_bits = Vec::new();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        if let Some(w) = tail.pop() {
            buf.extend_from_slice(w.as_bytes());
        } else {
            let n = reader
                .read_until(b'\n', &mut buf)
                .map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
        }
        let mut pos = 0;
        while let Some(tok) = next_word(&buf, &mut pos) {
            match pending {
                Pending::Comment => {
                    if tok == b"$end" {
                        pending = Pending::None;
                    }
                    continue;
                }
                Pending::Vector => {
                    pending = Pending::None;
                    let slot = ids.get(tok);
                    apply_slot(vars, slot, tok, &pending_bits, initial)?;
                    continue;
                }
                Pending::SkipId => {
                    pending = Pending::None;
                    continue;
                }
                Pending::None => {}
            }
            match tok[0] {
                b'#' => {
                    let t = parse_time(tok)?;
                    let t0 = *first.get_or_insert(t);
                    time = (t0, t);
                }
                b'$' => match tok {
                    b"$comment" => pending = Pending::Comment,
                    b"$dumpvars" | b"$dumpon" | b"$dumpoff" | b"$dumpall" => initial = true,
                    b"$end" => initial = false,
                    _ => {}
                },
                b'0' | b'1' | b'x' | b'X' | b'z' | b'Z' => {
                    let id = &tok[1..];
                    apply_slot(vars, ids.get(id), id, &tok[..1], initial)?;
                }
                b'b' | b'B' => {
                    if let Some(id) = next_word(&buf, &mut pos) {
                        apply_slot(vars, ids.get(id), id, &tok[1..], initial)?;
                    } else {
                        pending_bits.clear();
                        pending_bits.extend_from_slice(&tok[1..]);
                        pending = Pending::Vector;
                    }
                }
                b'r' | b'R' | b's' | b'S' => {
                    if next_word(&buf, &mut pos).is_none() {
                        pending = Pending::SkipId;
                    }
                }
                _ => {
                    let w = String::from_utf8_lossy(tok);
                    return Err(format!("unexpected VCD word {w:?}"));
                }
            }
        }
    }
    match pending {
        Pending::None => Ok(time),
        Pending::Comment => Err("VCD ends inside $comment".to_string()),
        Pending::Vector => Err("VCD ends inside a vector change".to_string()),
        Pending::SkipId => Err("VCD ends inside a real or string change".to_string()),
    }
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
    let mut ids = IdTable {
        one: [UNKNOWN; ASCII_SPAN],
        two: Vec::new(),
        three: Vec::new(),
        other: HashMap::new(),
    };
    let mut vars: Vec<Var> = Vec::new();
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
                let id_bytes = id.as_bytes();
                ids.declare_known(id_bytes);
                let net = matches!(
                    kind.as_str(),
                    "wire" | "reg" | "tri" | "wand" | "wor" | "supply0" | "supply1"
                );
                if net && path == scope && !matches!(name.as_str(), "VDD" | "VSS") {
                    let v = ids.var_mut(id_bytes, &mut vars, width);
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
    out.time = count_body(words.reader, words.words, &ids, &mut vars)?;
    for v in vars {
        let (nets, toggles) = if v.clock {
            (&mut out.clock_nets, &mut out.clock_toggles)
        } else {
            (&mut out.data_nets, &mut out.data_toggles)
        };
        *nets += v.value.width() as u64;
        *toggles += v.toggles;
        for n in v.names {
            out.clock_by_net.insert(n, v.toggles);
        }
    }
    Ok(out)
}

fn change(v: &mut Var, bits: &[u8], initial: bool) {
    match &mut v.value {
        Value::Bit(slot) => {
            let new = bits.last().map_or(b'0', u8::to_ascii_lowercase);
            let old = std::mem::replace(slot, new);
            if !initial && matches!((old, new), (b'0', b'1') | (b'1', b'0')) {
                v.toggles += 1;
            }
        }
        Value::Bits(value) => {
            let w = value.len();
            let pad = match bits.first() {
                Some(b'x' | b'X') => b'x',
                Some(b'z' | b'Z') => b'z',
                _ => b'0',
            };
            for (i, slot) in value.iter_mut().enumerate() {
                let new = if i + bits.len() >= w {
                    bits[i + bits.len() - w]
                } else {
                    pad
                }
                .to_ascii_lowercase();
                let old = std::mem::replace(slot, new);
                if !initial && matches!((old, new), (b'0', b'1') | (b'1', b'0')) {
                    v.toggles += 1;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "vcd_tests.rs"]
mod tests;

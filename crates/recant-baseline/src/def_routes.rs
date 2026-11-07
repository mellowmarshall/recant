//! The routed wires of each net in a DEF (`write_def` of the routed design,
//! issue #17): length per routing layer and vias per cut layer, the pins,
//! and the net's `USE`.
//!
//! A `+ ROUTED`/`NEW` path starts on a layer; each point `( x y [ext] )`
//! (`*` repeats the previous coordinate) extends the wire on the current
//! layer by the Manhattan distance from the previous point, and a via
//! `VIAab` moves the path between `Ma` and `Mb` at the current point.
//! `TAPER` and a net's `+ NONDEFAULTRULE` (the CTS clock nets' wider
//! spacing) are skipped; any other word is an error (the routes of the
//! Baseline A flow use only these).

use std::collections::BTreeMap;

/// One net's routes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NetRoute {
    /// Pins `(instance or PIN, pin)`.
    pub pins: Vec<(String, String)>,
    /// `SIGNAL`, `CLOCK`, …
    pub usage: String,
    /// Routed length per layer (`M1` …), µm.
    pub len_um: BTreeMap<String, f64>,
    /// Vias per cut layer (`V1` = `VIA12`, …).
    pub vias: BTreeMap<String, usize>,
}

impl NetRoute {
    /// Total routed length, µm.
    pub fn length(&self) -> f64 {
        self.len_um.values().sum()
    }

    /// Total vias.
    pub fn via_count(&self) -> usize {
        self.vias.values().sum()
    }
}

/// The layers `(lower, upper)` of a via named `VIAab`.
fn via_layers(name: &str) -> Option<(u32, u32)> {
    let d = name.strip_prefix("VIA")?;
    let mut c = d.chars();
    let (a, b) = (c.next()?.to_digit(10)?, c.next()?.to_digit(10)?);
    (c.next().is_none() && b == a + 1).then_some((a, b))
}

fn layer_num(name: &str) -> Result<u32, String> {
    name.strip_prefix('M')
        .and_then(|k| k.parse().ok())
        .ok_or(format!("route layer {name:?}"))
}

struct Path {
    layer: u32,
    at: Option<(i64, i64)>,
}

/// Read the `NETS` section of a DEF text: `(name, routes)` in file order.
pub fn parse(def: &str) -> Result<Vec<(String, NetRoute)>, String> {
    let dbu: f64 = def
        .lines()
        .find_map(|l| l.trim().strip_prefix("UNITS DISTANCE MICRONS"))
        .and_then(|s| s.trim().trim_end_matches(';').trim().parse().ok())
        .ok_or("DEF without UNITS DISTANCE MICRONS")?;
    let start = def.find("\nNETS ").ok_or("DEF without a NETS section")?;
    let end = def[start..]
        .find("\nEND NETS")
        .ok_or("NETS section without END NETS")?;
    let body = &def[start..start + end];
    let body = &body[body.find(';').ok_or("NETS header")? + 1..];
    let mut out = Vec::new();
    for stmt in body.split(';') {
        let toks: Vec<&str> = stmt.split_whitespace().collect();
        if toks.is_empty() {
            continue;
        }
        if toks[0] != "-" || toks.len() < 2 {
            return Err(format!("net statement {:?}", &toks[..toks.len().min(4)]));
        }
        out.push((toks[1].to_string(), net(&toks[2..], dbu)?));
    }
    Ok(out)
}

fn coord(tok: &str, prev: Option<i64>) -> Result<i64, String> {
    if tok == "*" {
        prev.ok_or("`*` without a previous point".into())
    } else {
        tok.parse().map_err(|e| format!("coordinate {tok:?}: {e}"))
    }
}

fn net(toks: &[&str], dbu: f64) -> Result<NetRoute, String> {
    let mut n = NetRoute::default();
    let mut i = 0;
    let mut path: Option<Path> = None;
    while i < toks.len() {
        match toks[i] {
            "(" if path.is_none() => {
                let close = toks[i..].iter().position(|t| *t == ")").ok_or("pin (")? + i;
                if close != i + 3 {
                    return Err(format!("pin {:?}", &toks[i..=close]));
                }
                n.pins.push((toks[i + 1].into(), toks[i + 2].into()));
                i = close + 1;
            }
            "(" => {
                let p = path.as_mut().expect("in a path");
                let close = toks[i..].iter().position(|t| *t == ")").ok_or("point (")? + i;
                if !(i + 3..=i + 4).contains(&close) {
                    return Err(format!("point {:?}", &toks[i..=close]));
                }
                let x = coord(toks[i + 1], p.at.map(|a| a.0))?;
                let y = coord(toks[i + 2], p.at.map(|a| a.1))?;
                if let Some((px, py)) = p.at {
                    let d = ((x - px).abs() + (y - py).abs()) as f64 / dbu;
                    *n.len_um.entry(format!("M{}", p.layer)).or_insert(0.0) += d;
                }
                p.at = Some((x, y));
                i = close + 1;
            }
            "+" if toks.get(i + 1) == Some(&"USE") => {
                n.usage = toks.get(i + 2).ok_or("+ USE")?.to_string();
                i += 3;
            }
            "+" if matches!(toks.get(i + 1), Some(&"ROUTED")) => {
                let layer = layer_num(toks.get(i + 2).ok_or("ROUTED without a layer")?)?;
                path = Some(Path { layer, at: None });
                i += 3;
            }
            "NEW" => {
                let layer = layer_num(toks.get(i + 1).ok_or("NEW without a layer")?)?;
                path = Some(Path { layer, at: None });
                i += 2;
            }
            "+" if toks.get(i + 1) == Some(&"NONDEFAULTRULE") => i += 3,
            "TAPER" => i += 1,
            "+" => {
                return Err(format!("net option {:?}", toks.get(i + 1)));
            }
            v => {
                let p = path.as_mut().ok_or(format!("word {v:?} outside a route"))?;
                let (a, b) = via_layers(v).ok_or(format!("route word {v:?}"))?;
                p.layer = if p.layer == a {
                    b
                } else if p.layer == b {
                    a
                } else {
                    return Err(format!("{v} on M{}", p.layer));
                };
                *n.vias.entry(format!("V{a}")).or_insert(0) += 1;
                i += 1;
            }
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Two nets as Baseline A's write_def prints them (net _00000_ cut short).
    const DEF: &str = "VERSION 5.8 ;\nUNITS DISTANCE MICRONS 1000 ;\n\
NETS 2 ;\n    - _00000_ ( _16172_ ENA ) ( _12896_ Y ) ( _09356_ A2 ) + USE SIGNAL\n\
      + ROUTED M1 ( 51921 8523 ) VIA12 ( 51957 * ) VIA23 ( * 8019 ) VIA23 ( 52425 * )\n\
     VIA12\n      NEW M2 ( 52425 8019 ) ( 52497 * ) TAPER VIA23 ( * 7749 ) ;\n\
    - clk ( PIN clk ) ( _1_ CLK ) + USE CLOCK + NONDEFAULTRULE CTS_NDR_0 ;\nEND NETS\n";

    #[test]
    fn routes_of_a_written_def() {
        let nets = parse(DEF).expect("parse");
        assert_eq!(nets.len(), 2);
        let (name, n) = &nets[0];
        assert_eq!(name, "_00000_");
        assert_eq!(n.pins.len(), 3);
        assert_eq!(n.pins[1], ("_12896_".to_string(), "Y".to_string()));
        assert_eq!(n.usage, "SIGNAL");
        // M2: 36 + 468 + 72 dbu; M3: 504 + 270 dbu
        assert!((n.len_um["M2"] - 0.576).abs() < 1e-12);
        assert!((n.len_um["M3"] - 0.774).abs() < 1e-12);
        assert!(!n.len_um.contains_key("M1"));
        assert_eq!(n.vias["V1"], 2);
        assert_eq!(n.vias["V2"], 3);
        assert_eq!(n.via_count(), 5);
        assert!((n.length() - 1.35).abs() < 1e-12);
        assert_eq!(nets[1].1.usage, "CLOCK");
        assert_eq!(nets[1].1.pins[0].0, "PIN");
        assert!(parse(&DEF.replace("UNITS DISTANCE MICRONS 1000 ;", "")).is_err());
        assert!(parse(&DEF.replace("TAPER", "STYLE")).is_err());
        assert!(parse(&DEF.replace("NEW M2 ( 52425", "NEW M5 ( 52425")).is_err());
        assert!(parse(&DEF.replace("END NETS", "")).is_err());
        assert_eq!(via_layers("VIA34"), Some((3, 4)));
        assert_eq!(via_layers("VIA35"), None);
    }
}

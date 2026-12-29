#![doc = "SPICE subcircuit reader that flattens a hierarchy to a transistor-level net graph."]

use std::collections::{BTreeMap, HashMap};

use crate::r4lal::region::UnionFind;

const MAX_DEPTH: usize = 12;
const MAX_MULTIPLICITY: f64 = 1024.0;
const MOS_PARAMS: [&str; 10] = ["w", "l", "m", "nf", "ad", "as", "pd", "ps", "nrd", "nrs"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fet {
    pub(crate) pmos: bool,
    pub(crate) w_nm: i64,
    pub(crate) l_nm: i64,
    pub(crate) d: usize,
    pub(crate) g: usize,
    pub(crate) s: usize,
    pub(crate) b: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct FetNet {
    pub(crate) nets: Vec<String>,
    pub(crate) ports: Vec<(String, usize)>,
    pub(crate) fets: Vec<Fet>,
}

#[derive(Clone, Debug, Default)]
struct Subckt {
    ports: Vec<String>,
    lines: Vec<Vec<String>>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SpiceLib {
    subckts: BTreeMap<String, Subckt>,
}

fn nm_value(raw: &str) -> Result<i64, String> {
    let end = raw
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e')))
        .unwrap_or(raw.len());
    let v: f64 = raw[..end]
        .parse()
        .map_err(|_| format!("bad SPICE length {raw:?}"))?;
    let scale = match raw[end..].chars().next() {
        None => 1e9,
        Some('m') => 1e6,
        Some('u') => 1e3,
        Some('n') => 1.0,
        Some(c) => return Err(format!("unsupported SPICE length suffix {c:?} in {raw:?}")),
    };
    let nm = v * scale;
    if !nm.is_finite() || nm <= 0.0 {
        return Err(format!("non-positive SPICE length {raw:?}"));
    }
    Ok(nm.round() as i64)
}

fn mos_polarity(model: &str) -> Option<bool> {
    match model {
        "nmos_3p3" | "nfet_03v3" => Some(false),
        "pmos_3p3" | "pfet_03v3" => Some(true),
        _ => None,
    }
}

#[doc = "Instance parameters by name, rejecting repeats and names outside `allowed`."]
fn params<'a>(
    tokens: &'a [String],
    allowed: &[&str],
) -> Result<BTreeMap<&'a str, &'a str>, String> {
    let mut out = BTreeMap::new();
    for token in tokens {
        let (key, value) = token
            .split_once('=')
            .ok_or_else(|| format!("stray SPICE token {token:?} after parameters"))?;
        if !allowed.contains(&key) || out.insert(key, value).is_some() {
            return Err(format!("unsupported or repeated SPICE parameter {token:?}"));
        }
    }
    Ok(out)
}

fn multiplicity(params: &BTreeMap<&str, &str>) -> Result<usize, String> {
    let raw = params.get("m").copied().unwrap_or("1");
    let count = raw.parse::<f64>().ok().filter(|m| m.fract() == 0.0);
    match count {
        Some(m) if (1.0..=MAX_MULTIPLICITY).contains(&m) => Ok(m as usize),
        _ => Err(format!("unsupported SPICE multiplicity m={raw}")),
    }
}

fn mos_size(params: &BTreeMap<&str, &str>) -> Result<(i64, i64), String> {
    let find = |key: &str| {
        let raw = params.get(key);
        nm_value(raw.ok_or_else(|| format!("MOS line without {key}="))?)
    };
    if params.get("nf").is_some_and(|n| *n != "1") {
        return Err("multi-finger MOS devices are not supported; use m=".into());
    }
    Ok((find("w")?, find("l")?))
}

fn logical_lines(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = raw.split(" $").next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        let mut low = line.to_ascii_lowercase();
        while low.contains(" =") || low.contains("= ") {
            low = low.replace(" =", "=").replace("= ", "=");
        }
        match (low.strip_prefix('+'), out.last_mut()) {
            (Some(rest), Some(prev)) => {
                prev.push(' ');
                prev.push_str(rest);
            }
            _ => out.push(low),
        }
    }
    out
}

struct Flat {
    ids: HashMap<String, usize>,
    names: Vec<String>,
    joins: Vec<(usize, usize)>,
    fets: Vec<Fet>,
}

impl Flat {
    fn net(&mut self, name: String) -> usize {
        let next = self.names.len();
        let id = *self.ids.entry(name.clone()).or_insert(next);
        if id == next {
            self.names.push(name);
        }
        id
    }
}

impl SpiceLib {
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let mut lib = Self::default();
        let mut cur: Option<(String, Subckt)> = None;
        for line in logical_lines(text) {
            let tok: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            match tok[0].as_str() {
                ".subckt" => {
                    if cur.is_some() || tok.len() < 2 {
                        return Err(format!("bad or nested subcircuit header {line:?}"));
                    }
                    let ports = tok[2..]
                        .iter()
                        .take_while(|p| !p.contains('='))
                        .cloned()
                        .collect();
                    let lines = Vec::new();
                    cur = Some((tok[1].clone(), Subckt { ports, lines }));
                }
                ".ends" => {
                    let (name, sub) = cur.take().ok_or(".ends without .subckt")?;
                    if lib.subckts.insert(name.clone(), sub).is_some() {
                        return Err(format!("duplicate subcircuit {name:?}"));
                    }
                }
                _ => {
                    if let Some((_, sub)) = cur.as_mut() {
                        sub.lines.push(tok);
                    }
                }
            }
        }
        match cur {
            Some((name, _)) => Err(format!("subcircuit {name:?} has no .ends")),
            None => Ok(lib),
        }
    }

    pub(crate) fn ports(&self, name: &str) -> Result<&[String], String> {
        self.subckts
            .get(&name.to_ascii_lowercase())
            .map(|s| s.ports.as_slice())
            .ok_or_else(|| format!("missing SPICE subcircuit {name:?}"))
    }

    pub(crate) fn flatten(&self, name: &str) -> Result<FetNet, String> {
        let top = name.to_ascii_lowercase();
        let ports = self.ports(&top)?.to_vec();
        let mut flat = Flat {
            ids: HashMap::new(),
            names: Vec::new(),
            joins: Vec::new(),
            fets: Vec::new(),
        };
        let nodes: Vec<usize> = ports.iter().map(|p| flat.net(p.clone())).collect();
        self.expand(&top, &nodes, "", 0, &mut flat)?;
        let mut uf = UnionFind::new(flat.names.len());
        for &(a, b) in &flat.joins {
            uf.join(a, b);
        }
        let mut dense: HashMap<usize, usize> = HashMap::new();
        let mut nets = Vec::new();
        let map: Vec<usize> = (0..flat.names.len())
            .map(|i| {
                let root = uf.find(i);
                *dense.entry(root).or_insert_with(|| {
                    nets.push(flat.names[root].clone());
                    nets.len() - 1
                })
            })
            .collect();
        for f in &mut flat.fets {
            (f.d, f.g, f.s, f.b) = (map[f.d], map[f.g], map[f.s], map[f.b]);
        }
        Ok(FetNet {
            nets,
            ports: ports
                .into_iter()
                .zip(nodes.iter().map(|&n| map[n]))
                .collect(),
            fets: flat.fets,
        })
    }

    fn expand(
        &self,
        name: &str,
        nodes: &[usize],
        prefix: &str,
        depth: usize,
        flat: &mut Flat,
    ) -> Result<(), String> {
        let sub = self
            .subckts
            .get(name)
            .ok_or_else(|| format!("missing SPICE subcircuit {name:?}"))?;
        if depth > MAX_DEPTH || sub.ports.len() != nodes.len() {
            return Err(format!("bad depth or port count for subcircuit {name:?}"));
        }
        let local: HashMap<&str, usize> = sub
            .ports
            .iter()
            .map(String::as_str)
            .zip(nodes.iter().copied())
            .collect();
        for tok in &sub.lines {
            let mut node = |s: &String| match local.get(s.as_str()) {
                Some(&n) => n,
                None => flat.net(format!("{prefix}{s}")),
            };
            match tok[0].as_bytes()[0] {
                b'r' | b'v' if tok.len() >= 4 => {
                    let pair = (node(&tok[1]), node(&tok[2]));
                    flat.joins.push(pair);
                }
                b'c' => {}
                b'm' | b'x' => {
                    let plain = tok.iter().take_while(|t| !t.contains('=')).count();
                    if plain < 2 {
                        return Err(format!("malformed SPICE card {:?}", tok.join(" ")));
                    }
                    let master = &tok[plain - 1];
                    let pins: Vec<usize> = tok[1..plain - 1].iter().map(node).collect();
                    match (mos_polarity(master), pins.as_slice()) {
                        (Some(pmos), &[d, g, s, b]) => {
                            let given = params(&tok[plain..], &MOS_PARAMS)?;
                            let (w_nm, l_nm) = mos_size(&given)?;
                            let fet = Fet {
                                pmos,
                                w_nm,
                                l_nm,
                                d,
                                g,
                                s,
                                b,
                            };
                            let copies = multiplicity(&given)?;
                            flat.fets.extend(std::iter::repeat_n(fet, copies));
                        }
                        (None, _) if tok[0].starts_with('x') => {
                            let copies = multiplicity(&params(&tok[plain..], &["m"])?)?;
                            for k in 0..copies {
                                let copy = if k == 0 {
                                    String::new()
                                } else {
                                    format!("#{k}")
                                };
                                let inner = format!("{prefix}{}{copy}.", tok[0]);
                                self.expand(master, &pins, &inner, depth + 1, flat)?;
                            }
                        }
                        _ => return Err(format!("unsupported SPICE device {:?}", tok.join(" "))),
                    }
                }
                _ => return Err(format!("unsupported SPICE card {:?}", tok.join(" "))),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hierarchy_flattens_and_resistors_merge_nets() {
        let text = ".subckt inv a q vdd vss\nXp q a vdd vdd pfet_03v3 W=1.0u L=0.28u\n\
            Mn q a vss vss nmos_3p3 w=500n\n+ l=0.28u\n.ends\n\
            .subckt top i o vdd vss\nX1 i m vdd vss inv\nR1 m m2 5.0\nC1 m 0 1f\n\
            X2 m2 o vdd vss inv\n.ends\n";
        let lib = SpiceLib::parse(text).unwrap();
        let net = lib.flatten("TOP").unwrap();
        assert_eq!((net.fets.len(), net.nets.len()), (4, 5));
        assert_eq!((net.fets[1].w_nm, net.fets[1].l_nm), (500, 280));
        assert_eq!(net.fets[0].d, net.fets[2].g);
        assert!(SpiceLib::parse(".subckt a b\n").is_err());
        let bad = SpiceLib::parse(".subckt t a\nQ1 a a a npn\n.ends\n").unwrap();
        assert!(bad.flatten("t").is_err());
    }

    fn flat(card: &str) -> Result<FetNet, String> {
        let text = format!(
            ".subckt leg a b g vss\nM1 a g b vss nmos_3p3 w=0.5u l=0.28u\n.ends\n\
             .subckt t a b g vss\n{card}\n.ends\n"
        );
        SpiceLib::parse(&text)?.flatten("t")
    }

    #[test]
    fn multiplicity_expands_to_parallel_devices_and_changes_lvs() {
        let one = flat("M1 a g b vss nmos_3p3 w=0.5u l=0.28u").unwrap();
        for card in [
            "M1 a g b vss nmos_3p3 w=0.5u l=0.28u m=2",
            "M1 a g b vss nmos_3p3 w=0.5u l=0.28u M = 2",
            "X1 a g b vss nfet_03v3 w=0.5u l=0.28u m=2.0",
            "X1 a b g vss leg m=2",
        ] {
            let two = flat(card).unwrap();
            assert_eq!(two.fets.len(), 2, "{card}");
            assert!(crate::r4lal::lvs::compare(&one, &two).is_err());
        }
        for bad in ["m=0", "m=1.5", "m=-1", "m=x", "m=1 m=2", "nf=2", "mult=2"] {
            let card = format!("M1 a g b vss nmos_3p3 w=0.5u l=0.28u {bad}");
            assert!(flat(&card).is_err(), "{bad}");
        }
        assert!(flat("X1 a b g vss leg w=2u").is_err());
    }

    #[test]
    fn malformed_device_cards_return_errors() {
        for card in [
            "m1",
            "m=1",
            "x1",
            "x=2",
            "M1 w=1u l=1u",
            "M1 nmos_3p3",
            "X1 leg",
        ] {
            assert!(flat(card).is_err(), "{card}");
        }
    }
}

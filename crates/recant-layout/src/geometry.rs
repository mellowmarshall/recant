//! The per-net geometry the LVS deck writes with `-rd geometry=...`
//! (`decks/asap7_2lal.lvs`), and the extraction features built from it.
//!
//! Lines: `SHAPE layer net area perimeter`, `LAT layer_a layer_b net_a
//! net_b Σ(length/distance)`, `OVL upper lower net_up net_low area`,
//! `DEV class x y S G D B W L` (lengths in nm, device positions and W, L
//! in µm, as KLayout gives them).

use std::collections::BTreeMap;

/// One extracted device.
#[derive(Debug, Clone, PartialEq)]
pub struct Dev {
    /// Device class (`NMOS_SRAM`, ...).
    pub class: String,
    /// Channel centre, µm.
    pub x: f64,
    /// Channel centre, µm.
    pub y: f64,
    /// Source, gate, drain, body nets.
    pub s: String,
    /// Gate net.
    pub g: String,
    /// Drain net.
    pub d: String,
    /// Body net.
    pub b: String,
    /// Width, µm.
    pub w: f64,
    /// Length, µm.
    pub l: f64,
}

impl Dev {
    /// NMOS (else PMOS).
    pub fn nmos(&self) -> bool {
        self.class.starts_with("NMOS")
    }
}

/// A cell's geometry dump.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Geometry {
    /// `(layer, net) -> (area nm², perimeter nm)`.
    pub shapes: BTreeMap<(String, String), (f64, f64)>,
    /// `(layer_a, layer_b, net_a, net_b) -> Σ length/distance`.
    pub lateral: Vec<(String, String, String, String, f64)>,
    /// `(upper, lower, net_up, net_low, area nm²)`.
    pub overlap: Vec<(String, String, String, String, f64)>,
    /// Devices.
    pub devices: Vec<Dev>,
}

/// Parse a dump.
pub fn parse(text: &str) -> Result<Geometry, String> {
    let mut g = Geometry::default();
    for (n, line) in text.lines().enumerate() {
        let w: Vec<&str> = line.split('\t').collect();
        let num = |i: usize| -> Result<f64, String> {
            w.get(i)
                .and_then(|x| x.parse().ok())
                .ok_or(format!("line {}: bad field {i} in {line:?}", n + 1))
        };
        let s = |i: usize| w.get(i).map(|x| x.to_string()).unwrap_or_default();
        match w[0] {
            "SHAPE" => {
                g.shapes.insert((s(1), s(2)), (num(3)?, num(4)?));
            }
            "LAT" => g.lateral.push((s(1), s(2), s(3), s(4), num(5)?)),
            "OVL" => g.overlap.push((s(1), s(2), s(3), s(4), num(5)?)),
            "DEV" => g.devices.push(Dev {
                class: s(1),
                x: num(2)?,
                y: num(3)?,
                s: s(4),
                g: s(5),
                d: s(6),
                b: s(7),
                w: num(8)?,
                l: num(9)?,
            }),
            "" => {}
            other => return Err(format!("line {}: unknown record {other}", n + 1)),
        }
    }
    Ok(g)
}

impl Geometry {
    /// Every net with a shape.
    pub fn nets(&self) -> Vec<String> {
        let mut v: Vec<String> = self.shapes.keys().map(|(_, n)| n.clone()).collect();
        v.sort();
        v.dedup();
        v
    }

    /// Rename nets by `map` (nets not in it keep their names).
    pub fn renamed(&self, map: &BTreeMap<String, String>) -> Geometry {
        let m = |n: &String| map.get(n).cloned().unwrap_or_else(|| n.clone());
        Geometry {
            shapes: self
                .shapes
                .iter()
                .map(|((l, n), v)| ((l.clone(), m(n)), *v))
                .collect(),
            lateral: self
                .lateral
                .iter()
                .map(|(a, b, x, y, f)| (a.clone(), b.clone(), m(x), m(y), *f))
                .collect(),
            overlap: self
                .overlap
                .iter()
                .map(|(a, b, x, y, f)| (a.clone(), b.clone(), m(x), m(y), *f))
                .collect(),
            devices: self
                .devices
                .iter()
                .map(|d| Dev {
                    s: m(&d.s),
                    g: m(&d.g),
                    d: m(&d.d),
                    b: m(&d.b),
                    ..d.clone()
                })
                .collect(),
        }
    }
}

/// A device for net mapping: type, gate x and channel y (µm), gate net
/// and source/drain nets.
#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    /// NMOS.
    pub nmos: bool,
    /// Gate centre x, µm.
    pub x: f64,
    /// Channel centre y, µm.
    pub y: f64,
    /// Gate net.
    pub g: String,
    /// Source/drain nets.
    pub sd: [String; 2],
}

/// Map the nets of `b` onto the nets of `a` through devices of the same
/// type at the same position (within `tol` µm in x and in y; the nearest
/// in x, then y), starting from `seed` (nets
/// known by name on both sides); devices without a partner are skipped.
/// A gate maps its gate nets; a device with
/// one source/drain net mapped maps the other. Every pair must agree on
/// its nets once mapped (else an error). Returns `b -> a`.
pub fn map_nets(
    a: &[Site],
    b: &[Site],
    seed: &BTreeMap<String, String>,
    (tol, tol_y): (f64, f64),
) -> Result<BTreeMap<String, String>, String> {
    let mut map = seed.clone();
    let mut pairs = Vec::new();
    for db in b {
        // a device the other side merged with a parallel one has no
        // partner of its own; the rest map its nets
        let Some(da) = a
            .iter()
            .filter(|da| da.nmos == db.nmos && (da.x - db.x).abs() <= tol)
            .filter(|da| (da.y - db.y).abs() <= tol_y)
            .min_by(|p, q| {
                let d = |s: &Site| ((s.x - db.x).abs(), (s.y - db.y).abs());
                let (dp, dq) = (d(p), d(q));
                dp.0.total_cmp(&dq.0).then(dp.1.total_cmp(&dq.1))
            })
        else {
            continue;
        };
        pairs.push((da, db));
    }
    if pairs.is_empty() {
        return Err("no device pairs to map nets through".into());
    }
    let put = |map: &mut BTreeMap<String, String>, kb: &str, ka: &str| -> Result<bool, String> {
        match map.get(kb) {
            Some(x) if x == ka => Ok(false),
            Some(x) => Err(format!("net {kb} maps to both {x} and {ka}")),
            None => {
                map.insert(kb.to_string(), ka.to_string());
                Ok(true)
            }
        }
    };
    for (da, db) in &pairs {
        put(&mut map, &db.g, &da.g)?;
    }
    loop {
        let mut changed = false;
        for (da, db) in &pairs {
            for k in 0..2 {
                let (b0, b1) = (&db.sd[k], &db.sd[1 - k]);
                if let Some(a0) = map.get(b0).cloned() {
                    let j = da.sd.iter().position(|x| *x == a0);
                    if let Some(j) = j {
                        changed |= put(&mut map, b1, &da.sd[1 - j])?;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    // every pair must agree once mapped: a merged device pairs with one of
    // the fingers it stands for, and any pair the mapping contradicts (a
    // wrong partner) fails here instead of renaming a net wrongly
    for (da, db) in &pairs {
        let sd = |x: &[String; 2]| {
            let mut v = x.clone();
            v.sort();
            v
        };
        let mapped: Option<Vec<String>> = db.sd.iter().map(|n| map.get(n).cloned()).collect();
        let bad = map.get(&db.g) != Some(&da.g)
            || mapped.is_some_and(|m| sd(&[m[0].clone(), m[1].clone()]) != sd(&da.sd));
        if bad {
            return Err(format!(
                "device at x {:.4} µm: gate {} and {:?} map onto gate {} and {:?}",
                db.x, db.g, db.sd, da.g, da.sd
            ));
        }
    }
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_maps() {
        let g = parse(
            "SHAPE\tm1\tA\t10\t4\nLAT\tm1\tm1\tA\t$3\t2.5\nOVL\tm1\tpoly\t$3\tA\t7\n\
             DEV\tNMOS_SRAM\t0.081\t0.0675\tVSS\tA\t$3\tvss\t0.027\t0.02\n",
        )
        .expect("parse");
        assert_eq!(g.shapes[&("m1".into(), "A".into())], (10.0, 4.0));
        assert_eq!(g.devices[0].d, "$3");
        let site = |g: &str, s: &str, d: &str| Site {
            nmos: true,
            x: 0.081,
            y: 0.0675,
            g: g.into(),
            sd: [s.into(), d.into()],
        };
        let seed: BTreeMap<String, String> = [("VSS".to_string(), "vss".to_string())].into();
        let m = map_nets(
            &[site("a", "x", "vss")],
            &[site("A", "VSS", "$3")],
            &seed,
            (0.002, 0.135),
        )
        .expect("map");
        assert_eq!(m["$3"], "x");
        assert_eq!(m["A"], "a");
        assert!(parse("BOGUS\t1\n").is_err());
        // a partner whose source/drain the mapping contradicts: an error
        let other = Site {
            x: 0.135,
            ..site("a", "x", "y")
        };
        let twin = Site {
            x: 0.135,
            ..site("A", "$3", "VSS")
        };
        let err = map_nets(
            &[site("a", "x", "vss"), other],
            &[site("A", "VSS", "$3"), twin],
            &seed,
            (0.002, 0.135),
        );
        assert!(err.is_err(), "{err:?}");
        // two devices at one x, two rows apart (a dual-band cell's two
        // bands): each pairs with its own, whichever comes first
        let up = |s: Site| Site { y: s.y + 0.54, ..s };
        let m = map_nets(
            &[up(site("u", "x", "vss")), site("a", "x", "vss")],
            &[site("A", "VSS", "$3"), up(site("U", "VSS", "$3"))],
            &seed,
            (0.002, 0.135),
        )
        .expect("map by row");
        assert_eq!((m["A"].as_str(), m["U"].as_str()), ("a", "u"));
    }
}

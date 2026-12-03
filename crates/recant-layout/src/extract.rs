//! Capacitance extraction from the KLayout net geometry ([`crate::geometry`])
//! with per-layer coefficients, OpenRCX style: each net's capacitance to
//! ground is `Σ_layer (area·a_L + perimeter·p_L)`, and each pair of nets
//! couples by `Σ k_g · Σ(facing length / distance)` over lateral layer
//! groups plus `o · overlap area` where one net's M1 crosses the other's
//! middle-of-line shapes. The coefficients of the middle-of-line layers and
//! M1 are fitted to the Calibre PEX of official ASAP7 cells
//! ([`crate::calibrate`]); M2 and M3 (absent from those cells) take ORFS's
//! per-length layer capacitance (`setRC.tcl`, in the rule file), all to
//! ground. Resistance is [`crate::resist`]'s; the netlist here is C only.

use std::collections::BTreeMap;

use crate::geometry::Geometry;
use crate::rules::Rules;

/// The layers with an area and a perimeter term (`sd` = NMOS and PMOS
/// source/drain diffusion).
pub const GROUND_LAYERS: [&str; 5] = ["sd", "poly", "lig", "lisd", "m1"];

/// Number of coefficients: area and perimeter per ground layer, then
/// lateral gate-to-LISD, lateral other middle-of-line, lateral M1, and M1
/// over middle-of-line.
pub const N: usize = 2 * GROUND_LAYERS.len() + 4;

/// Names of the coefficients, in order (units: aF/nm² for areas, aF/nm
/// for perimeters, aF per unit length/distance for lateral, aF/nm² for
/// overlap).
pub fn names() -> Vec<String> {
    let mut v: Vec<String> = GROUND_LAYERS.iter().map(|l| format!("area {l}")).collect();
    v.extend(GROUND_LAYERS.iter().map(|l| format!("perimeter {l}")));
    v.extend(
        [
            "lateral poly-lisd",
            "lateral mol",
            "lateral m1",
            "overlap m1/mol",
        ]
        .map(String::from),
    );
    v
}

const MOL: [&str; 5] = ["nsd", "psd", "poly", "lig", "lisd"];

fn layer_group(l: &str) -> &str {
    if l == "nsd" || l == "psd" { "sd" } else { l }
}

/// The ground features of `net`.
pub fn ground_features(g: &Geometry, net: &str) -> [f64; N] {
    let mut f = [0.0; N];
    for ((l, n), (a, p)) in &g.shapes {
        if n != net {
            continue;
        }
        if let Some(i) = GROUND_LAYERS.iter().position(|x| *x == layer_group(l)) {
            f[i] += a;
            f[GROUND_LAYERS.len() + i] += p;
        }
    }
    f
}

fn lateral_slot(la: &str, lb: &str) -> Option<usize> {
    if (la == "poly" && lb == "lisd") || (la == "lisd" && lb == "poly") {
        Some(0)
    } else if MOL.contains(&la) && MOL.contains(&lb) {
        Some(1)
    } else if la == "m1" && lb == "m1" {
        Some(2)
    } else {
        None
    }
}

/// The coupling features between nets `a` and `b` (symmetric).
pub fn pair_features(g: &Geometry, a: &str, b: &str) -> [f64; N] {
    let base = 2 * GROUND_LAYERS.len();
    let mut f = [0.0; N];
    let ours = |x: &str, y: &str| (x == a && y == b) || (x == b && y == a);
    for (la, lb, x, y, v) in &g.lateral {
        if ours(x, y)
            && let Some(k) = lateral_slot(la, lb)
        {
            f[base + k] += v;
        }
    }
    for (up, lo, x, y, v) in &g.overlap {
        if ours(x, y) && up == "m1" && MOL.contains(&lo.as_str()) {
            f[base + 3] += v;
        }
    }
    f
}

fn dot(a: &[f64; N], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Whether `net` is a rail (an AC ground).
pub fn is_rail(net: &str) -> bool {
    matches!(net.to_ascii_lowercase().as_str(), "vss" | "vdd" | "0")
}

/// Extracted capacitances, farads.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parasitics {
    /// Each signal net's capacitance to the rails.
    pub ground: BTreeMap<String, f64>,
    /// Each pair of signal nets' coupling.
    pub coupling: BTreeMap<(String, String), f64>,
}

impl Parasitics {
    /// Every net's total: to the rails plus all its coupling (the other
    /// side taken as AC ground).
    pub fn total(&self) -> BTreeMap<String, f64> {
        let mut t = self.ground.clone();
        for ((a, b), c) in &self.coupling {
            *t.entry(a.clone()).or_insert(0.0) += c;
            *t.entry(b.clone()).or_insert(0.0) += c;
        }
        t
    }
}

/// The extraction model: fitted coefficients (aF units, see [`names`])
/// and the M2/M3 per-length capacitance.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    /// The fitted coefficients.
    pub theta: Vec<f64>,
    /// M2 and M3 capacitance, F per nm of wire.
    pub m2_per_nm: f64,
    /// M3.
    pub m3_per_nm: f64,
    /// Their widths, nm (length = area / width).
    pub m2_w: f64,
    /// M3 width, nm.
    pub m3_w: f64,
}

impl Model {
    /// A model with `theta` and the rule file's upper-metal values.
    pub fn new(r: &Rules, theta: Vec<f64>) -> Model {
        Model {
            theta,
            m2_per_nm: r.m2_c_per_um_af * 1e-18 / 1000.0,
            m3_per_nm: r.m3_c_per_um_af * 1e-18 / 1000.0,
            m2_w: r.dbu.nm(r.m2_w),
            m3_w: r.dbu.nm(r.m3_w),
        }
    }

    /// Extract `g`.
    pub fn extract(&self, g: &Geometry) -> Parasitics {
        let nets = g.nets();
        let base = 2 * GROUND_LAYERS.len();
        let mut ground: BTreeMap<&str, [f64; N]> = BTreeMap::new();
        for ((l, n), (a, per)) in &g.shapes {
            if let Some(i) = GROUND_LAYERS.iter().position(|x| *x == layer_group(l)) {
                let f = ground.entry(n.as_str()).or_insert([0.0; N]);
                f[i] += a;
                f[GROUND_LAYERS.len() + i] += per;
            }
        }
        let mut pairs: BTreeMap<(&str, &str), [f64; N]> = BTreeMap::new();
        for (la, lb, x, y, v) in &g.lateral {
            if x != y
                && let Some(k) = lateral_slot(la, lb)
            {
                let key = if x < y {
                    (x.as_str(), y.as_str())
                } else {
                    (y.as_str(), x.as_str())
                };
                pairs.entry(key).or_insert([0.0; N])[base + k] += *v;
            }
        }
        for (up, lo, x, y, v) in &g.overlap {
            if x != y && up == "m1" && MOL.contains(&lo.as_str()) {
                let key = if x < y {
                    (x.as_str(), y.as_str())
                } else {
                    (y.as_str(), x.as_str())
                };
                pairs.entry(key).or_insert([0.0; N])[base + 3] += *v;
            }
        }
        let rails: Vec<&str> = nets
            .iter()
            .map(String::as_str)
            .filter(|m| is_rail(m))
            .collect();
        let mut p = Parasitics::default();
        for n in nets.iter().filter(|n| !is_rail(n)) {
            let gf = ground.get(n.as_str()).copied().unwrap_or([0.0; N]);
            let mut c = dot(&gf, &self.theta) * 1e-18;
            for (l, per, w) in [
                ("m2", self.m2_per_nm, self.m2_w),
                ("m3", self.m3_per_nm, self.m3_w),
            ] {
                if let Some((a, _)) = g.shapes.get(&(l.to_string(), n.clone())) {
                    c += per * a / w;
                }
            }
            for &m in &rails {
                let key = if n.as_str() < m {
                    (n.as_str(), m)
                } else {
                    (m, n.as_str())
                };
                if let Some(f) = pairs.get(&key) {
                    c += dot(f, &self.theta) * 1e-18;
                }
            }
            p.ground.insert(n.clone(), c);
        }
        for ((a, b), f) in pairs {
            if is_rail(a) || is_rail(b) {
                continue;
            }
            let c = dot(&f, &self.theta) * 1e-18;
            if c > 0.0 {
                p.coupling.insert((a.to_string(), b.to_string()), c);
            }
        }
        p
    }
}

/// The bench node of a net: ground is `0`, `$` is not a SPICE character.
pub fn node(net: &str) -> String {
    if net.eq_ignore_ascii_case("vss") || net == "0" {
        "0".to_string()
    } else if net.eq_ignore_ascii_case("vdd") {
        "vdd".to_string()
    } else {
        net.replace('$', "n")
    }
}

/// The extracted netlist for the benches: the devices as OSDI `N`
/// instances (BSIM-CMG sizes by fins: `nfin` = W / fin width), then the
/// capacitors. `fin_w_um` is W per fin.
pub fn netlist(g: &Geometry, p: &Parasitics, fin_w_um: f64) -> String {
    let mut s = String::new();
    for (k, d) in g.devices.iter().enumerate() {
        let nfin = (d.w / fin_w_um).round() as u32;
        s += &format!(
            "N{k} {} {} {} {} {} L={:e} nfin={nfin}\n",
            node(&d.d),
            node(&d.g),
            node(&d.s),
            node(&d.b),
            d.class.to_ascii_lowercase(),
            d.l * 1e-6
        );
    }
    s + &capacitors(p)
}

/// The capacitors of `p`: each net's to ground, each pair's coupling.
pub fn capacitors(p: &Parasitics) -> String {
    let mut s = String::new();
    for (k, (n, c)) in p.ground.iter().enumerate() {
        s += &format!("Cg{k} {} 0 {c:e}\n", node(n));
    }
    for (k, ((a, b), c)) in p.coupling.iter().enumerate() {
        s += &format!("Cc{k} {} {} {c:e}\n", node(a), node(b));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::parse;

    #[test]
    fn extracts_and_writes() {
        let g = parse(
            "SHAPE\tm1\ta\t100\t40\nSHAPE\tm1\tvss\t100\t40\nSHAPE\tm1\tb\t100\t40\n\
             SHAPE\tm2\ta\t180\t56\n\
             LAT\tm1\tm1\ta\tb\t3\nLAT\tm1\tm1\ta\tvss\t2\n\
             DEV\tNMOS_SRAM\t0.081\t0.0675\tvss\ta\t$3\tvss\t0.027\t0.02\n",
        )
        .expect("geometry");
        let r = Rules::asap7();
        let mut theta = vec![0.0; N];
        theta[4] = 0.01; // area m1, aF/nm²
        theta[2 * GROUND_LAYERS.len() + 2] = 0.1; // lateral m1
        let p = Model::new(&r, theta).extract(&g);
        // a: 100·0.01 + 2·0.1 aF, plus 10 nm of M2 at the ORFS value
        let m2 = r.m2_c_per_um_af * 1e-18 / 1000.0 * 10.0;
        assert!((p.ground["a"] - (1.2e-18 + m2)).abs() < 1e-24);
        assert!((p.coupling[&("a".into(), "b".into())] - 0.3e-18).abs() < 1e-24);
        assert!((p.total()["b"] - 1.3e-18).abs() < 1e-24);
        let s = netlist(&g, &p, 0.027);
        assert!(s.contains("N0 n3 a 0 0 nmos_sram L=2e-8 nfin=1\n"), "{s}");
        assert!(s.contains("Cc0 a b 3.0000"), "{s}");
        assert_eq!(names().len(), N);
    }
}

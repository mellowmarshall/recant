#![doc = "Layout-versus-schematic graph isomorphism by colour refinement with individualization."]

use std::collections::BTreeMap;

use crate::r4lal::spice_in::FetNet;

const MAX_BRANCH: usize = 64;

fn mix(a: u64, b: u64) -> u64 {
    let mut z = (a ^ b.rotate_left(29)).wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn name_color(name: &str) -> u64 {
    name.bytes().fold(7, |h, b| mix(h, u64::from(b)))
}

#[derive(Clone)]
struct Colors {
    nets: Vec<u64>,
    fets: Vec<u64>,
}

impl Colors {
    fn start(g: &FetNet) -> Self {
        let mut nets = vec![1u64; g.nets.len()];
        for (name, n) in &g.ports {
            nets[*n] = mix(nets[*n], name_color(name));
        }
        Self {
            nets,
            fets: vec![0; g.fets.len()],
        }
    }

    fn step(&mut self, g: &FetNet) {
        let mut acc = vec![0u64; self.nets.len()];
        for (f, slot) in g.fets.iter().zip(&mut self.fets) {
            let (d, s) = (self.nets[f.d], self.nets[f.s]);
            let size = mix(u64::from(f.pmos), mix(f.w_nm as u64, f.l_nm as u64));
            let ends = mix(d, 3).wrapping_add(mix(s, 3));
            *slot = mix(size, mix(ends, mix(self.nets[f.g], self.nets[f.b])));
            for (n, role) in [(f.d, 11), (f.s, 11), (f.g, 13), (f.b, 17)] {
                acc[n] = acc[n].wrapping_add(mix(*slot, role));
            }
        }
        for (c, a) in self.nets.iter_mut().zip(acc) {
            *c = mix(*c, a);
        }
    }

    fn classes(&self) -> BTreeMap<u64, Vec<usize>> {
        let mut out: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
        for (i, &c) in self.nets.iter().enumerate() {
            out.entry(c).or_default().push(i);
        }
        out
    }

    fn sorted_fets(&self) -> Vec<u64> {
        let mut v = self.fets.clone();
        v.sort_unstable();
        v
    }
}

fn refine(ga: &FetNet, gb: &FetNet, a: &mut Colors, b: &mut Colors) -> bool {
    let mut count = 0;
    loop {
        a.step(ga);
        b.step(gb);
        let (ca, cb) = (a.classes(), b.classes());
        let same = ca.len() == cb.len()
            && ca
                .iter()
                .zip(&cb)
                .all(|((ka, va), (kb, vb))| ka == kb && va.len() == vb.len());
        if !same || a.sorted_fets() != b.sorted_fets() {
            return false;
        }
        if ca.len() == count {
            return true;
        }
        count = ca.len();
    }
}

fn solve(ga: &FetNet, gb: &FetNet, mut a: Colors, mut b: Colors) -> Option<(Colors, Colors)> {
    loop {
        if !refine(ga, gb, &mut a, &mut b) {
            return None;
        }
        let (ca, cb) = (a.classes(), b.classes());
        let Some((color, group)) = ca.iter().find(|(_, v)| v.len() > 1) else {
            return Some((a, b));
        };
        let fresh = mix(*color, 0x5bd1);
        a.nets[group[0]] = fresh;
        let found = cb[color].iter().take(MAX_BRANCH).find_map(|&pick| {
            let mut trial = (a.clone(), b.clone());
            trial.1.nets[pick] = fresh;
            refine(ga, gb, &mut trial.0, &mut trial.1).then_some(trial)
        });
        (a, b) = found?;
    }
}

#[doc = "Map every layout net to its schematic net, or explain the first structural mismatch."]
pub(crate) fn compare(layout: &FetNet, schematic: &FetNet) -> Result<Vec<usize>, String> {
    if layout.fets.len() != schematic.fets.len() {
        return Err(format!(
            "LVS device count {} != schematic {}",
            layout.fets.len(),
            schematic.fets.len()
        ));
    }
    let used = |g: &FetNet| {
        let mut on = vec![false; g.nets.len()];
        for f in &g.fets {
            for n in [f.d, f.g, f.s, f.b] {
                on[n] = true;
            }
        }
        for (_, n) in &g.ports {
            on[*n] = true;
        }
        on.iter().filter(|&&u| u).count()
    };
    if used(layout) != used(schematic) || layout.nets.len() != schematic.nets.len() {
        return Err(format!(
            "LVS net count {} != schematic {} (opens or shorts)",
            layout.nets.len(),
            schematic.nets.len()
        ));
    }
    let ports = |g: &FetNet| {
        let mut v: Vec<String> = g.ports.iter().map(|p| p.0.clone()).collect();
        v.sort_unstable();
        v
    };
    if ports(layout) != ports(schematic) {
        return Err(format!(
            "LVS ports {:?} != schematic {:?}",
            ports(layout),
            ports(schematic)
        ));
    }
    let (a, b) = solve(
        layout,
        schematic,
        Colors::start(layout),
        Colors::start(schematic),
    )
    .ok_or("LVS graphs are not isomorphic")?;
    let by_color: BTreeMap<u64, usize> = b.nets.iter().enumerate().map(|(i, &c)| (c, i)).collect();
    let map: Vec<usize> = a.nets.iter().map(|c| by_color[c]).collect();
    prove(layout, schematic, &map)?;
    Ok(map)
}

#[doc = "Check directly that `map` is a net bijection that keeps ports and carries every transistor onto one of the schematic."]
fn prove(layout: &FetNet, schematic: &FetNet, map: &[usize]) -> Result<(), String> {
    let mut hit = vec![false; schematic.nets.len()];
    for &m in map {
        if std::mem::replace(&mut hit[m], true) {
            return Err(format!("LVS maps two nets to {}", schematic.nets[m]));
        }
    }
    let ports: BTreeMap<&str, usize> = schematic
        .ports
        .iter()
        .map(|(p, n)| (p.as_str(), *n))
        .collect();
    let moved = layout
        .ports
        .iter()
        .find(|(p, n)| ports.get(p.as_str()) != Some(&map[*n]));
    if let Some((p, _)) = moved {
        return Err(format!("LVS moves port {p:?} to another net"));
    }
    let list = |g: &FetNet, to: &dyn Fn(usize) -> usize| {
        let mut v: Vec<_> = g
            .fets
            .iter()
            .map(|f| {
                let (d, s) = (to(f.d), to(f.s));
                (f.pmos, f.w_nm, f.l_nm, d.min(s), d.max(s), to(f.g), to(f.b))
            })
            .collect();
        v.sort_unstable();
        v
    };
    if hit.contains(&false) || list(layout, &|n| map[n]) != list(schematic, &|n| n) {
        return Err("LVS net map does not carry the layout transistors onto the schematic".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::r4lal::spice_in::SpiceLib;

    fn net(body: &str) -> FetNet {
        let text = format!(".subckt t a b phi vss\n{body}.ends\n");
        SpiceLib::parse(&text).unwrap().flatten("t").unwrap()
    }

    #[test]
    fn matches_reordered_swapped_devices_and_rejects_rewires() {
        let good = net("M1 a b m vss nmos_3p3 w=0.5u l=0.28u\n\
             M2 m a phi vss nmos_3p3 w=0.5u l=0.28u\n\
             M3 b a phi vss nmos_3p3 w=0.4u l=0.28u\n");
        let same = net("M3 phi a b vss nmos_3p3 w=0.4u l=0.28u\n\
             M2 phi a k vss nmos_3p3 w=0.5u l=0.28u\n\
             M1 k b a vss nmos_3p3 w=0.5u l=0.28u\n");
        let rewired = net("M1 a b m vss nmos_3p3 w=0.5u l=0.28u\n\
             M2 m b phi vss nmos_3p3 w=0.5u l=0.28u\n\
             M3 b a phi vss nmos_3p3 w=0.4u l=0.28u\n");
        let resized = net("M1 a b m vss nmos_3p3 w=0.4u l=0.28u\n\
             M2 m a phi vss nmos_3p3 w=0.5u l=0.28u\n\
             M3 b a phi vss nmos_3p3 w=0.4u l=0.28u\n");
        let map = compare(&same, &good).unwrap();
        for (i, &m) in map.iter().enumerate() {
            let internal = same.nets[i] == "k" && good.nets[m] == "m";
            assert!(internal || same.nets[i] == good.nets[m]);
        }
        prove(&same, &good, &map).unwrap();
        let mut swapped = map.clone();
        swapped.swap(0, 1);
        assert!(prove(&same, &good, &swapped).is_err());
        let mut merged = map;
        merged[0] = merged[1];
        assert!(prove(&same, &good, &merged).is_err());
        assert!(compare(&rewired, &good).is_err());
        assert!(compare(&resized, &good).is_err());
    }
}

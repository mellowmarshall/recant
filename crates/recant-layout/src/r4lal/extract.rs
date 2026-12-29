#![doc = "Transistor, net, well-tap, and MIM extraction from flattened GF180MCU polygons."]

use std::collections::{BTreeMap, BTreeSet};

use crate::r4lal::gds_in::GdsStruct;
use crate::r4lal::region::{
    BoolOp, RectIndex, UnionFind, area, boolean, join_touching, overlaps, slabs, transpose,
};
use crate::r4lal::spice_in::{Fet, FetNet};
use crate::r4lal::tech::Tech;
use crate::rules::Layer;
use crate::shapes::Rect;

pub(crate) const DIFF: usize = 0;
pub(crate) const POLY: usize = 1;
pub(crate) const METAL: usize = 2;
pub(crate) const FUSETOP: usize = 7;
const CONDUCTORS: usize = 8;
const DUALGATE: Layer = Layer(55, 0);

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Junction {
    pub(crate) area_du2: f64,
    pub(crate) perim_du: f64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Mim {
    pub(crate) top: usize,
    pub(crate) bottom: usize,
    pub(crate) area_du2: i64,
}

pub(crate) struct Conductors {
    pub(crate) rects: [Vec<Rect>; CONDUCTORS],
    pub(crate) net: [Vec<usize>; CONDUCTORS],
}

impl Conductors {
    pub(crate) fn net_at(&self, l: usize, x: i64, y: i64) -> Option<usize> {
        let p = Rect::new(x, y, x, y);
        self.rects[l]
            .iter()
            .position(|r| r.touches(&p))
            .map(|i| self.net[l][i])
    }
}

pub(crate) struct Extracted {
    pub(crate) graph: FetNet,
    pub(crate) wires: Conductors,
    pub(crate) junctions: Vec<[Junction; 2]>,
    pub(crate) mims: Vec<Mim>,
    pub(crate) issues: Vec<String>,
}

pub(crate) fn layer_rects(flat: &GdsStruct, layer: Layer) -> Vec<Rect> {
    let on = flat.rects.iter().filter(|(l, _)| *l == layer);
    on.map(|(_, r)| *r).collect()
}

fn perimeter(rects: &[Rect]) -> i64 {
    let edges = |rs: &[Rect]| -> i64 {
        slabs(rs)
            .iter()
            .map(|s| 2 * s.runs.len() as i64 * (s.y1 - s.y0))
            .sum()
    };
    edges(rects) + edges(&transpose(rects))
}

struct Builder<'a> {
    t: &'a Tech,
    flat: &'a GdsStruct,
    rects: [Vec<Rect>; CONDUCTORS],
    base: [usize; CONDUCTORS],
    uf: UnionFind,
    issues: Vec<String>,
}

impl<'a> Builder<'a> {
    fn new(t: &'a Tech, flat: &'a GdsStruct, gates: &[Rect]) -> Self {
        let y = &t.rules.layers;
        let get = |l| layer_rects(flat, l);
        let rects = [
            boolean(&get(y.comp), gates, BoolOp::AndNot),
            get(y.poly2),
            get(y.m1),
            get(y.m2),
            get(y.m3),
            get(y.m4),
            get(y.m5),
            get(y.fusetop),
        ];
        let mut base = [0; CONDUCTORS];
        let mut total = 0;
        for (b, r) in base.iter_mut().zip(&rects) {
            *b = total;
            total += r.len();
        }
        let mut uf = UnionFind::new(total);
        for (b, r) in base.iter().zip(&rects) {
            join_touching(r, *b, &mut uf);
        }
        Self {
            t,
            flat,
            rects,
            base,
            uf,
            issues: Vec::new(),
        }
    }

    fn link(&mut self, cuts: &[Rect], name: &str, lower: &[usize], upper: usize) {
        let up = RectIndex::new(&self.rects[upper]);
        let lows: Vec<(usize, RectIndex)> = lower
            .iter()
            .map(|&l| (l, RectIndex::new(&self.rects[l])))
            .collect();
        let hits = |ix: &RectIndex, l: usize, cut: &Rect| -> Vec<usize> {
            let near = ix.near(cut).into_iter();
            near.filter(|&i| overlaps(&self.rects[l][i], cut)).collect()
        };
        let mut joins = Vec::new();
        for cut in cuts {
            let top = hits(&up, upper, cut);
            let below = lows
                .iter()
                .map(|(l, ix)| (*l, hits(ix, *l, cut)))
                .find(|(_, h)| !h.is_empty());
            let (Some((l, low)), false) = (below, top.is_empty()) else {
                self.issues.push(format!("open {name} cut at {cut:?}"));
                continue;
            };
            let first = self.base[upper] + top[0];
            joins.extend(top.iter().map(|&i| (first, self.base[upper] + i)));
            joins.extend(low.iter().map(|&i| (first, self.base[l] + i)));
        }
        for (a, b) in joins {
            self.uf.join(a, b);
        }
    }

    fn link_all(&mut self) {
        let y = self.t.rules.layers.clone();
        let get = |l| layer_rects(self.flat, l);
        let cuts = [get(y.contact), get(y.v1), get(y.v2), get(y.v3), get(y.v4)];
        self.link(&cuts[0], "contact", &[POLY, DIFF], METAL);
        self.link(&cuts[1], "via1", &[METAL], METAL + 1);
        self.link(&cuts[2], "via2", &[METAL + 1], METAL + 2);
        self.link(&cuts[3], "via3", &[METAL + 2], METAL + 3);
        self.link(&cuts[4], "via4", &[FUSETOP, METAL + 3], METAL + 4);
    }

    fn root(&mut self, l: usize, i: usize) -> usize {
        self.uf.find(self.base[l] + i)
    }
}

struct Wells {
    regions: Vec<Rect>,
    group: Vec<usize>,
    bulk: BTreeMap<usize, usize>,
    substrate: Option<usize>,
}

fn find_wells(b: &mut Builder<'_>) -> Wells {
    let y = b.t.rules.layers.clone();
    let regions = layer_rects(b.flat, y.nwell);
    let mut uf = UnionFind::new(regions.len());
    join_touching(&regions, 0, &mut uf);
    let group: Vec<usize> = (0..regions.len()).map(|i| uf.find(i)).collect();
    let (nplus, pplus) = (layer_rects(b.flat, y.nplus), layer_rects(b.flat, y.pplus));
    let (nw, np, pp) = (
        RectIndex::new(&regions),
        RectIndex::new(&nplus),
        RectIndex::new(&pplus),
    );
    let mut wells: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    let mut subs = BTreeSet::new();
    for i in 0..b.rects[DIFF].len() {
        let c = b.rects[DIFF][i];
        let p = Rect::square((c.x0 + c.x1) / 2, (c.y0 + c.y1) / 2, 2);
        let well = nw.near(&p).first().map(|&k| group[k]);
        let net = b.root(DIFF, i);
        match (well, !np.near(&p).is_empty(), !pp.near(&p).is_empty()) {
            (Some(w), true, false) => {
                wells.entry(w).or_default().insert(net);
            }
            (None, false, true) => {
                subs.insert(net);
            }
            _ => {}
        }
    }
    if subs.len() > 1 {
        b.issues
            .push(format!("substrate taps join {} nets", subs.len()));
    }
    let mut bulk = BTreeMap::new();
    for (w, nets) in wells {
        if nets.len() > 1 {
            b.issues
                .push(format!("N-well taps join {} nets", nets.len()));
        }
        bulk.extend(nets.first().map(|&n| (w, n)));
    }
    Wells {
        regions,
        group,
        bulk,
        substrate: subs.first().copied(),
    }
}

fn channel_sides(g: &Rect, near: &[(usize, Rect)]) -> Option<([usize; 2], i64, i64)> {
    let pick = |f: &dyn Fn(&Rect) -> bool| {
        let mut it = near.iter().filter(|(_, r)| f(r)).map(|(i, _)| *i);
        it.next()
    };
    let spans_y = |r: &Rect| r.y0 <= g.y0 && r.y1 >= g.y1;
    let spans_x = |r: &Rect| r.x0 <= g.x0 && r.x1 >= g.x1;
    let left = pick(&|r| r.x1 == g.x0 && spans_y(r));
    let right = pick(&|r| r.x0 == g.x1 && spans_y(r));
    let down = pick(&|r| r.y1 == g.y0 && spans_x(r));
    let up = pick(&|r| r.y0 == g.y1 && spans_x(r));
    match (left, right, down, up) {
        (Some(a), Some(b), None, None) => Some(([a, b], g.h(), g.w())),
        (None, None, Some(a), Some(b)) => Some(([a, b], g.w(), g.h())),
        _ => None,
    }
}

fn diffusion_junctions(diff: &[Rect], sides: &[[usize; 2]]) -> Vec<[Junction; 2]> {
    let mut uf = UnionFind::new(diff.len());
    join_touching(diff, 0, &mut uf);
    let mut members: BTreeMap<usize, Vec<Rect>> = BTreeMap::new();
    for (i, r) in diff.iter().enumerate() {
        members.entry(uf.find(i)).or_default().push(*r);
    }
    let mut gates: BTreeMap<usize, usize> = BTreeMap::new();
    for &d in sides.iter().flatten() {
        *gates.entry(uf.find(d)).or_insert(0) += 1;
    }
    let share: BTreeMap<usize, Junction> = gates
        .iter()
        .map(|(root, &n)| {
            let rs = &members[root];
            let j = Junction {
                area_du2: area(rs) as f64 / n as f64,
                perim_du: perimeter(rs) as f64 / n as f64,
            };
            (*root, j)
        })
        .collect();
    sides
        .iter()
        .map(|pair| pair.map(|d| share[&uf.find(d)]))
        .collect()
}

pub(crate) fn extract(t: &Tech, flat: &GdsStruct) -> Result<Extracted, String> {
    if flat.rects.iter().any(|(l, _)| *l == DUALGATE) {
        return Err("Dualgate (55/0) selects 5 V oxide and is not allowed in 3.3 V cells".into());
    }
    let y = t.rules.layers.clone();
    let gates = boolean(
        &layer_rects(flat, y.poly2),
        &layer_rects(flat, y.comp),
        BoolOp::And,
    );
    let mut b = Builder::new(t, flat, &gates);
    b.link_all();
    let wells = find_wells(&mut b);
    let well_ix = RectIndex::new(&wells.regions);
    let pplus = layer_rects(flat, y.pplus);
    let pp = RectIndex::new(&pplus);
    let diff = b.rects[DIFF].clone();
    let poly = b.rects[POLY].clone();
    let (dix, pix) = (RectIndex::new(&diff), RectIndex::new(&poly));

    let mut raw: Vec<Fet> = Vec::new();
    let mut sides = Vec::new();
    let nm = |du: i64| t.rules.dbu.nm(du).round() as i64;
    for g in &gates {
        let near: Vec<(usize, Rect)> = dix.near(g).into_iter().map(|i| (i, diff[i])).collect();
        let Some((pair, w, l)) = channel_sides(g, &near) else {
            b.issues.push(format!("malformed transistor gate at {g:?}"));
            continue;
        };
        let center = Rect::square((g.x0 + g.x1) / 2, (g.y0 + g.y1) / 2, 2);
        let pmos = !pp.near(&center).is_empty();
        let well = well_ix.near(&center).first().map(|&k| wells.group[k]);
        let bulk = match (pmos, well) {
            (true, Some(w)) => wells.bulk.get(&w).copied(),
            (false, None) => wells.substrate,
            _ => {
                b.issues
                    .push(format!("implant and well disagree at gate {g:?}"));
                continue;
            }
        };
        let Some(bulk) = bulk else {
            b.issues.push(format!("untapped bulk under gate {g:?}"));
            continue;
        };
        let gate_poly = pix.near(&center)[0];
        raw.push(Fet {
            pmos,
            w_nm: nm(w),
            l_nm: nm(l),
            d: b.root(DIFF, pair[0]),
            g: b.root(POLY, gate_poly),
            s: b.root(DIFF, pair[1]),
            b: bulk,
        });
        sides.push(pair);
    }
    let junctions = diffusion_junctions(&diff, &sides);
    Ok(finish(b, raw, junctions))
}

fn finish(mut b: Builder<'_>, mut fets: Vec<Fet>, junctions: Vec<[Junction; 2]>) -> Extracted {
    let mut dense: BTreeMap<usize, usize> = BTreeMap::new();
    let mut net: [Vec<usize>; CONDUCTORS] = Default::default();
    for (l, ids) in net.iter_mut().enumerate() {
        for i in 0..b.rects[l].len() {
            let root = b.root(l, i);
            let next = dense.len();
            ids.push(*dense.entry(root).or_insert(next));
        }
    }
    for f in &mut fets {
        (f.d, f.g, f.s, f.b) = (dense[&f.d], dense[&f.g], dense[&f.s], dense[&f.b]);
    }
    let mut names: Vec<Option<String>> = vec![None; dense.len()];
    let mut ports: BTreeMap<String, usize> = BTreeMap::new();
    let wires = Conductors {
        rects: b.rects.clone(),
        net,
    };
    for label in &b.flat.labels {
        let Some(l) = (0..5).find(|&l| b.t.pin_layer(l) == label.layer) else {
            continue;
        };
        let text = label.text.to_ascii_lowercase();
        let Some(n) = wires.net_at(METAL + l, label.x, label.y) else {
            b.issues.push(format!("label {text:?} is not on metal"));
            continue;
        };
        if ports.insert(text.clone(), n).is_some_and(|old| old != n) {
            b.issues.push(format!("open port {text:?}"));
        }
        match &names[n] {
            Some(old) if *old != text => b.issues.push(format!("short of {old:?} and {text:?}")),
            _ => names[n] = Some(text),
        }
    }
    let mims = extract_mims(&mut b, &wires);
    let nets = names
        .into_iter()
        .enumerate()
        .map(|(i, n)| n.unwrap_or_else(|| format!("n{i}")))
        .collect();
    let graph = FetNet {
        nets,
        ports: ports.into_iter().collect(),
        fets,
    };
    let mut issues = b.issues;
    issues.extend(floating_nets(&graph, &mims));
    Extracted {
        graph,
        wires,
        junctions,
        mims,
        issues,
    }
}

fn extract_mims(b: &mut Builder<'_>, wires: &Conductors) -> Vec<Mim> {
    let y = &b.t.rules.layers;
    let marks = [
        layer_rects(b.flat, y.cap_mk),
        layer_rects(b.flat, y.mim_l_mk),
    ];
    let plates = &wires.rects[METAL + 3];
    let ix = RectIndex::new(plates);
    let mut out = Vec::new();
    for (i, top) in wires.rects[FUSETOP].iter().enumerate() {
        if marks.iter().any(|m| !m.iter().any(|r| overlaps(r, top))) {
            let what = format!("MIM at {top:?} lacks a CAP_MK or MIM_L_MK marker");
            b.issues.push(what);
        }
        let under = ix
            .near(top)
            .into_iter()
            .find(|&k| overlaps(&plates[k], top));
        match under {
            Some(k) => out.push(Mim {
                top: wires.net[FUSETOP][i],
                bottom: wires.net[METAL + 3][k],
                area_du2: top.w() * top.h(),
            }),
            None => b
                .issues
                .push(format!("MIM without bottom plate at {top:?}")),
        }
    }
    out
}

fn floating_nets(graph: &FetNet, mims: &[Mim]) -> Vec<String> {
    let mut driven = vec![false; graph.nets.len()];
    let mut gated = vec![false; graph.nets.len()];
    for f in &graph.fets {
        driven[f.d] = true;
        driven[f.s] = true;
        driven[f.b] = true;
        gated[f.g] = true;
    }
    for m in mims {
        driven[m.top] = true;
        driven[m.bottom] = true;
    }
    for (_, n) in &graph.ports {
        driven[*n] = true;
    }
    (0..graph.nets.len())
        .filter(|&n| !driven[n])
        .map(|n| {
            let what = if gated[n] { "gate" } else { "conductor" };
            format!("floating {what} net {}", graph.nets[n])
        })
        .collect()
}

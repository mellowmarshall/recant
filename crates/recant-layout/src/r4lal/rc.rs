#![doc = "Distributed RC extraction of top-level wiring from drawn polygons."]

use std::collections::BTreeMap;

use crate::r4lal::extract::layer_rects;
use crate::r4lal::gds_in::GdsStruct;
use crate::r4lal::region::{RectIndex, UnionFind, abuts, area, overlaps};
use crate::r4lal::tech::Tech;
use crate::shapes::Rect;

const TOP_PLATE: usize = 5;
const LAYERS: usize = 6;
const CG_TOLERANCE: f64 = 1e-12;

#[doc = "Electrical access point: an instance pin, or a macro port when `inst` is `None`."]
#[derive(Clone, Debug)]
pub(crate) struct Attach {
    pub(crate) inst: Option<usize>,
    pub(crate) port: String,
    pub(crate) l: usize,
    pub(crate) rect: Rect,
}

#[doc = "Resistor mesh with grounded node capacitance for one connected wire."]
#[derive(Clone, Debug, Default)]
pub(crate) struct Mesh {
    pub(crate) cap_f: Vec<f64>,
    pub(crate) mim_f: Vec<f64>,
    pub(crate) res: Vec<(usize, usize, f64)>,
    pub(crate) attaches: Vec<(usize, usize)>,
}

struct Point {
    rect: usize,
    pos: i64,
}

struct Net<'a> {
    t: &'a Tech,
    rects: Vec<(usize, Rect)>,
    points: Vec<Point>,
    merge: Vec<(usize, usize)>,
    res: Vec<(usize, usize, f64)>,
}

fn center(a: &Rect, b: &Rect) -> (i64, i64) {
    (
        (a.x0.max(b.x0) + a.x1.min(b.x1)) / 2,
        (a.y0.max(b.y0) + a.y1.min(b.y1)) / 2,
    )
}

impl Net<'_> {
    fn point(&mut self, rect: usize, at: (i64, i64)) -> usize {
        let r = self.rects[rect].1;
        let pos = if r.w() >= r.h() { at.0 } else { at.1 };
        self.points.push(Point { rect, pos });
        self.points.len() - 1
    }

    fn joint(&mut self, rects: &[usize], at: (i64, i64)) -> Option<usize> {
        let ids: Vec<usize> = rects.iter().map(|&r| self.point(r, at)).collect();
        self.merge.extend(ids.windows(2).map(|w| (w[0], w[1])));
        ids.first().copied()
    }
}

fn collect<'a>(t: &'a Tech, shapes: &GdsStruct) -> (Net<'a>, Vec<usize>, UnionFind) {
    let y = &t.rules.layers;
    let mut rects = Vec::new();
    let mut base = vec![0];
    let layers: Vec<Vec<Rect>> = (0..LAYERS)
        .map(|l| {
            let layer = if l == TOP_PLATE {
                y.fusetop
            } else {
                t.metal(l)
            };
            let mut on = layer_rects(shapes, layer);
            on.sort_unstable_by_key(|r| (r.x0, r.y0, r.x1, r.y1));
            on.dedup();
            on
        })
        .collect();
    for (l, on) in layers.iter().enumerate() {
        rects.extend(on.iter().map(|r| (l, *r)));
        base.push(rects.len());
    }
    let mut uf = UnionFind::new(rects.len());
    let mut net = Net {
        t,
        rects,
        points: Vec::new(),
        merge: Vec::new(),
        res: Vec::new(),
    };
    let index: Vec<RectIndex<'_>> = layers.iter().map(|l| RectIndex::new(l)).collect();
    for (l, on) in layers.iter().enumerate() {
        for (i, r) in on.iter().enumerate() {
            for j in index[l].near(r) {
                if j > i && abuts(r, &on[j]) {
                    uf.join(base[l] + i, base[l] + j);
                    net.joint(&[base[l] + i, base[l] + j], center(r, &on[j]));
                }
            }
        }
    }
    for l in 0..4 {
        for v in layer_rects(shapes, t.via(l)) {
            let hits = |k: usize| -> Vec<usize> {
                let near = index[k].near(&v).into_iter();
                near.filter(|&i| overlaps(&layers[k][i], &v))
                    .map(|i| base[k] + i)
                    .collect()
            };
            let plate = if l == 3 { hits(TOP_PLATE) } else { Vec::new() };
            let low = if plate.is_empty() { hits(l) } else { plate };
            let high = hits(l + 1);
            let at = ((v.x0 + v.x1) / 2, (v.y0 + v.y1) / 2);
            if let (Some(a), Some(b)) = (net.joint(&low, at), net.joint(&high, at)) {
                net.res.push((a, b, t.via_ohm(l)));
                uf.join(low[0], high[0]);
            }
        }
    }
    (net, base, uf)
}

fn attach_points(net: &mut Net<'_>, base: &[usize], attaches: &[Attach]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (k, a) in attaches.iter().enumerate() {
        let range = base[a.l]..base[a.l + 1];
        let hits: Vec<usize> = range.filter(|&i| net.rects[i].1.touches(&a.rect)).collect();
        for i in hits {
            let at = center(&net.rects[i].1, &a.rect);
            let p = net.point(i, at);
            out.push((k, p));
        }
    }
    out
}

fn segment(net: &mut Net<'_>, rect_scale: &[f64]) -> Vec<(usize, f64, f64)> {
    let mut by_rect: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, p) in net.points.iter().enumerate() {
        by_rect.entry(p.rect).or_default().push(i);
    }
    let mut caps = Vec::new();
    let um = net.t.rules.um(1);
    for (r, mut pts) in by_rect {
        let (l, b) = net.rects[r];
        pts.sort_unstable_by_key(|&i| net.points[i].pos);
        if l == TOP_PLATE {
            net.merge.extend(pts.windows(2).map(|w| (w[0], w[1])));
            let c = net.t.um2(b.w() * b.h()) * net.t.rules.mim_cap_ff_per_um2 * 1e-15;
            caps.push((pts[0], 0.0, c));
            continue;
        }
        let (lo, hi, width) = if b.w() >= b.h() {
            (b.x0, b.x1, b.h())
        } else {
            (b.y0, b.y1, b.w())
        };
        for w in pts.windows(2) {
            let run = net.points[w[1]].pos - net.points[w[0]].pos;
            if run == 0 {
                net.merge.push((w[0], w[1]));
            } else {
                let ohm = net.t.sheet_ohm(l) * run as f64 / width as f64;
                net.res.push((w[0], w[1], ohm));
            }
        }
        let f_per_du = net.t.cap_f_per_um(l) * um * rect_scale[r];
        for (k, &i) in pts.iter().enumerate() {
            let pos = net.points[i].pos;
            let half = |other: Option<&usize>, end: i64| match other {
                Some(&o) => (net.points[o].pos + pos) as f64 / 2.0,
                None => end as f64,
            };
            let left = half(k.checked_sub(1).and_then(|k| pts.get(k)), lo);
            let right = half(pts.get(k + 1), hi);
            caps.push((i, (right - left) * f_per_du, 0.0));
        }
    }
    caps
}

#[doc = "Build one mesh per connected wire that reaches at least one attachment."]
pub(crate) fn meshes(t: &Tech, shapes: &GdsStruct, attaches: &[Attach]) -> Vec<Mesh> {
    let (mut net, base, mut uf) = collect(t, shapes);
    let links = attach_points(&mut net, &base, attaches);
    let roots: Vec<usize> = (0..net.rects.len()).map(|i| uf.find(i)).collect();
    let mut groups: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (i, (l, _)) in net.rects.iter().enumerate() {
        groups.entry((roots[i], *l)).or_default().push(i);
    }
    let mut scale = vec![1.0; net.rects.len()];
    for ids in groups.values() {
        let on: Vec<Rect> = ids.iter().map(|&i| net.rects[i].1).collect();
        let sum: i64 = on.iter().map(|r| r.w() * r.h()).sum();
        let k = area(&on) as f64 / sum as f64;
        for &i in ids {
            scale[i] = k;
        }
    }
    let caps = segment(&mut net, &scale);
    let mut nodes = UnionFind::new(net.points.len());
    for &(a, b) in &net.merge {
        nodes.join(a, b);
    }
    let mut out: BTreeMap<usize, Mesh> = BTreeMap::new();
    for &(_, p) in &links {
        out.entry(roots[net.points[p].rect]).or_default();
    }
    let mut dense: BTreeMap<usize, usize> = BTreeMap::new();
    let mut place = |p: usize, m: &mut Mesh, nodes: &mut UnionFind| {
        *dense.entry(nodes.find(p)).or_insert_with(|| {
            m.cap_f.push(0.0);
            m.mim_f.push(0.0);
            m.cap_f.len() - 1
        })
    };
    for (p, wire, mim) in caps {
        if let Some(m) = out.get_mut(&roots[net.points[p].rect]) {
            let n = place(p, m, &mut nodes);
            m.cap_f[n] += wire;
            m.mim_f[n] += mim;
        }
    }
    for &(a, b, ohm) in &net.res {
        if let Some(m) = out.get_mut(&roots[net.points[a].rect]) {
            let (i, j) = (place(a, m, &mut nodes), place(b, m, &mut nodes));
            if i != j {
                m.res.push((i, j, ohm));
            }
        }
    }
    for (k, p) in links {
        if let Some(m) = out.get_mut(&roots[net.points[p].rect]) {
            let n = place(p, m, &mut nodes);
            if !m.attaches.contains(&(k, n)) {
                m.attaches.push((k, n));
            }
        }
    }
    out.into_values().collect()
}

impl Mesh {
    pub(crate) fn wire_cap_f(&self) -> f64 {
        self.cap_f.iter().sum()
    }

    #[doc = "Node voltages for current `inject` with node `root` held at zero."]
    pub(crate) fn solve(&self, root: usize, inject: &[f64]) -> Result<Vec<f64>, String> {
        let n = self.cap_f.len();
        let mut diag = vec![0.0; n];
        for &(i, j, r) in &self.res {
            diag[i] += 1.0 / r;
            diag[j] += 1.0 / r;
        }
        let apply = |x: &[f64]| {
            let mut y = vec![0.0; n];
            for &(i, j, r) in &self.res {
                let cur = (x[i] - x[j]) / r;
                y[i] += cur;
                y[j] -= cur;
            }
            y[root] = 0.0;
            y
        };
        let mut x = vec![0.0; n];
        let mut res = inject.to_vec();
        res[root] = 0.0;
        let pre = |v: &[f64]| -> Vec<f64> {
            v.iter().zip(&diag).map(|(a, d)| a / d.max(1e-30)).collect()
        };
        let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(p, q)| p * q).sum::<f64>();
        let mut z = pre(&res);
        let mut dir = z.clone();
        let mut rz = dot(&res, &z);
        let goal = rz * CG_TOLERANCE * CG_TOLERANCE;
        for _ in 0..20 * n + 100 {
            if rz <= goal {
                return Ok(x);
            }
            let ad = apply(&dir);
            let step = rz / dot(&dir, &ad);
            for k in 0..n {
                x[k] += step * dir[k];
                res[k] -= step * ad[k];
            }
            z = pre(&res);
            let next = dot(&res, &z);
            for k in 0..n {
                dir[k] = z[k] + next / rz * dir[k];
            }
            rz = next;
        }
        Err("wire resistance mesh did not converge (disconnected wire?)".into())
    }

    #[doc = "Series resistance between two nodes and the capacitance share seen at the far node."]
    pub(crate) fn two_port(&self, a: usize, b: usize) -> Result<(f64, f64), String> {
        if a == b {
            return Ok((0.0, 0.5));
        }
        let mut inject = vec![0.0; self.cap_f.len()];
        inject[b] = 1.0;
        let v = self.solve(a, &inject)?;
        let total = self.wire_cap_f();
        let far: f64 = self.cap_f.iter().zip(&v).map(|(c, u)| c * u / v[b]).sum();
        Ok((v[b], if total > 0.0 { far / total } else { 0.5 }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gf180_rules::Gf180Rules;

    #[test]
    fn straight_and_stacked_wires_match_hand_calculation() {
        let t = Tech::new(Gf180Rules::gf180mcu_5lm_9k()).unwrap();
        let shapes = GdsStruct {
            rects: vec![
                (t.metal(1), t.wire((0, 0), (10, 0))),
                (t.via(1), t.via_rect(10, 0)),
                (t.metal(2), t.wire((10, 0), (10, 5))),
            ],
            ..GdsStruct::default()
        };
        let pin = |l, x, y| Attach {
            inst: None,
            port: String::new(),
            l,
            rect: t.wire((x, y), (x, y)),
        };
        let m = meshes(&t, &shapes, &[pin(1, 0, 0), pin(2, 10, 5)]);
        assert_eq!(m.len(), 1);
        let ends: Vec<usize> = m[0].attaches.iter().map(|a| a.1).collect();
        let (r, far) = m[0].two_port(ends[0], ends[1]).unwrap();
        let squares = 660.0 / 380.0;
        assert!((r - (15.0 * squares * 0.09 + 4.5)).abs() < 1e-9);
        let c = (6.98 * 175.0 + 3.68 * 165.0) * 1e-18;
        assert!((m[0].wire_cap_f() - c).abs() < 1e-24);
        assert!(far > 0.0 && far < 1.0);
    }
}

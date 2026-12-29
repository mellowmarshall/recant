#![doc = "Exact star-mesh reduction of extracted RC meshes to their attached nodes."]

use std::collections::{BTreeMap, BTreeSet};

use crate::r4lal::rc::Mesh;

const ROOT: usize = 0;
const WIRE: usize = 1;

const MAX_FILL_DEGREE: usize = 10;

impl Mesh {
    #[doc = "Eliminate internal nodes, keeping port resistance, total capacitance, and Elmore delay."]
    pub(crate) fn reduced(&self) -> Self {
        let n = self.cap_f.len();
        let mut adj: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); n];
        for &(a, b, r) in &self.res {
            *adj[a].entry(b).or_insert(0.0) += 1.0 / r;
            *adj[b].entry(a).or_insert(0.0) += 1.0 / r;
        }
        let keep: BTreeSet<usize> = self.attaches.iter().map(|a| a.1).collect();
        let (mut cap, mut mim) = (self.cap_f.clone(), self.mim_f.clone());
        let mut queue: BTreeSet<(usize, usize)> = (0..n)
            .filter(|i| !keep.contains(i))
            .map(|i| (adj[i].len(), i))
            .collect();
        let mut gone = vec![false; n];
        while let Some((degree, k)) = queue.pop_first() {
            if degree > MAX_FILL_DEGREE {
                break;
            }
            gone[k] = true;
            let star: Vec<(usize, f64)> = std::mem::take(&mut adj[k]).into_iter().collect();
            let total: f64 = star.iter().map(|s| s.1).sum();
            let before: Vec<usize> = star.iter().map(|&(i, _)| adj[i].len()).collect();
            for (x, &(i, gi)) in star.iter().enumerate() {
                adj[i].remove(&k);
                cap[i] += cap[k] * gi / total;
                mim[i] += mim[k] * gi / total;
                for &(j, gj) in &star[x + 1..] {
                    *adj[i].entry(j).or_insert(0.0) += gi * gj / total;
                    *adj[j].entry(i).or_insert(0.0) += gi * gj / total;
                }
            }
            for (&(i, _), old) in star.iter().zip(before) {
                if queue.remove(&(old, i)) {
                    queue.insert((adj[i].len(), i));
                }
            }
        }
        let mut dense = vec![0; n];
        let mut out = Self::default();
        for i in (0..n).filter(|&i| !gone[i]) {
            dense[i] = out.cap_f.len();
            out.cap_f.push(cap[i]);
            out.mim_f.push(mim[i]);
        }
        for i in (0..n).filter(|&i| !gone[i]) {
            let above = adj[i].range(i + 1..);
            out.res
                .extend(above.map(|(&j, g)| (dense[i], dense[j], 1.0 / g)));
        }
        out.attaches = self.attaches.iter().map(|&(a, i)| (a, dense[i])).collect();
        out
    }

    #[doc = "Uncoupled star with the Elmore delay of every loaded pin, the total capacitance, and the ramp loss of the mesh when all pins switch together; `load_f` is the pin load of each attachment."]
    pub(crate) fn star(&self, root: usize, load_f: &[f64]) -> Result<Self, String> {
        let n = self.cap_f.len();
        let mut load = vec![0.0; n];
        for (&(_, i), c) in self.attaches.iter().zip(load_f) {
            load[i] += c;
        }
        let own: Vec<f64> = (0..n).map(|i| self.cap_f[i] + self.mim_f[i]).collect();
        let total: Vec<f64> = own.iter().zip(&load).map(|(a, b)| a + b).collect();
        let delay = self.solve(root, &total)?;
        let sum: f64 = own.iter().sum();
        let loss: f64 = own.iter().zip(&delay).map(|(c, d)| c * d).sum();
        let mut out = Self {
            cap_f: vec![0.0, self.wire_cap_f()],
            mim_f: vec![0.0, self.mim_f.iter().sum()],
            res: vec![(ROOT, WIRE, loss / (sum * sum))],
            attaches: Vec::new(),
        };
        let mut place: BTreeMap<usize, usize> = BTreeMap::from([(root, ROOT)]);
        for &(a, i) in &self.attaches {
            let next = out.cap_f.len();
            let at = *place.entry(i).or_insert(next);
            if at == next {
                if load[i] <= 0.0 {
                    return Err("clock pin without a load".into());
                }
                out.cap_f.push(0.0);
                out.mim_f.push(0.0);
                out.res.push((ROOT, at, delay[i] / load[i]));
            }
            out.attaches.push((a, at));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduction_keeps_port_resistance_capacitance_and_elmore_delay() {
        let full = Mesh {
            cap_f: vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            mim_f: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            res: vec![
                (0, 1, 1.0),
                (1, 2, 2.0),
                (2, 3, 0.5),
                (3, 4, 3.0),
                (1, 4, 4.0),
                (3, 5, 1.5),
            ],
            attaches: vec![(0, 0), (1, 4), (2, 5)],
        };
        let small = full.reduced();
        assert_eq!(small.cap_f.len(), 3);
        assert!((small.wire_cap_f() - full.wire_cap_f()).abs() < 1e-12);
        let sum =
            |m: &Mesh| -> Vec<f64> { m.cap_f.iter().zip(&m.mim_f).map(|(a, b)| a + b).collect() };
        let (a, b) = (
            full.solve(0, &sum(&full)).unwrap(),
            small.solve(small.attaches[0].1, &sum(&small)).unwrap(),
        );
        for (&(_, i), &(_, j)) in full.attaches.iter().zip(&small.attaches) {
            assert!((a[i] - b[j]).abs() < 1e-9);
            let (r, s) = (
                full.two_port(0, i).unwrap().0,
                small.two_port(small.attaches[0].1, j).unwrap().0,
            );
            assert!((r - s).abs() < 1e-9);
        }
    }

    #[test]
    fn star_keeps_pin_delay_capacitance_and_ramp_loss_without_coupling() {
        let full = Mesh {
            cap_f: vec![1.0, 2.0, 3.0, 4.0],
            mim_f: vec![0.0, 5.0, 0.0, 0.0],
            res: vec![(0, 1, 1.0), (1, 2, 2.0), (1, 3, 0.5), (2, 3, 4.0)],
            attaches: vec![(7, 0), (8, 2), (9, 3), (4, 3)],
        };
        let load = [0.0, 3.0, 2.0, 1.0];
        let star = full.star(0, &load).unwrap();
        assert_eq!(star.res.len(), 3);
        assert!(star.res.iter().all(|r| r.0 == ROOT));
        let run = |m: &Mesh, root: usize| {
            let mut c: Vec<f64> = m.cap_f.iter().zip(&m.mim_f).map(|(a, b)| a + b).collect();
            for (&(_, i), l) in m.attaches.iter().zip(load) {
                c[i] += l;
            }
            let v = m.solve(root, &c).unwrap();
            let loss: f64 = c.iter().zip(&v).map(|(a, b)| a * b).sum();
            (c.iter().sum::<f64>(), v, loss)
        };
        let ((c, v, loss), (d, w, kept)) = (run(&full, 0), run(&star, ROOT));
        assert!((c - d).abs() < 1e-12 && (loss - kept).abs() < 1e-9);
        for (&(a, i), &(b, j)) in full.attaches.iter().zip(&star.attaches) {
            assert!(a == b && (v[i] - w[j]).abs() < 1e-9);
        }
        assert!(full.star(0, &[0.0; 4]).is_err());
    }
}

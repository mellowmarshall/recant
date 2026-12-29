use crate::{
    Result,
    circuit::Circuit,
    ledger::{Ledger, stored},
    lut::Table,
    sparse_lu::Matrix,
};

struct Charges {
    node: Vec<f64>,
    terminal: Vec<[f64; 3]>,
}

impl Charges {
    fn new(c: &Circuit) -> Self {
        Self {
            node: vec![0.; c.names.len()],
            terminal: vec![[0.; 3]; c.mos.len()],
        }
    }
}

pub struct Stepper<'a> {
    c: &'a Circuit,
    lut: &'a [Table],
    pub matrix: Matrix,
    slots: Vec<[[usize; 3]; 3]>,
    caps: Vec<[usize; 4]>,
    residual: Vec<f64>,
    charge: Charges,
    loss: [f64; 3],
    junction: f64,
    weak: f64,
    reverse: f64,
    first: usize,
    pub iterations: usize,
}

pub struct Shot {
    pub v: Vec<Vec<f64>>,
    pub ledger: Ledger,
}

impl<'a> Stepper<'a> {
    pub fn new(c: &'a Circuit, lut: &'a [Table]) -> Self {
        let first = if c.tank.is_some() { 4 } else { 12 };
        let mut pattern = Vec::new();
        for m in &c.mos {
            for i in m.nodes {
                for j in m.nodes {
                    pattern.push((i, j));
                }
            }
        }
        let cap_pairs = |&(i, j, _): &(usize, usize, f64)| [(i, i), (i, j), (j, i), (j, j)];
        pattern.extend(c.caps.iter().flat_map(cap_pairs));
        for k in 0..4 {
            let (p, y, s) = (4 + k, 8 + k, 12 + k);
            pattern.extend([
                (s, s),
                (s, p),
                (p, p),
                (p, s),
                (p, y),
                (p, 8 + (k + 3) % 4),
                (y, p),
                (y, y),
            ]);
        }
        let matrix = Matrix::new(first, c.names.len(), pattern);
        let slots = c
            .mos
            .iter()
            .map(|m| m.nodes.map(|i| m.nodes.map(|j| matrix.slot(i, j))))
            .collect();
        let caps = c
            .caps
            .iter()
            .map(|v| cap_pairs(v).map(|(i, j)| matrix.slot(i, j)))
            .collect();
        Self {
            c,
            lut,
            matrix,
            first,
            slots,
            caps,
            residual: vec![0.; c.names.len()],
            charge: Charges::new(c),
            loss: [0.; 3],
            junction: 0.,
            weak: 0.,
            reverse: 0.,
            iterations: 0,
        }
    }

    pub(crate) fn stamp(&mut self, v: &[f64], a: f64) -> Result<()> {
        let charge = &mut self.charge.node;
        let current = &mut self.residual;
        let mat = &mut self.matrix;
        self.loss.fill(0.);
        self.junction = 0.;
        self.weak = 0.;
        self.reverse = 0.;
        charge.fill(0.);
        current.fill(0.);
        mat.clear();
        for (k, m) in self.c.mos.iter().enumerate() {
            let [g, d, s] = m.nodes;
            let relative = m.nodes.map(|i| v[i] - v[m.body]);
            let point = self.lut[m.model]
                .eval(relative)
                .map_err(|e| format!("MOS {k} {:?}: {e}", m.nodes))?;
            let [ids, qg, qd, qs] = point.f;
            self.charge.terminal[k] = [qg, qd, qs];
            let drop = v[d] - v[s];
            let bias = if m.body == 1 {
                v[d].max(v[s]) - v[g]
            } else {
                v[g] - v[d].min(v[s])
            };
            let bucket = if bias < 0.1 * v[1] {
                1
            } else if drop.abs() > 0.1 * v[1] {
                2
            } else {
                0
            };
            self.loss[bucket] += ids * drop;
            if m.weak {
                self.weak += ids * drop;
                if drop < 0. {
                    self.reverse += ids * drop;
                }
            }
            current[d] += ids;
            current[s] -= ids;
            let slots = &self.slots[k];
            for (i, r) in m.nodes.into_iter().enumerate() {
                charge[r] += point.f[i + 1];
                charge[m.body] -= point.f[i + 1];
                for j in 0..3 {
                    let channel = match i {
                        1 => point.jac[j][0],
                        2 => -point.jac[j][0],
                        _ => 0.,
                    };
                    mat.add(slots[i][j], a * point.jac[j][i + 1] + channel);
                }
                if i != 0 {
                    current[r] += point.body[i - 1];
                    current[m.body] -= point.body[i - 1];
                    mat.add(slots[i][i], point.slope[i - 1]);
                    self.junction += relative[i] * point.body[i - 1];
                }
            }
        }
        for (&(i, j, c), &[ii, ij, ji, jj]) in self.c.caps.iter().zip(&self.caps) {
            let q = c * (v[i] - v[j]);
            charge[i] += q;
            charge[j] -= q;
            mat.add(ii, a * c);
            mat.add(ij, -a * c);
            mat.add(ji, -a * c);
            mat.add(jj, a * c);
        }
        for k in 0..4 {
            let (p, y, s, prev) = (4 + k, 8 + k, 12 + k, 8 + (k + 3) % 4);
            let g = self.c.r[k].recip();
            let tile = g / self.c.copies as f64;
            current[s] += (v[s] - v[p]) * tile;
            mat.add(mat.slot(s, s), tile);
            mat.add(mat.slot(s, p), -tile);
            if let Some(t) = &self.c.tank {
                let x = v[p] - v[1] / 2.;
                let u = v[y];
                let h = t.gain / t.amp.powi(2);
                let gm = t.loss + t.gain - h * (x * x + u * u);
                let drive = gm * x + t.lock * (v[prev] - x);
                charge[p] = t.c * v[p];
                charge[y] = t.l * u / t.z;
                current[p] = (u - drive) / t.z + (v[p] - v[s]) * g;
                current[y] = t.loss * u - x;
                mat.add(
                    mat.slot(p, p),
                    a * t.c + g - (gm - 2. * h * x * x - t.lock) / t.z,
                );
                mat.add(mat.slot(p, s), -g);
                mat.add(mat.slot(p, y), (1. + 2. * h * x * u) / t.z);
                mat.add(mat.slot(p, prev), -t.lock / t.z);
                mat.add(mat.slot(y, p), -1.);
                mat.add(mat.slot(y, y), a * t.l / t.z + t.loss);
            }
        }
        Ok(())
    }

    fn record(&self, e: &mut Ledger, v: [&[f64]; 3], last: &Charges, older: &Charges, dt: f64) {
        let [now, prev, old] = v;
        let copies = self.c.copies as f64;
        let scale = copies / self.c.orbit as f64;
        let dc = (1..4)
            .chain(self.c.shifted.then_some(crate::waveform::CLAMP))
            .map(|i| now[i] * self.residual[i])
            .sum::<f64>()
            * dt
            * scale;
        e.network_step(self.c, now, dc, dt / self.c.orbit as f64);
        for (total, p) in e.channel.iter_mut().zip(self.loss) {
            *total += p * dt * scale;
        }
        e.weak += self.weak * dt * scale;
        e.reverse += self.reverse * dt * scale;
        e.junction += self.junction * dt * scale;
        for (k, m) in self.c.mos.iter().enumerate() {
            for (i, r) in m.nodes.into_iter().enumerate() {
                let dq = 1.5 * self.charge.terminal[k][i] - 2. * last.terminal[k][i]
                    + 0.5 * older.terminal[k][i];
                e.mos_work += (now[r] - now[m.body]) * dq * scale;
            }
        }
        for &(i, j, cap) in &self.c.caps {
            let drop = now[i] - now[j];
            let dq = cap * (1.5 * drop - 2. * (prev[i] - prev[j]) + 0.5 * (old[i] - old[j]));
            e.cap_work += drop * dq * scale;
        }
    }

    pub fn march(&mut self, start: &[Vec<f64>; 2], period: f64, steps: usize) -> Result<Shot> {
        let n = steps * self.c.orbit;
        let dt = period / steps as f64;
        let mut ledger = Ledger::default();
        let mut trace = start.to_vec();
        let mut older = Charges::new(self.c);
        let mut last = Charges::new(self.c);
        for (v, q) in trace.iter().zip([&mut older, &mut last]) {
            self.stamp(v, 0.)?;
            std::mem::swap(q, &mut self.charge);
        }
        let count = if self.c.tank.is_some() {
            n + steps / 5
        } else {
            n
        };
        for step in 1..=count {
            let prev = &trace[step];
            let old = &trace[step - 1];
            let mut v = prev.clone();
            if self.c.tank.is_none() {
                for k in 0..4 {
                    v[4 + k] = self.c.clock(k, step as f64 / steps as f64);
                }
            }
            for i in self.first..v.len() {
                v[i] += (prev[i] - old[i]).clamp(-0.08, 0.08);
            }
            for iter in 0..=30 {
                if iter == 30 {
                    return Err(format!("Newton failed on step {step}"));
                }
                self.iterations += 1;
                if let Err(err) = self.stamp(&v, 1.5 / dt) {
                    if iter == 0 {
                        v[self.first..].copy_from_slice(&prev[self.first..]);
                        continue;
                    }
                    return Err(format!("step {step}: {err}"));
                }
                for (i, r) in self.residual.iter_mut().enumerate() {
                    *r +=
                        (1.5 * self.charge.node[i] - 2. * last.node[i] + 0.5 * older.node[i]) / dt;
                }
                let norm = self.matrix.solve(&mut self.residual)?;
                if norm < 2e-10 {
                    break;
                }
                let damp = (0.18 / norm).min(1.);
                for (x, delta) in v[self.first..].iter_mut().zip(&self.residual[self.first..]) {
                    *x -= damp * delta;
                }
            }
            if step <= n {
                self.record(&mut ledger, [&v, prev, old], &last, &older, dt);
            }
            trace.push(v);
            std::mem::swap(&mut older, &mut last);
            std::mem::swap(&mut last, &mut self.charge);
        }
        ledger.storage =
            (stored(self.c, &trace[n + 1]) - stored(self.c, &trace[1])) / self.c.orbit as f64;
        Ok(Shot { v: trace, ledger })
    }
}

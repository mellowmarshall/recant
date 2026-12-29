use crate::Result;

#[derive(Default)]
struct Column {
    upper: Vec<(usize, f64)>,
    lower: Vec<(usize, f64)>,
    pivot: usize,
    diagonal: f64,
}

pub struct Matrix {
    first: usize,
    nodes: Vec<usize>,
    position: Vec<usize>,
    offsets: Vec<usize>,
    rows: Vec<usize>,
    values: Vec<f64>,
    factors: Vec<Column>,
    valid: usize,
    order: Vec<usize>,
    stack: Vec<(usize, usize)>,
    visited: Vec<bool>,
    x: Vec<f64>,
}

impl Matrix {
    pub fn new(first: usize, end: usize, pairs: impl IntoIterator<Item = (usize, usize)>) -> Self {
        let n = end - first;
        let mut columns = vec![Vec::new(); n];
        for (i, j) in pairs {
            if i >= first && j >= first {
                columns[j - first].push(i - first);
            }
        }
        let nodes = crate::ordering::minimum_degree(first, &columns);
        let mut position = vec![0; end];
        for (i, &node) in nodes.iter().enumerate() {
            position[node] = i;
        }
        let mut offsets = vec![0];
        let mut rows = Vec::new();
        for &node in &nodes {
            let mut c = std::mem::take(&mut columns[node - first]);
            for i in &mut c {
                *i = position[*i + first];
            }
            c.sort_unstable();
            c.dedup();
            rows.extend(c);
            offsets.push(rows.len());
        }
        Self {
            first,
            nodes,
            position,
            offsets,
            values: vec![0.; rows.len() + 1],
            rows,
            factors: (0..n).map(|_| Column::default()).collect(),
            valid: 0,
            order: vec![n; n],
            stack: Vec::new(),
            visited: vec![false; n],
            x: vec![0.; n],
        }
    }

    pub fn slot(&self, i: usize, j: usize) -> usize {
        if i < self.first || j < self.first {
            return self.rows.len();
        }
        let j = self.position[j];
        let start = self.offsets[j];
        start
            + self.rows[start..self.offsets[j + 1]]
                .binary_search(&self.position[i])
                .expect("unstamped entry")
    }

    pub fn add(&mut self, index: usize, value: f64) {
        self.values[index] += value;
    }

    pub fn clear(&mut self) {
        self.values.fill(0.);
    }

    fn symbolic(&mut self, k: usize) {
        let (left, right) = self.factors.split_at_mut(k);
        let col = &mut right[0];
        col.upper.clear();
        col.lower.clear();
        for &root in &self.rows[self.offsets[k]..self.offsets[k + 1]] {
            if self.visited[root] {
                continue;
            }
            self.stack.push((root, 0));
            self.visited[root] = true;
            while let Some((i, next)) = self.stack.last_mut() {
                let r = *i;
                let j = self.order[r];
                if j >= k {
                    col.lower.push((r, 0.));
                } else if let Some(&(child, _)) = left[j].lower.get(*next) {
                    *next += 1;
                    if !self.visited[child] {
                        self.visited[child] = true;
                        self.stack.push((child, 0));
                    }
                    continue;
                } else {
                    col.upper.push((j, 0.));
                }
                self.stack.pop();
            }
        }
        col.upper.reverse();
        for &(j, _) in &col.upper {
            self.visited[left[j].pivot] = false;
        }
        for &(i, _) in &col.lower {
            self.visited[i] = false;
        }
    }

    pub fn solve(&mut self, b: &mut [f64]) -> Result<f64> {
        let result = self.factor_solve(b);
        if result.is_err() {
            self.x.fill(0.);
            self.valid = 0;
        }
        result
    }

    fn factor_solve(&mut self, b: &mut [f64]) -> Result<f64> {
        let n = self.nodes.len();
        self.order.fill(n);
        for k in 0..n {
            let cached = k < self.valid;
            if !cached {
                self.symbolic(k);
            }
            for pos in self.offsets[k]..self.offsets[k + 1] {
                self.x[self.rows[pos]] = self.values[pos];
            }
            let (left, right) = self.factors.split_at_mut(k);
            let c = &mut right[0];
            for (j, u) in &mut c.upper {
                let prev = &left[*j];
                *u = self.x[prev.pivot];
                self.x[prev.pivot] = 0.;
                for &(r, l) in &prev.lower {
                    self.x[r] -= l * *u;
                }
            }
            let mut largest = 0.;
            let mut pick = 0;
            let mut diag = None;
            let candidates = c
                .lower
                .iter()
                .map(|&(r, _)| r)
                .chain(cached.then_some(c.pivot));
            for (i, r) in candidates.enumerate() {
                let v = self.x[r].abs();
                if v > largest {
                    largest = v;
                    pick = i;
                }
                if r == k {
                    diag = Some(i);
                }
            }
            if largest == 0. || !largest.is_finite() {
                return Err(format!(
                    "singular or nonfinite Jacobian at column {}",
                    self.nodes[k]
                ));
            }
            if let Some(i) = diag
                && self.x[k].abs() >= 0.1 * largest
                && self.x[k] != 0.
            {
                pick = i;
            }
            if cached {
                c.lower.push((c.pivot, 0.));
            }
            let pivot = c.lower.swap_remove(pick).0;
            if cached && c.pivot != pivot {
                self.valid = k;
            }
            c.pivot = pivot;
            self.order[pivot] = k;
            c.diagonal = self.x[pivot];
            self.x[pivot] = 0.;
            let rhs = b[self.nodes[pivot]];
            for (r, l) in &mut c.lower {
                *l = self.x[*r] / c.diagonal;
                self.x[*r] = 0.;
                b[self.nodes[*r]] -= *l * rhs;
            }
            self.valid = self.valid.max(k + 1);
        }
        let mut norm = 0_f64;
        for (k, c) in self.factors.iter().enumerate().rev() {
            let d = b[self.nodes[c.pivot]] / c.diagonal;
            if !d.is_finite() {
                return Err("nonfinite Newton correction".into());
            }
            self.x[k] = d;
            norm = norm.max(d.abs());
            for &(j, u) in &c.upper {
                b[self.nodes[self.factors[j].pivot]] -= u * d;
            }
        }
        for (&node, x) in self.nodes.iter().zip(&mut self.x) {
            b[node] = std::mem::take(x);
        }
        Ok(norm)
    }

    #[cfg(test)]
    pub fn multiply(&self, v: &[f64]) -> Vec<f64> {
        let mut rhs = vec![0.; self.position.len()];
        for (j, range) in self.offsets.windows(2).enumerate() {
            for i in range[0]..range[1] {
                rhs[self.nodes[self.rows[i]]] += self.values[i] * v[self.nodes[j]];
            }
        }
        rhs
    }

    pub fn fill(&self) -> usize {
        self.factors
            .iter()
            .map(|c| 1 + c.lower.len() + c.upper.len())
            .sum()
    }
}

#[cfg(test)]
mod tests;

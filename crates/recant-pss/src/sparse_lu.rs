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
    end: usize,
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
                columns[end - 1 - j].push(end - 1 - i);
            }
        }
        let mut offsets = vec![0];
        let mut rows = Vec::new();
        for mut c in columns {
            c.sort_unstable();
            c.dedup();
            rows.extend(c);
            offsets.push(rows.len());
        }
        Self {
            first,
            end,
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
        let j = self.end - 1 - j;
        let start = self.offsets[j];
        start
            + self.rows[start..self.offsets[j + 1]]
                .binary_search(&(self.end - 1 - i))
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
        let n = self.end - self.first;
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
            if cached {
                c.lower.push((c.pivot, 0.));
            }
            let mut largest = 0.;
            let mut pick = 0;
            let mut diag = None;
            for (i, &(r, _)) in c.lower.iter().enumerate() {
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
                    self.end - 1 - k
                ));
            }
            if let Some(i) = diag
                && self.x[k].abs() >= 0.1 * largest
                && self.x[k] != 0.
            {
                pick = i;
            }
            let pivot = c.lower.swap_remove(pick).0;
            if cached && c.pivot != pivot {
                self.valid = k;
            }
            c.pivot = pivot;
            self.order[pivot] = k;
            c.diagonal = self.x[pivot];
            self.x[pivot] = 0.;
            let rhs = b[self.end - 1 - pivot];
            for (r, l) in &mut c.lower {
                *l = self.x[*r] / c.diagonal;
                self.x[*r] = 0.;
                b[self.end - 1 - *r] -= *l * rhs;
            }
            self.valid = self.valid.max(k + 1);
        }
        let mut norm = 0_f64;
        for (k, c) in self.factors.iter().enumerate().rev() {
            let d = b[self.end - 1 - c.pivot] / c.diagonal;
            if !d.is_finite() {
                return Err("nonfinite Newton correction".into());
            }
            self.x[k] = d;
            norm = norm.max(d.abs());
            for &(j, u) in &c.upper {
                b[self.end - 1 - self.factors[j].pivot] -= u * d;
            }
        }
        for (dst, x) in b[self.first..].iter_mut().rev().zip(&mut self.x) {
            *dst = std::mem::take(x);
        }
        Ok(norm)
    }

    #[cfg(test)]
    pub fn multiply(&self, v: &[f64]) -> Vec<f64> {
        let mut rhs = vec![0.; self.end];
        for (j, range) in self.offsets.windows(2).enumerate() {
            for i in range[0]..range[1] {
                rhs[self.end - 1 - self.rows[i]] += self.values[i] * v[self.end - 1 - j];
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
mod tests {
    use super::*;

    #[test]
    fn numeric_repivot_and_singular() {
        let mut a = Matrix::new(0, 3, (0..3).flat_map(|i| (0..3).map(move |j| (i, j))));
        for p in [0., 4., -2., 0.] {
            let mut b = [0.; 3];
            a.clear();
            for (i, row) in [[3., 2., 1.], [1., 5., 3.], [2., 1., p]].iter().enumerate() {
                for (j, &v) in row.iter().enumerate() {
                    a.add(a.slot(i, j), v);
                    b[i] += v * [3., -2., 7.][j];
                }
            }
            a.solve(&mut b).unwrap();
            for (x, y) in b.into_iter().zip([3., -2., 7.]) {
                assert!((x - y).abs() < 1e-12);
            }
        }
        a.clear();
        assert!(a.solve(&mut [1.; 3]).is_err());
    }
}

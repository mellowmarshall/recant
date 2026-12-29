//! Straight-line linear programs, common-pair synthesis, and recursive bilinear tile composition.

use crate::PackingError;
use std::collections::{BTreeMap, HashMap};

/// Reference to a linear program wire multiplied by a signed power-of-two scale (or `0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Tap {
    /// Wire index (`0..inputs` for inputs, `inputs..` for gate outputs).
    pub index: usize,
    /// Signed shift factor (`0` or `±2^k`).
    pub scale: i128,
}

impl Tap {
    /// Construct a tap with explicit wire index and scale.
    #[must_use]
    pub const fn new(index: usize, scale: i128) -> Self {
        Self { index, scale }
    }

    /// Construct a unit-scaled tap (`scale = 1`).
    #[must_use]
    pub const fn unit(index: usize) -> Self {
        Self { index, scale: 1 }
    }

    /// Checked scale multiplication returning `None` on `i128` overflow.
    #[must_use]
    pub const fn checked_times(self, factor: i128) -> Option<Self> {
        match self.scale.checked_mul(factor) {
            Some(scale) => Some(Self {
                index: self.index,
                scale,
            }),
            None => None,
        }
    }

    /// Multiply this tap's scale by `factor`, panicking on `i128` overflow.
    #[must_use]
    pub const fn times(self, factor: i128) -> Self {
        match self.checked_times(factor) {
            Some(tap) => tap,
            None => panic!("tap scale overflow"),
        }
    }
}

/// Sparse linear row mapping input index to non-zero signed integer coefficient.
pub type SparseRow = BTreeMap<usize, i128>;

/// Straight-line linear map computed by two-input shifted additions/subtractions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Linear {
    /// Number of input wires.
    pub inputs: usize,
    /// Power-of-two denominator shared by all outputs of this plane.
    pub denominator: u128,
    /// Sequence of two-input linear gates `(a, b)` computing `a + b`.
    pub gates: Vec<(Tap, Tap)>,
    /// Output taps.
    pub outputs: Vec<Tap>,
}

impl Linear {
    /// Create an empty linear program with `inputs` wires and power-of-two `denominator`.
    #[must_use]
    pub fn new(inputs: usize, denominator: u128) -> Self {
        Self {
            inputs,
            denominator,
            gates: Vec::new(),
            outputs: Vec::new(),
        }
    }

    /// Append a two-input combination gate normalizing the leading operand sign.
    pub fn combine(&mut self, mut a: Tap, mut b: Tap) -> Tap {
        if b.scale > 0 && a.scale < 0 {
            std::mem::swap(&mut a, &mut b);
        }
        let sign = if a.scale < 0 { -1 } else { 1 };
        self.gates.push((a.times(sign), b.times(sign)));
        Tap::new(self.inputs + self.gates.len() - 1, sign)
    }

    /// Finalize outputs, inserting a zero-left subtraction for any negatively scaled output tap.
    pub fn finish(&mut self, taps: impl IntoIterator<Item = Tap>) {
        for t in taps {
            let out = if t.scale < 0 {
                self.combine(Tap::new(0, 0), t)
            } else {
                t
            };
            self.outputs.push(out);
        }
    }

    /// Inline another linear program onto the given input taps, returning its output taps.
    pub fn inline(
        &mut self,
        program: &Self,
        args: impl IntoIterator<Item = Tap>,
    ) -> Result<Vec<Tap>, String> {
        let mut wires: Vec<Tap> = args.into_iter().collect();
        let resolve = |wires: &[Tap], t: Tap| {
            wires
                .get(t.index)
                .and_then(|wire| wire.checked_times(t.scale))
                .filter(|wire| wire.scale != i128::MIN)
                .ok_or_else(|| "invalid tap index or scale overflow".to_string())
        };
        for &(a, b) in &program.gates {
            let wire = self.combine(resolve(&wires, a)?, resolve(&wires, b)?);
            wires.push(wire);
        }
        program
            .outputs
            .iter()
            .map(|&t| resolve(&wires, t))
            .collect()
    }

    /// Checked expansion of every wire (inputs + gates) and every output into sparse linear forms,
    /// failing closed on any `i128` arithmetic overflow or out-of-bounds tap index.
    pub fn checked_expanded(&self) -> Result<(Vec<SparseRow>, Vec<SparseRow>), String> {
        let mut wires: Vec<SparseRow> = (0..self.inputs)
            .map(|i| {
                let mut m = BTreeMap::new();
                m.insert(i, 1);
                m
            })
            .collect();
        let scaled = |wires: &[SparseRow], t: Tap| -> Result<SparseRow, String> {
            if t.scale == 0 {
                return Ok(BTreeMap::new());
            }
            let src = wires
                .get(t.index)
                .ok_or_else(|| format!("linear tap index {} out of bounds", t.index))?;
            let mut out = BTreeMap::new();
            for (&i, &v) in src {
                let prod = v
                    .checked_mul(t.scale)
                    .ok_or("linear expansion integer overflow")?;
                out.insert(i, prod);
            }
            Ok(out)
        };
        for &(a, b) in &self.gates {
            let mut row = scaled(&wires, a)?;
            for (i, v) in scaled(&wires, b)? {
                let entry = row.entry(i).or_insert(0);
                *entry = entry
                    .checked_add(v)
                    .ok_or("linear expansion integer overflow")?;
                if *entry == 0 {
                    row.remove(&i);
                }
            }
            wires.push(row);
        }
        let mut outputs = Vec::with_capacity(self.outputs.len());
        for &t in &self.outputs {
            outputs.push(scaled(&wires, t)?);
        }
        Ok((wires, outputs))
    }

    /// Checked sparse input-index linear forms of all outputs.
    pub fn checked_rows(&self) -> Result<Vec<SparseRow>, String> {
        Ok(self.checked_expanded()?.1)
    }

    /// Expand every wire (inputs + gates) and every output into sparse input-index linear forms.
    #[must_use]
    pub fn expanded(&self) -> (Vec<SparseRow>, Vec<SparseRow>) {
        self.checked_expanded()
            .expect("linear expansion overflow or invalid tap")
    }

    /// Sparse input-index linear forms of all outputs.
    #[must_use]
    pub fn rows(&self) -> Vec<SparseRow> {
        self.checked_rows()
            .expect("linear expansion overflow or invalid tap")
    }
}

fn signed_pair(a: Tap, b: Tap) -> (Tap, Tap) {
    if a.scale > 0 {
        (a, b)
    } else {
        (a.times(-1), b.times(-1))
    }
}

/// Synthesize a `Linear` straight-line program from an integer matrix of signed powers of two
/// using greedy common-pair elimination with deterministic first-seen tie breaking.
pub fn synthesize(matrix: &[Vec<i128>], denominator: u128) -> Result<Linear, String> {
    if !denominator.is_power_of_two() {
        return Err("expected a positive power of two".to_string());
    }
    if matrix.is_empty() {
        return Err("empty or ragged linear form".to_string());
    }
    let inputs = matrix[0].len();
    let mut program = Linear::new(inputs, denominator);
    let mut forms: Vec<Vec<Tap>> = Vec::with_capacity(matrix.len());
    for row in matrix {
        if row.len() != inputs || !row.iter().any(|&x| x != 0) {
            return Err("empty or ragged linear form".to_string());
        }
        if row.iter().any(|&x| {
            let ax = x.unsigned_abs();
            x == i128::MIN || (ax != 0 && !ax.is_power_of_two())
        }) {
            return Err("only signed shifts are supported".to_string());
        }
        forms.push(
            row.iter()
                .enumerate()
                .filter_map(|(i, &c)| (c != 0).then_some(Tap::new(i, c)))
                .collect(),
        );
    }

    loop {
        let mut counts: Vec<((Tap, Tap), usize)> = Vec::new();
        let mut index_of: HashMap<(Tap, Tap), usize> = HashMap::new();
        for row in &forms {
            for i in 0..row.len() {
                for j in (i + 1)..row.len() {
                    let key = signed_pair(row[i], row[j]);
                    if let Some(&pos) = index_of.get(&key) {
                        counts[pos].1 += 1;
                    } else {
                        index_of.insert(key, counts.len());
                        counts.push((key, 1));
                    }
                }
            }
        }
        let mut best: Option<((Tap, Tap), usize)> = None;
        for &(pair, cnt) in &counts {
            if best.is_none_or(|(_, bc)| cnt > bc) {
                best = Some((pair, cnt));
            }
        }
        let Some(((mut a, mut b), max_cnt)) = best else {
            break;
        };
        if max_cnt < 2 {
            break;
        }
        let neg_pair = [a.times(-1), b.times(-1)];
        if forms.iter().any(|r| r.as_slice() == neg_pair) {
            a = a.times(-1);
            b = b.times(-1);
        }
        let common = program.combine(a, b);
        for row in &mut forms {
            for sign in [1i128, -1i128] {
                let x = a.times(sign);
                let y = b.times(sign);
                if let Some(px) = row.iter().position(|&t| t == x)
                    && let Some(py) = row.iter().position(|&t| t == y)
                {
                    if px < py {
                        row.remove(py);
                        row.remove(px);
                    } else {
                        row.remove(px);
                        row.remove(py);
                    }
                    row.push(common.times(sign));
                    break;
                }
            }
        }
    }

    let final_taps: Vec<Tap> = forms
        .iter()
        .map(|row| {
            let mut value = row[0];
            for &term in &row[1..] {
                value = program.combine(value, term);
            }
            value
        })
        .collect();
    program.finish(final_taps);
    Ok(program)
}

/// Bilinear `n x n` matrix-multiplication tile encoded as three linear planes `(U, V, W)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    /// Matrix dimension `n`.
    pub n: usize,
    /// Left operand encoding plane `U` (`n^2 -> rank`).
    pub u: Linear,
    /// Right operand encoding plane `V` (`n^2 -> rank`).
    pub v: Linear,
    /// Product decoding plane `W` (`rank -> n^2`).
    pub w: Linear,
}

impl Tile {
    pub(crate) fn validate(&self) -> Result<(), String> {
        let m = self
            .n
            .checked_mul(self.n)
            .ok_or("tile dimension overflow")?;
        let rank = self.rank();
        for (plane, inputs, outputs) in [(&self.u, m, rank), (&self.v, m, rank), (&self.w, rank, m)]
        {
            if !plane.denominator.is_power_of_two() {
                return Err("expected a positive power of two".to_string());
            }
            if m == 0 || rank == 0 || plane.inputs != inputs || plane.outputs.len() != outputs {
                return Err("inconsistent dimensions".to_string());
            }
        }
        Ok(())
    }

    /// Bilinear rank (number of scalar products).
    #[must_use]
    pub fn rank(&self) -> usize {
        self.u.outputs.len()
    }

    /// Reference tuple of all three planes `(U, V, W)`.
    #[must_use]
    pub const fn planes(&self) -> [&Linear; 3] {
        [&self.u, &self.v, &self.w]
    }
}

/// Row-major block index permutation mapping `(outer, inner)` block layout to flat `n x n` order.
#[must_use]
pub fn block_order(outer: usize, inner: usize) -> Vec<usize> {
    let n = outer * inner;
    let mut order = Vec::with_capacity(n * n);
    for i in 0..outer {
        for j in 0..outer {
            for a in 0..inner {
                for b in 0..inner {
                    order.push((i * inner + a) * n + j * inner + b);
                }
            }
        }
    }
    order
}

/// Recursively compose an `outer` tile with an `inner` tile into an `(outer.n * inner.n)` tile.
pub fn compose(outer: &Tile, inner: &Tile) -> Result<Tile, PackingError> {
    outer.validate()?;
    inner.validate()?;
    let product = |a: &Linear, b: &Linear| {
        a.denominator
            .checked_mul(b.denominator)
            .ok_or(PackingError::DenominatorOverflow)
    };
    let du = product(&outer.u, &inner.u)?;
    let dv = product(&outer.v, &inner.v)?;
    let dw = product(&outer.w, &inner.w)?;
    let order = block_order(outer.n, inner.n);
    let size = inner.n * inner.n;

    let encode = |first: &Linear, second: &Linear, denominator| -> Result<Linear, String> {
        let mut p = Linear::new(order.len(), denominator);
        let columns: Vec<Vec<Tap>> = (0..size)
            .map(|k| {
                let slice = order
                    .iter()
                    .skip(k)
                    .step_by(size)
                    .map(|&idx| Tap::unit(idx));
                p.inline(first, slice)
            })
            .collect::<Result<_, _>>()?;
        let outer_rows = columns[0].len();
        let mut out = Vec::with_capacity(outer_rows * second.outputs.len());
        for r in 0..outer_rows {
            let block = columns.iter().map(|col| col[r]);
            out.extend(p.inline(second, block)?);
        }
        p.finish(out);
        Ok(p)
    };

    let inner_rank = inner.rank();
    let total_rank = outer.rank() * inner_rank;
    let mut w = Linear::new(total_rank, dw);
    let blocks: Vec<Vec<Tap>> = (0..total_rank)
        .step_by(inner_rank)
        .map(|k| w.inline(&inner.w, (k..(k + inner_rank)).map(Tap::unit)))
        .collect::<Result<_, _>>()?;
    let columns: Vec<Vec<Tap>> = (0..size)
        .map(|pos| w.inline(&outer.w, blocks.iter().map(|b| b[pos])))
        .collect::<Result<_, _>>()?;
    let outer_m = columns[0].len();
    let mut result = vec![Tap::new(0, 0); order.len()];
    let mut flat = Vec::with_capacity(order.len());
    for r in 0..outer_m {
        for col in &columns {
            flat.push(col[r]);
        }
    }
    for (&index, tap) in order.iter().zip(flat) {
        result[index] = tap;
    }
    w.finish(result);

    Ok(Tile {
        n: outer.n * inner.n,
        u: encode(&outer.u, &inner.u, du)?,
        v: encode(&outer.v, &inner.v, dv)?,
        w,
    })
}

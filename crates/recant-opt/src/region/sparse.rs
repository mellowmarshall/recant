use crate::gf2::Mat32;
use recant_mir::eval::eval;
use recant_mir::ir::{BinOp, Expr, ShiftOp, UpdateOp, Value};
use std::cmp::Ordering;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SparseForm {
    pub(super) terms: Vec<(usize, Mat32)>,
    pub(super) k: u32,
}

impl SparseForm {
    pub(super) fn constant(k: u32) -> Self {
        Self {
            terms: Vec::new(),
            k,
        }
    }

    pub(super) fn input_under(slot: usize, zero: u32) -> Self {
        let mut mat = [0u32; 32];
        let mut any = 0u32;
        for (r, row) in mat.iter_mut().enumerate() {
            if zero >> r & 1 == 0 {
                let bit = 1u32 << r;
                *row = bit;
                any |= bit;
            }
        }
        let terms = if any == 0 {
            Vec::new()
        } else {
            vec![(slot, mat)]
        };
        Self { terms, k: 0 }
    }

    pub(super) fn is_constant(&self) -> bool {
        self.terms.is_empty()
    }

    fn can_set_mask(&self) -> u32 {
        let mut mask = self.k;
        for (_, m) in &self.terms {
            for (r, &w) in m.iter().enumerate() {
                if w != 0 {
                    mask |= 1u32 << r;
                }
            }
        }
        mask
    }

    pub(super) fn xor(&self, o: &Self) -> Self {
        let mut terms = Vec::with_capacity(self.terms.len() + o.terms.len());
        let (mut i, mut j) = (0, 0);
        while i < self.terms.len() && j < o.terms.len() {
            let (sa, ma) = &self.terms[i];
            let (sb, mb) = &o.terms[j];
            match sa.cmp(sb) {
                Ordering::Less => {
                    terms.push((*sa, *ma));
                    i += 1;
                }
                Ordering::Greater => {
                    terms.push((*sb, *mb));
                    j += 1;
                }
                Ordering::Equal => {
                    let m = std::array::from_fn(|r| ma[r] ^ mb[r]);
                    if m.iter().any(|&v| v != 0) {
                        terms.push((*sa, m));
                    }
                    i += 1;
                    j += 1;
                }
            }
        }
        terms.extend_from_slice(&self.terms[i..]);
        terms.extend_from_slice(&o.terms[j..]);
        Self {
            terms,
            k: self.k ^ o.k,
        }
    }

    pub(super) fn shift(&self, op: ShiftOp, k: u32) -> Self {
        if k >= 32 {
            return Self::constant(0);
        }
        let sh = k as usize;
        let mut terms = Vec::with_capacity(self.terms.len());
        for &(s, m) in &self.terms {
            let mut nm = [0u32; 32];
            match op {
                ShiftOp::Left => nm[sh..32].copy_from_slice(&m[..32 - sh]),
                ShiftOp::Right => nm[..32 - sh].copy_from_slice(&m[sh..32]),
            }
            if nm.iter().any(|&v| v != 0) {
                terms.push((s, nm));
            }
        }
        Self {
            terms,
            k: match op {
                ShiftOp::Left => self.k << k,
                ShiftOp::Right => self.k >> k,
            },
        }
    }

    pub(super) fn rotl(&self, k: u32) -> Self {
        let sh = (k % 32) as usize;
        if sh == 0 {
            return self.clone();
        }
        let terms = self
            .terms
            .iter()
            .map(|&(s, m)| (s, std::array::from_fn(|r| m[(r + 32 - sh) % 32])))
            .collect();
        Self {
            terms,
            k: self.k.rotate_left(sh as u32),
        }
    }

    fn and_const(&self, mask: u32) -> Self {
        let mut terms = Vec::with_capacity(self.terms.len());
        for &(s, m) in &self.terms {
            let nm = std::array::from_fn(|r| if mask >> r & 1 == 1 { m[r] } else { 0 });
            if nm.iter().any(|&v| v != 0) {
                terms.push((s, nm));
            }
        }
        Self {
            terms,
            k: self.k & mask,
        }
    }

    fn or_const(&self, mask: u32) -> Self {
        let mut terms = Vec::with_capacity(self.terms.len());
        for &(s, m) in &self.terms {
            let nm = std::array::from_fn(|r| if mask >> r & 1 == 0 { m[r] } else { 0 });
            if nm.iter().any(|&v| v != 0) {
                terms.push((s, nm));
            }
        }
        Self {
            terms,
            k: self.k | mask,
        }
    }
}

type SparseRow = Vec<(usize, u32)>;

fn bit_of(w: &SparseForm) -> Option<(Option<SparseRow>, u32)> {
    let mut s: Option<SparseRow> = None;
    let mut d = 0u32;
    let mut cur = Vec::new();
    for r in 0..32 {
        cur.clear();
        for (slot, m) in &w.terms {
            if m[r] != 0 {
                cur.push((*slot, m[r]));
            }
        }
        if cur.is_empty() {
            continue;
        }
        match &s {
            Some(t) if *t != cur => return None,
            None => s = Some(cur.clone()),
            Some(_) => {}
        }
        d |= 1u32 << r;
    }
    Some((s, d))
}

fn of_one_bit(ws: &[&SparseForm], f: impl Fn(&[u32]) -> Option<u32>) -> Option<SparseForm> {
    let mut s: Option<SparseRow> = None;
    let mut d = Vec::with_capacity(ws.len());
    for w in ws {
        let (t, dw) = bit_of(w)?;
        if let Some(t) = t {
            if s.as_ref().is_some_and(|prev| prev != &t) {
                return None;
            }
            s = Some(t);
        }
        d.push(dw);
    }
    let s = s?;
    let w0: Vec<u32> = ws.iter().map(|w| w.k).collect();
    let w1: Vec<u32> = ws.iter().zip(&d).map(|(w, dw)| w.k ^ dw).collect();
    let (f0, f1) = (f(&w0)?, f(&w1)?);
    let diff = f0 ^ f1;
    if diff == 0 {
        return Some(SparseForm::constant(f0));
    }
    let terms = s
        .into_iter()
        .map(|(slot, word)| {
            let mat = std::array::from_fn(|r| if diff >> r & 1 == 1 { word } else { 0 });
            (slot, mat)
        })
        .collect();
    Some(SparseForm { terms, k: f0 })
}

fn lits(op: BinOp, x: u32, y: u32) -> Option<u32> {
    let e = Expr::Bin(op, Box::new(Expr::Lit(x)), Box::new(Expr::Lit(y)));
    eval(&e, &|_| None)
}

fn onebit_bin(op: BinOp, a: &SparseForm, b: &SparseForm) -> Option<SparseForm> {
    if let Some(f) = of_one_bit(&[a, b], |w| lits(op, w[0], w[1])) {
        return Some(f);
    }
    if op == BinOp::Lt && b.is_constant() && b.k.is_power_of_two() {
        let hi = a.shift(ShiftOp::Right, b.k.trailing_zeros());
        return of_one_bit(&[&hi], |w| lits(BinOp::Eq, w[0], 0));
    }
    None
}

fn onebit_not(a: &SparseForm) -> Option<SparseForm> {
    of_one_bit(&[a], |w| {
        eval(&Expr::Not(Box::new(Expr::Lit(w[0]))), &|_| None)
    })
}

pub(super) fn expr_under(
    e: &Expr,
    read: &impl Fn(Value) -> SparseForm,
    one_bit: bool,
) -> Option<SparseForm> {
    let sub = |a: &Expr| expr_under(a, read, one_bit);
    match e {
        Expr::Lit(k) => Some(SparseForm::constant(*k)),
        Expr::Val(v) => Some(read(*v)),
        Expr::Bin(op, a, b) => {
            let (fa, fb) = (sub(a)?, sub(b)?);
            match op {
                BinOp::Xor => Some(fa.xor(&fb)),
                BinOp::And if fb.is_constant() => Some(fa.and_const(fb.k)),
                BinOp::And if fa.is_constant() => Some(fb.and_const(fa.k)),
                BinOp::Or if fb.is_constant() => Some(fa.or_const(fb.k)),
                BinOp::Or if fa.is_constant() => Some(fb.or_const(fa.k)),
                BinOp::Or if fa.can_set_mask() & fb.can_set_mask() == 0 => Some(fa.xor(&fb)),
                _ if fa.is_constant() && fb.is_constant() => {
                    let lits = Expr::Bin(*op, Box::new(Expr::Lit(fa.k)), Box::new(Expr::Lit(fb.k)));
                    Some(SparseForm::constant(eval(&lits, &|_| None)?))
                }
                _ if one_bit => onebit_bin(*op, &fa, &fb),
                _ => None,
            }
        }
        Expr::Not(a) => {
            let fa = sub(a)?;
            if !fa.is_constant() {
                return one_bit.then(|| onebit_not(&fa)).flatten();
            }
            let lit = Expr::Not(Box::new(Expr::Lit(fa.k)));
            eval(&lit, &|_| None).map(SparseForm::constant)
        }
        Expr::Shift(op, a, k) => Some(sub(a)?.shift(*op, *k)),
        Expr::Wide(lane, args) => {
            let [a0, a1, b0, b1] = args
                .each_ref()
                .map(|a| sub(a).filter(SparseForm::is_constant));
            let words = [a0?.k, a1?.k, b0?.k, b1?.k];
            Some(SparseForm::constant(lane.word(words)?))
        }
    }
}

pub(super) fn update(op: UpdateOp, h: &SparseForm, e: &SparseForm) -> Option<SparseForm> {
    match op {
        UpdateOp::Xor => Some(h.xor(e)),
        UpdateOp::Rotl if e.is_constant() => Some(h.rotl(e.k & 31)),
        UpdateOp::Rotr if e.is_constant() => Some(h.rotl((32 - (e.k & 31)) % 32)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gf2::Bits;
    use crate::linear::{self, Form};
    use recant_mir::ir::{Lane, WideOp};

    fn to_dense(sf: &SparseForm, vars: usize) -> Form {
        let n = 32 * vars;
        let mut rows = vec![Bits::zero(n); 32];
        for (slot, mat) in &sf.terms {
            for (row, &word) in rows.iter_mut().zip(mat) {
                if word != 0 {
                    row.set_word(*slot, word);
                }
            }
        }
        Form { rows, k: sf.k }
    }

    fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
        Expr::Bin(op, Box::new(a), Box::new(b))
    }

    #[test]
    fn sparse_form_matches_dense_form_under_all_ops_and_onebit() {
        let vars = 6usize;
        let n = 32 * vars;
        let zeros = [0u32, 0xffff_ff00, 0xffff_fffe, u32::MAX, 0x00ff_00ff, 0];
        let mut dense: Vec<Form> = zeros
            .iter()
            .enumerate()
            .map(|(s, &z)| Form::input_under(n, s, z))
            .collect();
        let mut sparse_in: Vec<SparseForm> = zeros
            .iter()
            .enumerate()
            .map(|(s, &z)| SparseForm::input_under(s, z))
            .collect();
        dense[5] = dense[0].xor(&dense[4].rotl(7));
        sparse_in[5] = sparse_in[0].xor(&sparse_in[4].rotl(7));

        let read_d = |v: Value| dense[v.0 as usize].clone();
        let read_s = |v: Value| sparse_in[v.0 as usize].clone();

        let v = |i: u32| Expr::Val(Value(i));
        let lit = Expr::Lit;
        let sh = |op, a, k| Expr::Shift(op, Box::new(a), k);
        let exprs = vec![
            lit(0),
            lit(0xdead_beef),
            v(0),
            v(1),
            v(2),
            v(3),
            v(5),
            bin(BinOp::Xor, v(0), v(5)),
            bin(BinOp::And, v(0), lit(0x0f0f_f0f0)),
            bin(BinOp::And, lit(0x00ff_0000), v(5)),
            bin(BinOp::And, v(0), v(1)),
            bin(BinOp::Or, v(0), lit(0x0000_00ff)),
            bin(BinOp::Or, lit(0xff00_0000), v(4)),
            bin(BinOp::Or, sh(ShiftOp::Left, v(2), 1), v(2)),
            bin(BinOp::Or, v(0), v(1)),
            bin(BinOp::Add, lit(12), lit(30)),
            bin(BinOp::Sub, lit(0), v(2)),
            bin(BinOp::Mul, v(2), lit(0x1234_5678)),
            bin(BinOp::Eq, v(2), lit(0)),
            bin(BinOp::Lt, bin(BinOp::Xor, v(1), lit(128)), lit(128)),
            bin(BinOp::Add, v(0), v(1)),
            Expr::Not(Box::new(lit(0))),
            Expr::Not(Box::new(lit(7))),
            Expr::Not(Box::new(v(2))),
            Expr::Not(Box::new(v(0))),
            sh(ShiftOp::Left, v(5), 0),
            sh(ShiftOp::Left, v(5), 13),
            sh(ShiftOp::Right, v(5), 31),
            sh(ShiftOp::Left, v(5), 32),
            sh(ShiftOp::Right, v(5), 64),
            Expr::Wide(
                Lane {
                    op: WideOp::MulHi,
                    hi: false,
                },
                Box::new([lit(3), lit(4), lit(5), lit(6)]),
            ),
            Expr::Wide(
                Lane {
                    op: WideOp::MulHi,
                    hi: true,
                },
                Box::new([v(0), lit(4), lit(5), lit(6)]),
            ),
        ];

        for one_bit in [false, true] {
            for e in &exprs {
                let got = expr_under(e, &read_s, one_bit).map(|f| to_dense(&f, vars));
                let want = linear::expr_under(e, n, &read_d, one_bit);
                assert_eq!(got, want, "expr={e:?} one_bit={one_bit}");
            }
        }

        let rhs_d = [
            Form::constant(n, 7),
            Form::constant(n, 32),
            dense[5].clone(),
        ];
        let rhs_s = [
            SparseForm::constant(7),
            SparseForm::constant(32),
            sparse_in[5].clone(),
        ];
        for op in [
            UpdateOp::Xor,
            UpdateOp::Rotl,
            UpdateOp::Rotr,
            UpdateOp::Add,
            UpdateOp::Sub,
        ] {
            for (ed, es) in rhs_d.iter().zip(&rhs_s) {
                let got = update(op, &sparse_in[5], es).map(|f| to_dense(&f, vars));
                let want = linear::update(op, &dense[5], ed);
                assert_eq!(got, want, "op={op:?}");
            }
        }
    }
}

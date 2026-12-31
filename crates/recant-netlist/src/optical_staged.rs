#![doc = "Lowering for few clock stages: fused carry cells, idle-lane reuse, and operands used in place."]

use crate::gates::Bit;
use crate::optical::RevGate;
use crate::optical_builder::RevBuilder;

fn lanes(gate: RevGate) -> [usize; 3] {
    match gate {
        RevGate::Not { target } | RevGate::OeoAbsorb { target } => [target; 3],
        RevGate::Swap { a, b } => [a, b, b],
        RevGate::Cnot { control, target } => [control, target, target],
        RevGate::Toffoli {
            control1,
            control2,
            target,
        } => [control1, control2, target],
        RevGate::Fredkin { control, a, b } => [control, a, b],
    }
}

impl RevBuilder {
    #[doc = "Record the earliest stage after `gate` on each of its lanes."]
    pub(crate) fn advance(&mut self, gate: RevGate) {
        let used = lanes(gate);
        let stage = used.iter().map(|&w| self.ready[w]).max().unwrap_or(0) + 1;
        for w in used {
            self.ready[w] = stage;
        }
    }

    #[doc = "Scratch lane for a gate on `sources`; in staged mode it takes a free lane only if that lane is idle when the sources are."]
    pub(crate) fn alloc_scratch_for(&mut self, sources: impl Iterator<Item = usize>) -> usize {
        if !self.staged {
            return self.alloc_scratch();
        }
        let start = sources.map(|w| self.ready[w]).max().unwrap_or(0);
        let idle = |w: &usize| self.ready[*w] <= start;
        let best = (0..self.free_scratch.len())
            .filter(|&k| idle(&self.free_scratch[k]))
            .max_by_key(|&k| self.ready[self.free_scratch[k]]);
        if let Some(k) = best {
            let w = self.free_scratch.remove(k);
            self.free_scratch.push(w);
            return self.alloc_scratch();
        }
        let busy = std::mem::take(&mut self.free_scratch);
        let w = self.alloc_scratch();
        self.free_scratch = busy;
        w
    }

    #[doc = "Lanes holding `word` as an adder operand, and the subset that are fresh copies."]
    pub(crate) fn operand_lanes(
        &mut self,
        word: &[Bit],
        node_wire: &[Option<usize>],
        scratch: &[usize],
    ) -> Result<(Vec<usize>, Vec<usize>), String> {
        let mut own: Vec<Option<usize>> = Vec::with_capacity(word.len());
        for bit in word {
            let lane = match bit {
                Bit::Node { id, .. } if self.staged => node_wire[*id],
                _ => None,
            };
            own.push(lane.filter(|w| scratch.contains(w) && !own.contains(&Some(*w))));
        }
        let mut copies = Vec::new();
        let mut out = Vec::with_capacity(word.len());
        for (&bit, lane) in word.iter().zip(&own) {
            out.push(match *lane {
                Some(w) => w,
                None => {
                    let source = match bit {
                        Bit::Node { id, .. } => node_wire[id],
                        Bit::Const(_) => None,
                    };
                    let w = self.alloc_scratch_for(source.into_iter());
                    copies.push(w);
                    w
                }
            });
        }
        for ((&bit, lane), &w) in word.iter().zip(&own).zip(&out) {
            if lane.is_none() {
                self.xor_bit_into(bit, node_wire, w)?;
            }
        }
        for (bit, lane) in word.iter().zip(own) {
            if let (Bit::Node { inv: true, .. }, Some(w)) = (bit, lane) {
                self.emit_not(w)?;
            }
        }
        Ok((out, copies))
    }

    fn emit_maj(&mut self, a: usize, b: usize, c: usize) -> Result<(), String> {
        self.emit_cnot(a, b)?;
        self.emit_cnot(a, c)?;
        self.emit_toffoli(b, c, a)
    }

    fn emit_uma(&mut self, a: usize, b: usize, c: usize) -> Result<(), String> {
        self.emit_toffoli(b, c, a)?;
        self.emit_cnot(a, c)?;
        self.emit_cnot(c, b)
    }

    #[doc = "`b += a` through a rippled carry; `a` and the borrowed carry lane return to their input values."]
    pub(crate) fn emit_carry_add(&mut self, a: &[usize], b: &[usize]) -> Result<(), String> {
        let low = a.iter().take_while(|&&w| self.known[w] == Some(false));
        let low = low.count();
        let (a, b) = (&a[low..], &b[low..]);
        let Some(top) = a.len().checked_sub(1) else {
            return Ok(());
        };
        let saved: Vec<Option<bool>> = a.iter().map(|&w| self.known[w]).collect();
        if top == 0 {
            self.emit_cnot(a[0], b[0])?;
        } else if top == 1 {
            self.emit_cnot(a[1], b[1])?;
            self.emit_toffoli(a[0], b[0], b[1])?;
            self.emit_cnot(a[0], b[0])?;
        } else {
            let carry = self.alloc_scratch_for([a[0], b[0]].into_iter());
            let lanes: Vec<usize> = [carry].into_iter().chain(a[1..].iter().copied()).collect();
            self.emit_toffoli(a[0], b[0], carry)?;
            self.emit_toffoli(a[top - 1], b[top - 1], b[top])?;
            self.emit_cnot(a[top - 1], b[top - 1])?;
            for i in 1..top - 1 {
                self.emit_maj(a[i], b[i], lanes[i - 1])?;
            }
            self.emit_toffoli(b[top - 1], lanes[top - 2], b[top])?;
            self.emit_cnot(lanes[top - 2], b[top - 1])?;
            self.emit_cnot(a[top], b[top])?;
            for i in (1..top - 1).rev() {
                self.emit_uma(a[i], b[i], lanes[i - 1])?;
            }
            self.emit_toffoli(a[0], b[0], carry)?;
            self.free_scratch(carry);
            self.emit_cnot(a[0], b[0])?;
        }
        for (&w, k) in a.iter().zip(saved) {
            self.known[w] = k;
        }
        Ok(())
    }

    #[doc = "`b -= a` as the exact inverse on narrow tails and the complement of `!b + a` for fused chains."]
    pub(crate) fn emit_carry_sub(&mut self, a: &[usize], b: &[usize]) -> Result<(), String> {
        let low = a
            .iter()
            .take_while(|&&w| self.known[w] == Some(false))
            .count();
        let (a, b) = (&a[low..], &b[low..]);
        if a.len() == 2 {
            self.emit_cnot(a[0], b[0])?;
            self.emit_toffoli(a[0], b[0], b[1])?;
            return self.emit_cnot(a[1], b[1]);
        }
        let flip = |s: &mut Self| b.iter().try_for_each(|&w| s.emit_not(w));
        flip(self)?;
        self.emit_carry_add(a, b)?;
        flip(self)
    }

    #[doc = "In-place modular shift-add multiply `dst += a * b` or `dst -= a * b` (`mod 2^W`) with `O(W)` scratch."]
    pub(crate) fn emit_mul_inplace(
        &mut self,
        sub: bool,
        wa: &[usize],
        wb: &[usize],
        dst: &[usize],
    ) -> Result<(), String> {
        let w = dst.len();
        if w == 0 {
            return Ok(());
        }
        let active = |ws: &[usize]| ws.iter().filter(|&&b| self.known[b] != Some(false)).count();
        let (wa, wb) = if active(wa) < active(wb) {
            (wb, wa)
        } else {
            (wa, wb)
        };
        let mut pp = Vec::with_capacity(w);
        for k in (0..w).rev() {
            let len = w - k;
            if self.known[wb[k]] == Some(false) {
                continue;
            }
            if len == 1 {
                if self.known[wa[0]] == Some(false) {
                    continue;
                }
                if wb[k] == wa[0] {
                    self.emit_cnot(wa[0], dst[k])?;
                } else {
                    self.emit_toffoli(wb[k], wa[0], dst[k])?;
                }
                continue;
            }
            if wa[..len].iter().all(|&b| self.known[b] == Some(false)) {
                continue;
            }
            pp.clear();
            for i in 0..len {
                let s = self.alloc_scratch_for([wb[k], wa[i]].into_iter());
                pp.push(s);
                if self.known[wa[i]] == Some(false) {
                    continue;
                }
                if wb[k] == wa[i] {
                    self.emit_cnot(wa[i], s)?;
                } else {
                    self.emit_toffoli(wb[k], wa[i], s)?;
                }
            }
            if sub {
                self.emit_sub_inplace(&pp, &dst[k..])?;
            } else {
                self.emit_add_inplace(&pp, &dst[k..])?;
            }
            for i in (0..len).rev() {
                if self.known[wa[i]] == Some(false) {
                    continue;
                }
                if wb[k] == wa[i] {
                    self.emit_cnot(wa[i], pp[i])?;
                } else {
                    self.emit_toffoli(wb[k], wa[i], pp[i])?;
                }
            }
            for &s in pp.iter().rev() {
                self.free_scratch(s);
            }
        }
        Ok(())
    }
}

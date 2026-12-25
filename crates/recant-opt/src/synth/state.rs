use super::{Estimate, Step, cost_of};
use crate::gf2::{self, Affine, Mat32, compose32};

#[derive(Default)]
pub(super) struct State {
    words: usize,
    active_slots: Vec<usize>,
    active_bits: Vec<usize>,
    a: Vec<u64>,
    inv: Vec<u64>,
    cz: Vec<u64>,
    cz_nonzero: bool,
    v_words: Vec<u64>,
    w_buf: Vec<u64>,
    h_buf: Vec<u64>,
}

impl State {
    pub(super) fn reset(&mut self, map: &Affine) {
        let words = map.c.width().div_ceil(64);
        self.words = words;
        self.active_slots.clear();
        self.active_bits.clear();
        self.inv.clear();
        self.cz.clear();
        self.cz.resize(words, 0);
        self.cz_nonzero = false;
        self.v_words.clear();
        self.v_words.resize(words, 0);
    }

    fn refresh_v_words(&mut self) {
        let words = self.words;
        self.v_words.clear();
        self.v_words.resize(words, 0);
        if !self.cz_nonzero {
            return;
        }
        for (ci, &bit) in self.active_bits.iter().enumerate() {
            let off = ci * words;
            let mut parity = 0u32;
            for (&inv_w, &cz_w) in self.inv[off..off + words].iter().zip(&self.cz) {
                parity ^= (inv_w & cz_w).count_ones();
            }
            if parity & 1 == 1 {
                self.v_words[bit / 64] |= 1u64 << (bit % 64);
            }
        }
    }

    pub(super) fn load(&mut self, map: &Affine, changed: &[usize], done: &[bool]) {
        let n = map.c.width();
        let words = n.div_ceil(64);
        self.words = words;
        self.active_slots.clear();
        self.active_bits.clear();
        self.cz.clear();
        self.cz.resize(words, 0);
        self.cz_nonzero = false;
        for (&i, _) in changed.iter().zip(done).filter(|(_, d)| **d) {
            self.active_slots.push(i);
            for r in 0..32 {
                self.active_bits.push(32 * i + r);
            }
            let cw = map.c.word(i);
            if cw != 0 {
                self.cz_nonzero = true;
                let sh = 32 * (i % 2);
                self.cz[i / 2] |= u64::from(cw) << sh;
            }
        }
        let k = self.active_bits.len();
        self.a.clear();
        self.a.resize(k * words, 0);
        self.inv.clear();
        self.inv.resize(k * words, 0);
        for (ci, &bit) in self.active_bits.iter().enumerate() {
            let off = ci * words;
            self.a[off..off + words].copy_from_slice(map.m.rows[bit].as_words());
            self.inv[off + bit / 64] = 1u64 << (bit % 64);
        }
        for ci in 0..k {
            let col = self.active_bits[ci];
            let cw = col / 64;
            let cm = 1u64 << (col % 64);
            let pivot = (ci..k)
                .find(|&r| self.a[r * words + cw] & cm != 0)
                .expect("each step is invertible, so Z is");
            if pivot != ci {
                let p_off = pivot * words;
                let c_off = ci * words;
                for w in 0..words {
                    self.a.swap(c_off + w, p_off + w);
                    self.inv.swap(c_off + w, p_off + w);
                }
            }
            let c_off = ci * words;
            for r in 0..k {
                if r == ci {
                    continue;
                }
                let r_off = r * words;
                if self.a[r_off + cw] & cm != 0 {
                    for w in 0..words {
                        self.a[r_off + w] ^= self.a[c_off + w];
                        self.inv[r_off + w] ^= self.inv[c_off + w];
                    }
                }
            }
        }
        for (ci, &r) in self.active_bits.iter().enumerate() {
            let off = ci * words;
            self.a[off + r / 64] ^= 1u64 << (r % 64);
            for w in 0..words {
                self.inv[off + w] ^= self.a[off + w];
            }
        }
        self.refresh_v_words();
    }

    pub(super) fn add_slot(&mut self, map: &Affine, i: usize) {
        let words = self.words;
        let iw = i / 2;
        let ish = 32 * (i % 2);
        let imask = 0xffff_ffff_u64 << ish;

        let row0 = &map.m.rows[32 * i];
        let mut acc0 = row0.word(i);
        for (ai, &s_slot) in self.active_slots.iter().enumerate() {
            let mut rem = row0.word(s_slot);
            let base = ai * 32;
            while rem != 0 {
                let b = rem.trailing_zeros() as usize;
                rem &= rem - 1;
                acc0 ^= (self.inv[(base + b) * words + iw] >> ish) as u32;
            }
        }
        debug_assert_eq!(acc0.count_ones(), 1);
        let rot = (32 - acc0.trailing_zeros()) & 31;

        self.w_buf.clear();
        self.w_buf.resize(32 * words, 0);
        for r in 0..32 {
            let row = &map.m.rows[32 * i + r];
            let src = row.as_words();
            let dst = &mut self.w_buf[r * words..(r + 1) * words];
            dst.copy_from_slice(src);
            for &s_slot in &self.active_slots {
                let sh = 32 * (s_slot % 2);
                dst[s_slot / 2] &= !(0xffff_ffff_u64 << sh);
            }
            for (ai, &s_slot) in self.active_slots.iter().enumerate() {
                let mut rem = row.word(s_slot);
                let base = ai * 32;
                while rem != 0 {
                    let b = rem.trailing_zeros() as usize;
                    rem &= rem - 1;
                    let inv_row = &self.inv[(base + b) * words..(base + b + 1) * words];
                    for (d, &s) in dst.iter_mut().zip(inv_row) {
                        *d ^= s;
                    }
                }
            }
        }

        self.h_buf.clear();
        self.h_buf.resize(32 * words, 0);
        for c in 0..32 {
            let r = (c + rot as usize) & 31;
            let src = &self.w_buf[r * words..(r + 1) * words];
            let dst = &mut self.h_buf[c * words..(c + 1) * words];
            dst.copy_from_slice(src);
            dst[iw] = (dst[iw] & !imask) | (1u64 << (ish + r));
        }

        let old_k = self.active_bits.len();
        for ci in 0..old_k {
            let off = ci * words;
            let mut rem = (self.inv[off + iw] >> ish) as u32;
            if rem == 0 {
                continue;
            }
            self.inv[off + iw] &= !imask;
            while rem != 0 {
                let c = rem.trailing_zeros() as usize;
                rem &= rem - 1;
                let h_row = &self.h_buf[c * words..(c + 1) * words];
                for (d, &s) in self.inv[off..off + words].iter_mut().zip(h_row) {
                    *d ^= s;
                }
            }
        }

        self.inv.extend_from_slice(&self.h_buf);
        self.active_slots.push(i);
        for c in 0..32 {
            self.active_bits.push(32 * i + c);
        }

        let cw = map.c.word(i);
        if cw != 0 {
            self.cz_nonzero = true;
            self.cz[iw] |= u64::from(cw) << ish;
        }
        self.refresh_v_words();
    }

    pub(super) fn write(&mut self, map: &Affine, i: usize, est: Estimate) -> Option<Vec<Step>> {
        let words = self.words;
        let m = map.c.width() / 32;
        let iw = i / 2;
        let ish = 32 * (i % 2);
        let row0 = &map.m.rows[32 * i];
        let mut acc0 = row0.word(i);
        for (ai, &s_slot) in self.active_slots.iter().enumerate() {
            let mut rem = row0.word(s_slot);
            let base = ai * 32;
            while rem != 0 {
                let b = rem.trailing_zeros() as usize;
                rem &= rem - 1;
                acc0 ^= (self.inv[(base + b) * words + iw] >> ish) as u32;
            }
        }
        if acc0.count_ones() != 1 {
            return None;
        }
        let rot = (32 - acc0.trailing_zeros()) & 31;
        for r in 1..32 {
            let row = &map.m.rows[32 * i + r];
            let mut acc = row.word(i);
            for (ai, &s_slot) in self.active_slots.iter().enumerate() {
                let mut rem = row.word(s_slot);
                let base = ai * 32;
                while rem != 0 {
                    let b = rem.trailing_zeros() as usize;
                    rem &= rem - 1;
                    acc ^= (self.inv[(base + b) * words + iw] >> ish) as u32;
                }
            }
            if acc != 1u32 << ((r as u32 + 32 - rot) & 31) {
                return None;
            }
        }
        self.w_buf.clear();
        self.w_buf.resize(32 * words, 0);
        let mut k = map.c.word(i);
        for r in 0..32 {
            let row = &map.m.rows[32 * i + r];
            let src = row.as_words();
            let dst = &mut self.w_buf[r * words..(r + 1) * words];
            dst.copy_from_slice(src);
            let mut parity = 0u32;
            for (&s_w, &v_w) in src.iter().zip(&self.v_words) {
                parity ^= (s_w & v_w).count_ones();
            }
            k ^= (parity & 1) << r;
            for &s_slot in &self.active_slots {
                let sh = 32 * (s_slot % 2);
                dst[s_slot / 2] &= !(0xffff_ffff_u64 << sh);
            }
            for (ai, &s_slot) in self.active_slots.iter().enumerate() {
                let mut rem = row.word(s_slot);
                let base = ai * 32;
                while rem != 0 {
                    let b = rem.trailing_zeros() as usize;
                    rem &= rem - 1;
                    let inv_row = &self.inv[(base + b) * words..(base + b + 1) * words];
                    for (d, &s) in dst.iter_mut().zip(inv_row) {
                        *d ^= s;
                    }
                }
            }
        }
        let mut q: Vec<(usize, Mat32)> = Vec::new();
        for j in 0..m {
            if j == i {
                continue;
            }
            let jw = j / 2;
            let jsh = 32 * (j % 2);
            let mut t = [0u32; 32];
            let mut any = 0u32;
            for (r, tr) in t.iter_mut().enumerate() {
                let v = (self.w_buf[r * words + jw] >> jsh) as u32;
                *tr = v;
                any |= v;
            }
            if any != 0 {
                q.push((j, t));
            }
        }
        let xor = |terms: Vec<(usize, Mat32)>, k: u32| Step::Xor { slot: i, terms, k };
        if rot == 0 {
            return Some(vec![xor(q, k)]);
        }
        let turn = Step::Rot { slot: i, k: rot };
        if q.is_empty() && k == 0 {
            return Some(vec![turn]);
        }
        let back = gf2::rotl32(32 - rot);
        let undone: Vec<(usize, Mat32)> =
            q.iter().map(|(j, t)| (*j, compose32(&back, t))).collect();
        let first = vec![turn.clone(), xor(q, k)];
        let after = vec![xor(undone, k.rotate_right(rot)), turn];
        Some(match cost_of(&after, est) < cost_of(&first, est) {
            true => after,
            false => first,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cost;
    use crate::gf2::{Bits, Mat};

    fn build_twelve_slot_map(order: &[usize; 12]) -> Affine {
        let slots = order.len();
        let n = 32 * slots;
        let mut m = Mat::identity(n);
        let mut c = Bits::zero(n);
        for (step, &s) in order.iter().enumerate() {
            let rot = (step * 3 + 1) % 32;
            let old_rows: Vec<Bits> = (0..32).map(|r| m.rows[32 * s + r].clone()).collect();
            let old_k = c.word(s);
            let mut new_rows: Vec<Bits> = (0..32)
                .map(|r| old_rows[(r + 32 - rot) % 32].clone())
                .collect();
            let mut new_k =
                old_k.rotate_left(rot as u32) ^ 0x1357_2468u32.wrapping_add(step as u32);
            if step > 0 {
                let prev = order[step - 1];
                for (dst, src) in new_rows[1..32]
                    .iter_mut()
                    .zip(&m.rows[32 * prev..32 * prev + 31])
                {
                    dst.xor(src);
                }
                new_k ^= c.word(prev) << 1;
            }
            if step + 1 < slots {
                let next = order[step + 1];
                for (dst, src) in new_rows[0..31]
                    .iter_mut()
                    .zip(&m.rows[32 * next + 1..32 * next + 32])
                {
                    dst.xor(src);
                }
                new_k ^= c.word(next) >> 1;
            }
            for (r, row) in new_rows.into_iter().enumerate() {
                m.rows[32 * s + r] = row;
            }
            c.set_word(s, new_k);
        }
        Affine { m, c }
    }

    #[test]
    fn incremental_add_slot_matches_full_load_on_twelve_slot_rotated_map() {
        let order = [5, 0, 11, 2, 8, 1, 9, 4, 7, 3, 10, 6];
        let map = build_twelve_slot_map(&order);
        let changed: Vec<usize> = (0..12).collect();
        let mut done = vec![false; 12];
        let mut inc = State::default();
        let mut full = State::default();
        inc.reset(&map);
        full.load(&map, &changed, &done);
        let est: Estimate = &cost::estimate;

        for &s in &order {
            assert_eq!(inc.v_words, full.v_words);
            for (j, &is_done) in done.iter().enumerate() {
                if !is_done {
                    assert_eq!(inc.write(&map, j, est), full.write(&map, j, est));
                }
            }
            done[s] = true;
            inc.add_slot(&map, s);
            full.load(&map, &changed, &done);
        }
        assert_eq!(inc.v_words, full.v_words);
        let steps = crate::synth::by_slots(&map, 12, est).expect("greedy synthesis");
        let inputs: Vec<recant_mir::ir::Value> = (0..12).map(recant_mir::ir::Value).collect();
        let mut next = 12u32;
        let (code, ends) = crate::emit::instrs(&steps, &inputs, &mut || {
            let v = recant_mir::ir::Value(next);
            next += 1;
            v
        });
        let got = crate::region::meaning_under(&code, &inputs, &ends, &[0; 12]).expect("meaning");
        assert_eq!(got, map);
    }
}

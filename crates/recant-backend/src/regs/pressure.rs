use super::weight::Visit;
use super::{LAST_FREE, MAX_RESIDENT, MAX_SPILL_POOL, POOL};
use crate::select::{Mode, Sel};
use crate::spill::V;
use recant_mir::ir::{Expr, Instr, UpdateOp, Value};

pub(super) const WIDEST: usize = MAX_RESIDENT - (MAX_SPILL_POOL - POOL) as usize;
pub(super) const K_COUNT: usize = MAX_RESIDENT - WIDEST + 1;

const MOVE: u64 = 2;

#[derive(Clone, Copy, Debug)]
struct Temps {
    keep: u32,
    uncompute: u32,
}

impl Temps {
    #[inline(always)]
    fn with(self, pool: usize) -> usize {
        if self.keep as usize <= pool.saturating_sub(2) {
            self.keep as usize
        } else {
            self.uncompute as usize
        }
    }
}

#[derive(Clone, Debug)]
enum SmallTouched {
    Inline([u32; 4], u8),
    Heap(Box<[u32]>),
}

impl SmallTouched {
    fn from_slice(src: &[usize]) -> Self {
        if src.len() <= 4 {
            let mut arr = [0u32; 4];
            for (dst, &v) in arr.iter_mut().zip(src) {
                *dst = v as u32;
            }
            SmallTouched::Inline(arr, src.len() as u8)
        } else {
            SmallTouched::Heap(src.iter().map(|&v| v as u32).collect())
        }
    }

    #[inline(always)]
    fn as_slice(&self) -> &[u32] {
        match self {
            SmallTouched::Inline(arr, len) => &arr[..usize::from(*len)],
            SmallTouched::Heap(boxed) => boxed,
        }
    }
}

fn peak_of(code: &[crate::op::Op<V>]) -> u32 {
    let mut max = 0u32;
    for o in code {
        for &v in o.regs_small().iter() {
            if let V::Temp(j) = v {
                max = max.max(j + 1);
            }
        }
    }
    max
}

fn peak(sel: impl Fn(&mut Sel)) -> Temps {
    let reg = |v: Value| V::Var(v.0 as usize);
    let mut s = Sel::new(&reg, Mode::Keep);
    sel(&mut s);
    let with_temp_calls = s.with_temp_calls;
    let (keep, kept_len) = s.keep_peak_and_len();
    if with_temp_calls == 0 || keep <= 1 {
        return Temps {
            keep,
            uncompute: keep,
        };
    }
    let most = kept_len.saturating_mul(4).max(64);
    let mut s = Sel::new(&reg, Mode::Uncompute { cap: keep }).with_max_ops(most);
    sel(&mut s);
    let uncompute = s.finish().map_or(keep, |c| peak_of(&c));
    Temps { keep, uncompute }
}

fn temps(i: &Instr) -> Temps {
    let d = V::Var(0);
    match i {
        Instr::Update { op, e, .. } => match e {
            Expr::Val(_) => match op {
                UpdateOp::Add | UpdateOp::Sub | UpdateOp::Xor => Temps {
                    keep: 0,
                    uncompute: 0,
                },
                UpdateOp::Rotl | UpdateOp::Rotr => Temps {
                    keep: 1,
                    uncompute: 1,
                },
            },
            Expr::Lit(k) => match op {
                UpdateOp::Xor | UpdateOp::Rotl | UpdateOp::Rotr => Temps {
                    keep: 0,
                    uncompute: 0,
                },
                UpdateOp::Add | UpdateOp::Sub => {
                    let v = if *op == UpdateOp::Sub {
                        k.wrapping_neg()
                    } else {
                        *k
                    };
                    let t = u32::from(!(-32767..=32767).contains(&(v as i32)));
                    Temps {
                        keep: t,
                        uncompute: t,
                    }
                }
            },
            _ => peak(|s| s.update(*op, d, e)),
        },
        Instr::Mem { op, addr, .. } => match addr {
            Expr::Val(_) => Temps {
                keep: 0,
                uncompute: 0,
            },
            _ => peak(|s| s.mem(*op, d, addr, None)),
        },
        Instr::Swap { .. } | Instr::Call { .. } | Instr::Flag { .. } => Temps {
            keep: 0,
            uncompute: 0,
        },
    }
}

fn cond_temps(e: &Expr) -> Temps {
    match e {
        Expr::Lit(_) | Expr::Val(_) => Temps {
            keep: 0,
            uncompute: 0,
        },
        _ => peak(|s| s.xor_into(V::Cond, e)),
    }
}

#[derive(Clone, Debug)]
pub(super) struct Piece {
    w: u64,
    touched: SmallTouched,
    temps: Temps,
}

pub(super) fn push_visit(out: &mut Vec<Vec<Piece>>, cur: &mut Vec<Piece>, v: Visit<'_>) {
    let (piece, straight) = match v {
        Visit::Cond { w, touched, cond } => (
            Piece {
                w: w.saturating_mul(2),
                touched: SmallTouched::from_slice(touched),
                temps: cond_temps(cond),
            },
            false,
        ),
        Visit::Stmt {
            w,
            touched,
            instr,
            straight,
        } => (
            Piece {
                w,
                touched: SmallTouched::from_slice(touched),
                temps: temps(instr),
            },
            straight,
        ),
        Visit::End => {
            if !cur.is_empty() {
                out.push(std::mem::take(cur));
            }
            return;
        }
    };
    if straight {
        cur.push(piece);
    } else {
        if !cur.is_empty() {
            out.push(std::mem::take(cur));
        }
        out.push(vec![piece]);
    }
}

pub(super) struct MoveScratch {
    last_seen: Vec<u32>,
    next_pos: Vec<u32>,
    resident: Vec<bool>,
    frame_overflow: Vec<(u32, u32)>,
    held: Vec<(u32, u32)>,
}

impl MoveScratch {
    pub(super) fn new(nvars: usize) -> Self {
        Self {
            last_seen: vec![u32::MAX; nvars],
            next_pos: Vec::new(),
            resident: vec![false; nvars],
            frame_overflow: Vec::new(),
            held: Vec::with_capacity(16),
        }
    }

    fn fill_next_pos(&mut self, s: &[Piece]) {
        let total: usize = s.iter().map(|p| p.touched.as_slice().len()).sum();
        self.next_pos.resize(total, u32::MAX);
        let mut cursor = total;
        for (k, p) in s.iter().enumerate().rev() {
            let ts = p.touched.as_slice();
            cursor -= ts.len();
            let ku = k as u32;
            for (j, &v) in ts.iter().enumerate() {
                let vi = v as usize;
                self.next_pos[cursor + j] = self.last_seen[vi];
                self.last_seen[vi] = ku;
            }
        }
        for p in s {
            for &v in p.touched.as_slice() {
                self.last_seen[v as usize] = u32::MAX;
            }
        }
    }
}

fn sim_stretch(
    s: &[Piece],
    next_pos: &[u32],
    pool: usize,
    resident: &[bool],
    frame_overflow: &mut Vec<(u32, u32)>,
    held: &mut Vec<(u32, u32)>,
) -> u64 {
    held.clear();
    let mut frame_buf = [(0u32, 0u32); 16];
    let mut moves = 0u64;
    let mut off = 0usize;
    for p in s {
        let ts = p.touched.as_slice();
        let nexts = &next_pos[off..off + ts.len()];
        off += ts.len();
        let mut frame_len = 0usize;
        let use_overflow = ts.len() > 16;
        if use_overflow {
            frame_overflow.clear();
            for (&v, &nx) in ts.iter().zip(nexts) {
                if !resident[v as usize] {
                    frame_overflow.push((v, nx));
                }
            }
            frame_len = frame_overflow.len();
        } else {
            for (&v, &nx) in ts.iter().zip(nexts) {
                if !resident[v as usize] {
                    frame_buf[frame_len] = (v, nx);
                    frame_len += 1;
                }
            }
        }
        let frame: &[(u32, u32)] = if use_overflow {
            frame_overflow.as_slice()
        } else {
            &frame_buf[..frame_len]
        };
        let temps = p.temps.with(pool);
        let over = (frame_len + temps).saturating_sub(pool) as u64;
        if frame_len == 0 && held.is_empty() {
            if over != 0 {
                moves = moves.saturating_add(p.w.saturating_mul(over * 2 * MOVE));
            }
            continue;
        }
        let room = pool.saturating_sub(temps).max(frame_len);
        let mut cost = over * 2 * MOVE;
        for &(i, nx) in frame {
            if let Some(slot) = held.iter_mut().find(|(h, _)| *h == i) {
                slot.1 = nx;
                continue;
            }
            cost += 2 * MOVE;
            while held.len() >= room {
                let mut best_pos = 0usize;
                let mut best_far = 0u32;
                let mut found = false;
                for (pos, &(h, far)) in held.iter().enumerate() {
                    if frame.iter().any(|&(f, _)| f == h) {
                        continue;
                    }
                    if !found || far >= best_far {
                        best_pos = pos;
                        best_far = far;
                        found = true;
                    }
                }
                debug_assert!(found);
                held.swap_remove(best_pos);
            }
            held.push((i, nx));
        }
        held.retain(|&(_, nx)| nx != u32::MAX);
        moves = moves.saturating_add(p.w.saturating_mul(cost));
    }
    moves
}

pub(super) fn eval_stretches_by_k(
    stretches: &[Vec<Piece>],
    ranked_top: &[usize; MAX_RESIDENT],
    scratch: &mut MoveScratch,
) -> [u64; K_COUNT] {
    if stretches.is_empty() {
        return [0u64; K_COUNT];
    }
    let mut out = [0u64; K_COUNT];
    for &v in &ranked_top[..WIDEST] {
        scratch.resident[v] = true;
    }
    for st in stretches {
        if let [p] = st.as_slice() {
            let ts = p.touched.as_slice();
            let mut frame_len = ts
                .iter()
                .filter(|&&v| !scratch.resident[v as usize])
                .count();
            for (ki, slot) in out.iter_mut().enumerate() {
                let k = WIDEST + ki;
                if ki > 0 {
                    let added = ranked_top[k - 1] as u32;
                    if ts.contains(&added) {
                        frame_len -= 1;
                    }
                }
                let pool = (LAST_FREE as usize - 1) - (k + 1);
                let temps = p.temps.with(pool);
                let over = (frame_len + temps).saturating_sub(pool) as u64;
                let cost = (over + frame_len as u64) * 2 * MOVE;
                *slot = slot.saturating_add(p.w.saturating_mul(cost));
            }
            continue;
        }
        scratch.fill_next_pos(st);
        for (ki, slot) in out.iter_mut().enumerate() {
            let k = WIDEST + ki;
            if ki > 0 {
                scratch.resident[ranked_top[k - 1]] = true;
            }
            let pool = (LAST_FREE as usize - 1) - (k + 1);
            let m = sim_stretch(
                st,
                &scratch.next_pos,
                pool,
                &scratch.resident,
                &mut scratch.frame_overflow,
                &mut scratch.held,
            );
            *slot = slot.saturating_add(m);
        }
        for &v in &ranked_top[WIDEST..MAX_RESIDENT] {
            scratch.resident[v] = false;
        }
    }
    for &v in &ranked_top[..WIDEST] {
        scratch.resident[v] = false;
    }
    out
}

pub(super) fn resident_count_from(
    nvars: usize,
    s: &[Vec<Piece>],
    ranked: &[usize],
    forced: usize,
) -> usize {
    let lo = forced.clamp(WIDEST, MAX_RESIDENT);
    let mut ranked_top = [0usize; MAX_RESIDENT];
    let take = ranked.len().min(MAX_RESIDENT);
    ranked_top[..take].copy_from_slice(&ranked[..take]);
    let mut scratch = MoveScratch::new(nvars);
    let totals = eval_stretches_by_k(s, &ranked_top, &mut scratch);
    let mut best = (u64::MAX, MAX_RESIDENT);
    for k in lo..=MAX_RESIDENT {
        let moves = totals[k - WIDEST];
        if moves <= best.0 {
            best = (moves, k);
        }
    }
    best.1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sim_stretch_handles_more_than_16_spilled_vars_in_one_stmt() {
        let nvars = 45usize;
        let ranked_top: [usize; MAX_RESIDENT] = std::array::from_fn(|i| i);
        let spilled_a: Vec<usize> = (MAX_RESIDENT..MAX_RESIDENT + 20).collect();
        let spilled_b: Vec<usize> = (MAX_RESIDENT..MAX_RESIDENT + 18).collect();
        let stretch = vec![
            Piece {
                w: 3,
                touched: SmallTouched::from_slice(&spilled_a),
                temps: Temps {
                    keep: 2,
                    uncompute: 2,
                },
            },
            Piece {
                w: 5,
                touched: SmallTouched::from_slice(&spilled_b),
                temps: Temps {
                    keep: 1,
                    uncompute: 1,
                },
            },
        ];
        let mut scratch = MoveScratch::new(nvars);
        let totals = eval_stretches_by_k(&[stretch], &ranked_top, &mut scratch);
        assert!(totals.iter().all(|&m| m > 0));
        assert!(scratch.held.capacity() >= 20);
    }
}

//! Per-variable constant and clean-zero state along the mapper's walk
//! (slice 7): proves `local`/`delocal` zero checks (`if 1 then skip else
//! skip fi x == 0` and its inverse) and counted-loop entry assertions
//! (`from i == lo ...`).

use super::clean::{self, Step};
use super::mem;
use super::region::Item;
use recant_mir::ir::{BinOp, Expr, MemOp, UpdateOp};

/// Match `v == k` or `k == v` on cells (`cell = var + 1`), returning `(var, k)`.
pub(super) fn eq_const(e: &Expr) -> Option<(usize, u32)> {
    let Expr::Bin(BinOp::Eq, a, b) = e else {
        return None;
    };
    let cell = |x: &Expr| match x {
        Expr::Val(v) => (v.0 as usize).checked_sub(1),
        _ => None,
    };
    match (a.as_ref(), b.as_ref()) {
        (x, Expr::Lit(k)) | (Expr::Lit(k), x) => Some((cell(x)?, *k)),
        _ => None,
    }
}

/// Does an `if` arm contain no instructions or nested control (only `Link`s)?
pub(super) fn is_skip(items: &[Item]) -> bool {
    items.iter().all(|i| matches!(i, Item::Link { .. }))
}

/// Per-scope write masks: all writes and writes made by callees.
pub(super) struct Writes {
    pub(super) all: Vec<bool>,
    pub(super) calls: Vec<bool>,
}

impl Writes {
    pub(super) fn new(vars: usize) -> Writes {
        Writes {
            all: vec![false; vars],
            calls: vec![false; vars],
        }
    }

    pub(super) fn merge(&mut self, other: &Writes) {
        for (a, &b) in self.all.iter_mut().zip(&other.all) {
            *a |= b;
        }
        for (a, &b) in self.calls.iter_mut().zip(&other.calls) {
            *a |= b;
        }
    }
}

/// Per-variable constant and clean-zero state along the current walk path.
#[derive(Clone, Debug)]
pub(super) struct State {
    /// Statically proved constant value of each store variable (`0..vars`).
    pub(super) known: Vec<Option<u32>>,
    /// Index in the current `steps` slice where each variable was last proved
    /// equal to 0 (`None` if not proved 0 in this scope).
    zero_at: Vec<Option<usize>>,
    /// Whether promoted data memory is active (`msize > 0`), enabling Slice 9
    /// no-op stripping in `clean::kept`, `clean::rmw_zero`, and `<` range proofs.
    mem: bool,
}

impl State {
    /// Entry state of `main`: variables not in `recv` start at 0.
    pub(super) fn entry(vars: usize, recv: &[usize], mem: bool) -> State {
        let known: Vec<Option<u32>> = (0..vars)
            .map(|v| (recv.binary_search(&v).is_err()).then_some(0))
            .collect();
        State::from_known(known, mem)
    }

    /// Fresh scope state (e.g. a callee, an `if` arm, or a loop body) with
    /// `steps` starting at index 0.
    pub(super) fn from_known(known: Vec<Option<u32>>, mem: bool) -> State {
        let zero_at = known.iter().map(|&k| (k == Some(0)).then_some(0)).collect();
        State {
            known,
            zero_at,
            mem,
        }
    }

    /// Evaluate cell-indexed `e` under `self.known`.
    pub(super) fn eval(&self, e: &Expr) -> Option<u32> {
        recant_mir::eval::eval(e, &|v| {
            let idx = (v.0 as usize).checked_sub(1)?;
            self.known.get(idx).copied().flatten()
        })
    }

    /// Prove that store variable `v` holds 0 at the end of `steps`, using
    /// constant tracking or a mirrored `clean::kept` slice from `zero_at[v]`.
    ///
    /// The proof is exact: the loop-invariant pass of `loops.rs` calls it
    /// without refusing on failure, so its outcome sets record widths of
    /// programs that already map, which must not change at `msize == 0`
    /// (issue #886).
    pub(super) fn prove_zero(&mut self, v: usize, steps: &[Step]) -> bool {
        self.prove_zero_with(v, steps, false)
    }

    /// Prove that `v` holds 0 where a failed proof refuses the program
    /// (`Assert`): a `local`/`delocal` zero check or a counted-loop entry
    /// assertion. At `msize == 0` (slice 11) the slice drops its trailing
    /// identity updates of `v` itself (`clean::trim_identity`), so the
    /// `x ^= 0` of `delocal x = 0` does not hide a clean zero-started
    /// `local x = 0`; every other step is still mirrored exactly. Only a
    /// program refused before can map differently.
    fn prove_zero_checked(&mut self, v: usize, steps: &[Step]) -> bool {
        self.prove_zero_with(v, steps, !self.mem)
    }

    /// [`State::prove_zero`], dropping the trailing identity updates of `v`
    /// from the mirrored slice when `trim` is set.
    fn prove_zero_with(&mut self, v: usize, steps: &[Step], trim: bool) -> bool {
        if self.known[v] == Some(0) {
            self.zero_at[v] = Some(steps.len());
            return true;
        }
        let Some(s0) = self.zero_at[v] else {
            return false;
        };
        let all = &steps[s0..];
        let window = if trim {
            clean::trim_identity(all, v + 1)
        } else {
            all
        };
        if !(clean::kept(window, self.known.len(), self.mem)[v]
            || (self.mem && clean::rmw_zero(window, v, self.known.len())))
        {
            return false;
        }
        self.known[v] = Some(0);
        self.zero_at[v] = Some(steps.len());
        true
    }

    /// Check whether `v` is proved equal to `want` at the end of `steps`.
    pub(super) fn prove_const(&mut self, v: usize, want: u32, steps: &[Step]) -> bool {
        if want == 0 {
            self.prove_zero_checked(v, steps)
        } else {
            self.known[v] == Some(want)
        }
    }

    /// Update constant state after `v op= e` (`next_len` is `steps.len()` after
    /// the step is pushed).
    pub(super) fn step_update(&mut self, v: usize, op: UpdateOp, e: &Expr, next_len: usize) {
        if self.known[v] == Some(0) {
            self.zero_at[v] = Some(next_len - 1);
        }
        let new = self.known[v]
            .zip(self.eval(e))
            .map(|(h, k)| recant_mir::eval::apply(op, h, k));
        self.known[v] = new;
        if new == Some(0) {
            self.zero_at[v] = Some(next_len);
        }
    }

    /// Update constant state after `swap(a, b)`.
    pub(super) fn step_swap(&mut self, a: usize, b: usize, next_len: usize) {
        for v in [a, b] {
            if self.known[v] == Some(0) {
                self.zero_at[v] = Some(next_len - 1);
            }
        }
        self.known.swap(a, b);
        for v in [a, b] {
            if self.known[v] == Some(0) {
                self.zero_at[v] = Some(next_len);
            }
        }
    }

    /// Update constant state after a bounded runtime-indexed memory access
    /// `v <=> m[addr]` or `v ^= m[addr]` over `lo..=hi`.
    pub(super) fn step_mem_dyn(
        &mut self,
        v: usize,
        op: MemOp,
        vars: usize,
        lo: u32,
        hi: u32,
        next_len: usize,
    ) {
        if self.known[v] == Some(0) {
            self.zero_at[v] = Some(next_len - 1);
        }
        self.known[v] = None;
        if op == MemOp::Exch {
            for k in lo..=hi {
                let m = vars + k as usize;
                if self.known[m] == Some(0) {
                    self.zero_at[m] = Some(next_len - 1);
                }
                self.known[m] = None;
            }
        }
    }

    /// Join constant states from two `if` arms after `Step::If` is pushed.
    pub(super) fn join_arms(&mut self, t: &State, f: &State, next_len: usize) {
        for v in 0..self.known.len() {
            if self.known[v] == Some(0) {
                self.zero_at[v] = Some(next_len - 1);
            }
            self.known[v] = if t.known[v] == f.known[v] {
                t.known[v]
            } else {
                None
            };
            if self.known[v] == Some(0) {
                self.zero_at[v] = Some(next_len);
            }
        }
    }

    /// Replace `known` after a literal `if` arm, loop, or callee, refreshing
    /// `zero_at` for variables proved 0 before or after the step.
    pub(super) fn set_known(&mut self, known: Vec<Option<u32>>, next_len: usize) {
        for v in 0..self.known.len() {
            if self.known[v] == Some(0) {
                self.zero_at[v] = Some(next_len - 1);
            }
        }
        self.known = known;
        for v in 0..self.known.len() {
            if self.known[v] == Some(0) {
                self.zero_at[v] = Some(next_len);
            }
        }
    }

    /// Check if an empty-arm `if` is a proved assertion-only check:
    /// forward `if k then skip else skip fi e` (`k != 0`, `e` proved non-zero)
    /// or its inverse `if e then skip else skip fi k` (`k != 0`, `e` proved
    /// non-zero), as generated by `local`/`delocal` and `for`.
    pub(super) fn check_zero_assert(
        &mut self,
        c: &Expr,
        assert: &Expr,
        empty: bool,
        steps: &[Step],
    ) -> bool {
        if !empty {
            return false;
        }
        let target = match (c, assert) {
            (Expr::Lit(k), e) if *k != 0 => e,
            (e, Expr::Lit(k)) if *k != 0 => e,
            _ => return false,
        };
        if let Some((v, 0)) = eq_const(target) {
            self.prove_zero_checked(v, steps);
        }
        if self.eval(target).is_some_and(|w| w != 0) {
            return true;
        }
        if self.mem
            && let Expr::Bin(BinOp::Lt, lhs, rhs) = target
        {
            let (_, hi_l) = mem::expr_range(lhs, &self.known);
            let (lo_r, _) = mem::expr_range(rhs, &self.known);
            if hi_l < lo_r {
                return true;
            }
        }
        false
    }
}

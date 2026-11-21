//! Straight-line updates in place in the structural lift check
//! ([`crate::lift_struct`], #258): outside loops, an instruction may be
//! emitted as an update `x op= e` of the variable `x` that holds one of its
//! operands `u`, in place of a write into a fresh ancilla. Trusted code,
//! with the rest of the check.
//!
//! **What is checked.** The instruction's rule has the in-place form
//! (`op=`, `u`, `e`) in [`steps`] (written here apart from the lifter's
//! table): `add` (either operand), `xor` (either), `sub` (the first),
//! `fshl`/`fshr(u, u, n)` as `rotl=`/`rotr=`; it is 32 bits wide, or `xor`
//! at a width below 32 (#682: bitwise XOR has no carry across the width
//! boundary, and `update_lemma` checks both exactness and `< 2^w`); `u` is
//! read as `x` now (`St::read`: refused when `x` was updated since it held
//! `u`); the statement is exactly `x op= e'` with `e'` the read of `e`,
//! and `e'` does not read `x`; the lifter's variable for the value is `x`.
//! The instance's lemma is [`lift_rules::update_lemma`]: R-MIR's update
//! word of `x op= e'` (`rmir_word::update`, from R-MIR's `apply`) is the
//! zero extension of the LLVM reading's bits, proved once per instance
//! query. After it `x` holds the value (`Path::cur`), so a later read of
//! `u` from `x` is refused: a live predecessor can never be overwritten.
//!
//! **Why `C; out ^= r; inv(C)` stays correct.** `C` may now change inputs
//! and ancillas in place, but never `out` (checked), and `inv(C)` undoes
//! `C` whatever it writes (core's inverse theorem), so the run still ends
//! with the inputs back and every ancilla 0. A branch's arms may update
//! variables in place; its condition's variables must hold the same value
//! after each arm (so `fi c` holds), and a variable the two arms leave
//! holding different values holds no readable value after the join
//! ([`merged`]).

use crate::lift_rules::{self, Matched, Step};
use crate::lift_struct_path::{Loc, Path, St};
use crate::llvm_ir::{Arg as LArg, Ins};
use recant_lift::ops;
use recant_syntax::ast::{Expr, Stmt, StmtKind, UpdateOp};
use std::collections::HashMap;

/// The value of no LLVM instruction: what a variable holds after a join
/// whose arms left it holding different values.
const MIXED: &str = "#mixed";

/// The reversible in-place forms of `m`'s rule, each a bijection of the
/// updated word for every fixed operand (the loop check, `lift_loop`, adds
/// its guarded shift).
pub fn steps(m: &Matched) -> Vec<Step> {
    let a = |k: usize| &m.args[k].0;
    let step = |op, u, e| Step { op, u, e };
    match m.rule.name {
        "add" => vec![step(UpdateOp::Add, 0, 1), step(UpdateOp::Add, 1, 0)],
        "xor" => vec![step(UpdateOp::Xor, 0, 1), step(UpdateOp::Xor, 1, 0)],
        "sub" => vec![step(UpdateOp::Sub, 0, 1)],
        "fshl" if m.args.len() == 3 && a(0) == a(1) => vec![step(UpdateOp::Rotl, 0, 2)],
        "fshr" if m.args.len() == 3 && a(0) == a(1) => vec![step(UpdateOp::Rotr, 0, 2)],
        _ => Vec::new(),
    }
}

impl St<'_> {
    /// Instruction `ins` (value `name`, matched as `m`) against statement
    /// `s` as a straight-line update in place: `true` when it is one (its
    /// lemma kept, the path updated), `false` when `s` is no such update.
    pub(crate) fn straight(
        &mut self,
        p: &mut Path,
        (ins, name, m): (&Ins, &str, &Matched),
        s: Option<&Stmt>,
    ) -> Result<bool, String> {
        let Some(StmtKind::Update { op, x, e }) = s.map(|s| &s.kind) else {
            return Ok(false);
        };
        let x = &x.text;
        let narrow_xor = ins.width < 32 && m.rule.name == "xor";
        if (ins.width != 32 && !narrow_xor) || self.l.values.get(name) != Some(x) {
            return Ok(false);
        }
        for t in steps(m) {
            let LArg::Local(u) = &m.args[t.u].0 else {
                continue;
            };
            if t.op != *op || p.env.get(u) != Some(&Loc::Var(x.clone())) {
                continue;
            }
            // `u` is still `x`'s value (else this read refuses)
            if self.read(p, &m.args[t.u].0)? != ops::var(x) {
                continue;
            }
            if *e != self.read(p, &m.args[t.e].0)? || ops::reads(e, x) {
                continue;
            }
            let c = lift_rules::update_lemma(ins, m, t).map_err(|e| format!("`%{name}`: {e}"))?;
            self.lemmas.entry(c.query.clone()).or_insert(c);
            self.instances += 1;
            p.cur.insert(x.clone(), name.to_string());
            p.held.insert(x.clone(), name.to_string());
            p.env.insert(name.to_string(), Loc::Var(x.clone()));
            return Ok(true);
        }
        Ok(false)
    }
}

/// The variables' values after a branch, from `before` and the paths at
/// the arms' ends that reach the join: a variable's value where each arm
/// leaves the same, else [`MIXED`]. Refused when an arm changes a variable
/// the condition `c` reads (its exit assertion `fi c` would read another
/// word).
pub(crate) fn merged(
    before: &HashMap<String, String>,
    ends: &[&HashMap<String, String>],
    c: &Expr,
) -> Result<HashMap<String, String>, String> {
    let mut out = before.clone();
    let mut keys: Vec<&String> = ends.iter().flat_map(|e| e.keys()).collect();
    keys.sort_unstable();
    keys.dedup();
    for x in keys {
        let vals: Vec<Option<&String>> = ends.iter().map(|e| e.get(x)).collect();
        if vals.iter().any(|v| *v != before.get(x)) && ops::reads(c, x) {
            return Err(format!(
                "an arm updates `{x}`, which the branch's condition reads"
            ));
        }
        let v = match vals.as_slice() {
            [a] => a.cloned(),
            [a, b] if a == b => a.cloned(),
            _ => Some(MIXED.to_string()),
        };
        match v {
            Some(v) => out.insert(x.clone(), v),
            None => out.remove(x),
        };
    }
    Ok(out)
}

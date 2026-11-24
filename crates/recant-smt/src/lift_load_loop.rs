//! A read-only slice load in an in-place loop (#749) in the structural
//! lift check ([`crate::lift_loop`]): its bracket and its bound lemma.
//! Trusted code, pinned by the `lift_load_loop` tests.
//!
//! **The bracket.** The load `%v = load` of a read-only slice (no shadow:
//! no statement writes it) at index `%i` is the statement
//! `b ^= m[base + i]` (rule `load`, [`crate::lift_load`]'s value lemma) on
//! a clean temporary `b` (`crate::lift_loop_crc::Temps`: a fresh ancilla,
//! stated 0 at the top), and `%v` is read from `b` while the bracket is
//! open. The same statement closes it: right before the update of a
//! variable its index reads (and only there), or at the end of the body.
//! No variable the index reads is updated while it is open, and the
//! memory is not written in an in-place loop, so the closing statement
//! reads the word the opening one read: `b` is 0 again. Closing sets
//! `b`'s current value to [`CLOSED`], the name of no LLVM value, so a read
//! of `%v` after it is refused (a variable with no current value would
//! read as the value it was written with). One load per body, bracketed
//! or direct.
//!
//! **The direct load** (#777). A width-8 load whose statement is the same
//! `x ^= m[base + i]` into an open state variable `x` takes no bracket: it
//! is the first statement of a byte step
//! ([`crate::lift_loop_crc_byte`]), which checks the chain and the 33
//! statements from it. The same slice checks, value lemma and bound
//! lemma hold; `%v` is never in the path's environment.
//!
//! **The bound lemma** ([`lemma`]). The index is the loop's counter phi
//! `%i` ([`counter`]): 0 by every edge from outside the block, `%n = add
//! i32 %i, 1` by the back edge, and the branch leaves when `icmp eq %n,
//! %len` is true, `%len` the slice's length parameter; the path into the
//! loop took the false arm of `icmp eq %len, 0`. Then by induction on the
//! passes `%i <u %len` at every pass: on entry `%len != 0` gives `0 <u
//! %len`; a pass goes on only when `%i + 1 != %len`, and `%i <u %len`
//! gives `%i + 1 <u %len`. With the slice's precondition `%len <= cap`
//! the load reads inside the slice. The lemma proves these three
//! implications on free words.

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_loop_crc::Temps;
use crate::lift_loop_crc_byte::Active;
use crate::lift_rules::{self, Template};
use crate::lift_struct_path::{Loc, Path, St};
use crate::llvm_ir::{Arg as LArg, Func, Ins, Kind, Term};
use crate::smtlib::{Script, Sort, and, app, eq, lit, not};
use recant_lift::ops;
use recant_syntax::ast::{Stmt, StmtKind};
use std::collections::HashSet;

/// The current value of a closed bracket's temporary: no LLVM value has
/// an empty name.
pub(crate) const CLOSED: &str = "";

/// A slice loop's counter (module doc).
pub struct Counter {
    /// The counter phi.
    pub i: String,
    /// The slice's pointer parameter.
    pub ptr: String,
    /// The slice's length parameter.
    pub len: String,
    /// The slice's capacity.
    pub cap: u32,
}

fn def<'f>(f: &'f Func, n: &str) -> Option<&'f Ins> {
    f.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .find(|i| i.name.as_deref() == Some(n))
}

/// Block `b` of `f` as a loop over a slice (module doc), if it is one.
pub fn counter(f: &Func, b: usize) -> Option<Counter> {
    let blk = &f.blocks[b];
    let Term::CondBr(LArg::Local(c), t, e) = &blk.term else {
        return None;
    };
    if *t == blk.label || *e != blk.label {
        return None;
    }
    let local = |n: &str| blk.insts.iter().find(|i| i.name.as_deref() == Some(n));
    let (n, len) = match &local(c)?.kind {
        Kind::Icmp {
            pred,
            w: 32,
            a: LArg::Local(x),
            b: LArg::Local(y),
            ..
        } if pred == "eq" => (x, y),
        _ => return None,
    };
    let s = f.slices.iter().find(|s| s.len == *len)?;
    let i = match &local(n)?.kind {
        Kind::Bin {
            op,
            a: LArg::Local(i),
            b: LArg::Int(1),
            ..
        } if op == "add" => i,
        _ => return None,
    };
    let phi = blk.phis.iter().find(|p| p.name == *i)?;
    let has_back = phi.incoming.iter().any(|(_, l)| l == &blk.label);
    let has_entry = phi.incoming.iter().any(|(_, l)| l != &blk.label);
    let ok = has_back
        && has_entry
        && phi.width == 32
        && phi.incoming.iter().all(|(v, l)| match l == &blk.label {
            true => *v == LArg::Local(n.clone()),
            false => *v == LArg::Int(0),
        });
    (ok && local(n)?.width == 32).then(|| Counter {
        i: i.clone(),
        ptr: s.ptr.clone(),
        len: len.clone(),
        cap: s.capacity,
    })
}

/// `facts` give `%len != 0`: the false arm of `icmp eq %len, 0`.
pub(crate) fn nonzero(f: &Func, facts: &[(String, bool)], len: &str) -> bool {
    facts.iter().any(|(c, taken)| {
        !taken
            && matches!(def(f, c).map(|i| &i.kind), Some(Kind::Icmp { pred, w: 32, a: LArg::Local(x), b: LArg::Int(0), .. }) if pred == "eq" && x == len)
    })
}

/// The bound lemma (module doc) of a counter stepping by `step` whose
/// loop goes on when `exit` (`"eq"` or `"ult"`) of its next value and the
/// length is false, at capacity `cap`, with the entry fact `len != 0`
/// when `entry` (a test gives near misses).
pub fn lemma(step: u32, exit: &str, entry: bool, cap: u32) -> Result<Certificate, String> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-rule lemma: slice load loop bound, step {step}, exit {exit}, entry fact {entry}, cap {cap}\nclaim: a counter from 0 that a slice loop steps stays below the slice's length, which is at most its capacity"
    ));
    let i = s.declare("i", Sort::Bv(32));
    let len = s.declare("len", Sort::Bv(32));
    s.assert_named(
        "pre_slice",
        &app("bvule", &[&len, &lit(32, u64::from(cap))]),
    );
    let premises = s.clone();
    let below = |a: &str| app("bvult", &[a, &len]);
    let n = app("bvadd", &[&i, &lit(32, u64::from(step))]);
    let on = match exit {
        "eq" => not(&eq(&n, &len)),
        "ult" => not(&below(&n)),
        _ => return Err(format!("no exit `{exit}`")),
    };
    let zero = lit(32, 0);
    let first = match entry {
        true => app("=>", &[&not(&eq(&len, &zero)), &below(&zero)]),
        false => below(&zero),
    };
    let next = app("=>", &[&and(&[below(&i), on]), &below(&n)]);
    let bound = app(
        "=>",
        &[&below(&i), &app("bvult", &[&i, &lit(32, u64::from(cap))])],
    );
    s.assert_named("bound_fails", &not(&and(&[first, next, bound])));
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: "lift-rule slice load loop bound".into(),
        query: two_checks(&premises, &s),
        inputs: vec![i, len],
        lemmas: Vec::new(),
        refine: None,
    })
}

impl St<'_> {
    /// Load `(b, i)` of a loop body against the statement at `j` (module
    /// doc), with the loop's counter `k`, state `state` and open (not
    /// rotated) state `open`: the direct load of a byte chain, taken as
    /// `active`, or a bracket opened; `false` when it is no load of a
    /// read-only slice (the body's step then refuses it, or the store
    /// after it).
    pub(crate) fn open_load(
        &mut self,
        p: &mut Path,
        (b, i): (usize, usize),
        (k, state, open): (&str, &HashSet<String>, &HashSet<String>),
        (body, j): (&[Stmt], &mut usize),
        (temps, active): (&mut Temps, &mut Option<Active>),
    ) -> Result<bool, String> {
        let ins = &self.f.blocks[b].insts[i];
        let name = ins.name.clone().unwrap_or_default();
        let err = |m: &str| format!("`%{name}`: {m}");
        let Kind::Load {
            array,
            off,
            len,
            idx,
            from,
            ..
        } = &ins.kind
        else {
            return Err(err("not a load"));
        };
        let Some(mem) = self.f.memory.as_ref() else {
            return Ok(false);
        };
        let arr = &mem.arrays[*array];
        if arr.shadow.is_some() || !self.f.slices.iter().any(|s| s.ptr == arr.name) {
            return Ok(false);
        }
        if temps.loaded {
            return Err(err("a second load in one in-place loop"));
        }
        if *off != 0 {
            return Err(err("the load has a non-zero offset"));
        }
        if *from != 32 {
            return Err(err("the load's index is not 32 bits"));
        }
        let m = lift_rules::matched(ins).map_err(|e| err(&e))?;
        let Template::Load(base) = m.template else {
            return Err(err("not a load"));
        };
        if self.l.rules.get(&name).copied() != Some(m.rule.name) {
            return Err(err("the lifter cites another rule"));
        }
        let c = counter(self.f, b).filter(|c| *idx == LArg::Local(c.i.clone()));
        let Some(c) = c.filter(|c| nonzero(self.f, &p.facts, &c.len)) else {
            return Err(err(
                "the load's index is no counter of a slice loop entered with a length not 0",
            ));
        };
        if c.ptr != arr.name {
            return Err(err("the load's slice is not the counter's slice"));
        }
        if c.cap != *len {
            return Err(err("the load's length does not match the slice capacity"));
        }
        let x = self.read(p, idx)?;
        let len = crate::lift_load::mask_len(self.f, ins);
        let v = match body.get(*j).map(|s| &s.kind) {
            Some(StmtKind::Mem { x: v, .. }) => v.text.clone(),
            _ => return Err(err("no load statement")),
        };
        let want = recant_lift::rules::load(&v, (base, len), x.clone());
        if ops::reads(&x, &v) {
            return Err(err("the load's index reads its destination"));
        }
        if body[*j] != want {
            return Err(err("not its rule load's instance"));
        }
        temps.loaded = true;
        if ins.width == 8 && open.contains(&v) {
            // the direct load of a byte chain: its statement stays at `j`
            let a = self.direct(p, (b, i), &v, ((base, len), x, *j));
            *active = Some(a.ok_or_else(|| err("a direct load that feeds no byte step"))?);
        } else {
            self.adopt(p, &v, (k, state, temps))?;
            *j += 1;
            p.env.insert(name.clone(), Loc::Var(v.clone()));
            p.cur.insert(v.clone(), name);
            temps.b = Some(v);
            temps.open = Some((want, x));
        }
        for c in [
            crate::lift_load::value(ins, true, len)?,
            lemma(1, "eq", true, c.cap)?,
        ] {
            self.lemmas.entry(c.query.clone()).or_insert(c);
        }
        self.instances += 1;
        Ok(true)
    }

    /// The open bracket closed by the statement at `j`, if it is its
    /// closing one: `b` then holds no value ([`CLOSED`]).
    pub(crate) fn close_load(
        &self,
        p: &mut Path,
        (body, j): (&[Stmt], &mut usize),
        temps: &mut Temps,
    ) -> bool {
        let (Some((s, _)), Some(v)) = (&temps.open, &temps.b) else {
            return false;
        };
        if body.get(*j) != Some(s) {
            return false;
        }
        *j += 1;
        p.cur.insert(v.clone(), CLOSED.to_string());
        temps.open = None;
        true
    }

    /// The bracket's rule at an instruction that updated `x` (`None`:
    /// none) after the bracket closed there or not (`closed`): an update
    /// of a variable the open bracket's index reads is refused, and a
    /// bracket closes only right before one.
    pub(crate) fn bracket_rule(
        &self,
        temps: &Temps,
        closed: Option<&Stmt>,
        x: Option<&str>,
    ) -> Result<(), String> {
        let reads = |s: &Stmt, x: &str| match &s.kind {
            StmtKind::Mem { e, .. } => ops::reads(e, x),
            _ => false,
        };
        if let (Some((s, _)), Some(x)) = (&temps.open, x)
            && reads(s, x)
        {
            return Err(format!(
                "`{x}`, which the open load's index reads, is updated"
            ));
        }
        match (closed, x) {
            (Some(s), Some(x)) if reads(s, x) => Ok(()),
            (Some(_), _) => Err("the load's bracket closes before no update of its index".into()),
            (None, _) => Ok(()),
        }
    }
}

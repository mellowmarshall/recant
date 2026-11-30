//! The read-modify-write form in the structural lift check (#432, #482,
//! part of #51; [`crate::lift_struct`]), read apart from the lifter's
//! (`recant_lift::rmw`). Trusted code, with the rest of the check.
//!
//! **Which instructions** ([`triple`]): a run-time load of a written
//! array of 8-, 16- or 32-bit words (`crate::llvm_store`), an `add` of
//! the loaded value and an operand `c` that is not it, and a run-time
//! store of the sum through the same pointer (the same array, element,
//! index and width), three instructions in a row of one block, with no
//! other use of the load or the add in the function. Any other store is
//! `crate::lift_store`'s.
//!
//! **The template** (the lifter's table, `recant_lift::rules::rmw`):
//! `h <=> m[base + x]; h += c; h <=> m[base + x]` at 32 bits, and
//! `h <=> m[base + x]; h rotl= 32 - w; h += c << (32 - w); h rotr= 32 - w; h <=> m[base + x]`
//! at narrow widths (`w < 32`), `x` and `c` the reads of the index and the
//! operand, `base` the store's base, and `h` a fresh ancilla of no value
//! (0 before, and proven 0 again after).
//!
//! **The lemma** ([`lemma`]): from the memory relation of
//! `crate::lift_store` at a free word `a`, the template keeps the
//! relation at `a`. (Where `a` is the store's word, the load's poison is
//! LLVM's poison at `a`; elsewhere the claim at `a` reads no other word.) The LLVM side is the reading's: the
//! load's word is poison when its index is or when LLVM's word there is
//! (poison word by word), the add is the reading's instruction (its flags
//! included), and the store is `crate::llvm_store::store` with the sum's
//! poison at its word. The R-MIR side runs the template's own statements
//! (exchanges and updates of `h`, `crate::rmir_word::update`), so the
//! lemma proves exactly the statements the check compared. Its premise is
//! the store's bound, which the store's bound lemma proves
//! (`crate::lift_load`'s). Proved for a free `a`, the relation holds at
//! every word after it.

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_store::{bounded, operand, relation, shadow, smt_bounded_address, within};
use crate::lift_struct_path::{Path, St};
use crate::llvm_bv::{self, V};
use crate::llvm_ir::{Arg, Func, Ins, Kind, Term};
use crate::llvm_store::Mem;
use crate::smtlib::{Script, Sort, and, app, eq, ite, lit, not, or};
use recant_lift::ops;
use recant_mir::ir::Value;
use recant_syntax::ast::{Expr, MemOp, Stmt, StmtKind};
use std::collections::HashMap;

/// A read-modify-write: the load, the add, the store, and the operand
/// `c` of the add.
pub struct Rmw<'f> {
    load: &'f Ins,
    add: &'f Ins,
    store: &'f Ins,
    c: &'f Arg,
}

/// The operands of an instruction.
fn args(k: &Kind) -> Vec<&Arg> {
    match k {
        Kind::Bin { a, b, .. } | Kind::Icmp { a, b, .. } => vec![a, b],
        Kind::Select(c, a, b) => vec![c, a, b],
        Kind::Cast { a, .. } | Kind::Freeze(a) | Kind::Assume(a) => vec![a],
        Kind::NoPanic { c, .. } => vec![c],
        Kind::Load { idx, .. } => vec![idx],
        Kind::Store { idx, val, .. } => vec![idx, val],
        Kind::Intrinsic(_, xs) => xs.iter().map(|(a, _)| a).collect(),
        Kind::Call(_, xs) => xs.iter().map(|(_, a)| a).collect(),
    }
}

/// How many times `%n` is an operand in `f` (instructions, phis and
/// terminators).
pub(crate) fn uses(f: &Func, n: &str) -> usize {
    let is = |a: &&Arg| matches!(a, Arg::Local(m) if m == n);
    let mut count = 0;
    for b in &f.blocks {
        let phis = b
            .phis
            .iter()
            .flat_map(|p| p.incoming.iter().map(|(a, _)| a));
        let insts = b.insts.iter().flat_map(|i| args(&i.kind));
        let term = match &b.term {
            Term::CondBr(c, _, _) => vec![c],
            Term::Ret(xs) => xs.iter().collect(),
            Term::Br(_) | Term::Beyond => vec![],
        };
        count += phis.chain(insts).chain(term).filter(is).count();
    }
    count
}

/// The read-modify-write at instruction `k` of block `b` of `f`, if the
/// three instructions from there are one (the module documentation).
pub fn triple(f: &Func, b: usize, k: usize) -> Option<Rmw<'_>> {
    let [load, add, store] = f.blocks[b].insts.get(k..k + 3)? else {
        return None;
    };
    let Kind::Load {
        array,
        off,
        base,
        len,
        idx,
        from,
    } = &load.kind
    else {
        return None;
    };
    let (Some(ln), Some(an)) = (load.name.as_deref(), add.name.as_deref()) else {
        return None;
    };
    let Kind::Bin { op, a, b: o, .. } = &add.kind else {
        return None;
    };
    let me = Arg::Local(ln.to_string());
    let c = match (a == &me, o == &me) {
        (true, false) => o,
        (false, true) => a,
        _ => return None,
    };
    let at = Kind::Store {
        array: *array,
        off: *off,
        base: *base,
        len: *len,
        idx: idx.clone(),
        from: *from,
        val: Arg::Local(an.to_string()),
    };
    let w = load.width;
    let shape = op == "add"
        && store.kind == at
        && matches!(w, 8 | 16 | 32)
        && add.width == w
        && store.width == w;
    let written = f.memory.as_ref()?.arrays.get(*array)?.shadow.is_some();
    let once = uses(f, ln) == 1 && uses(f, an) == 1;
    (shape && written && once).then_some(Rmw {
        load,
        add,
        store,
        c,
    })
}

impl St<'_> {
    /// Read-modify-write `r` against `stmts` (from `at`): the template
    /// (the module documentation) and its lemmas. The lifter must cite
    /// rule `rmw` for the load and the add.
    pub(crate) fn rmw(
        &mut self,
        p: &mut Path,
        (b, k): (usize, usize),
        stmts: &[Stmt],
        at: &mut usize,
    ) -> Result<(), String> {
        let r = &triple(self.f, b, k).ok_or("not a read-modify-write")?;
        for n in [&r.load.name, &r.add.name].into_iter().flatten() {
            let cited = self.l.rules.get(n).copied();
            if cited != Some("rmw") {
                return Err(format!(
                    "`%{n}`: the lifter cites {cited:?}, the rule is rmw"
                ));
            }
        }
        let Kind::Store { base, len, idx, .. } = &r.store.kind else {
            return Err("not a run-time store".into());
        };
        let (x, c) = (self.read(p, idx)?, self.read(p, r.c)?);
        let Some(StmtKind::Mem { x: h, .. }) = stmts.get(*at).map(|s| &s.kind) else {
            return Err("a read-modify-write's first statement is not a memory statement".into());
        };
        let h = h.text.clone();
        if !self.no_value(p, &h) {
            return Err(format!(
                "a read-modify-write's carrier `{h}` is not a fresh ancilla"
            ));
        }
        let addr = recant_lift::store::bounded_address(*base, *len, x.clone());
        let want = recant_lift::rules::rmw(r.store.width, &h, addr, &c);
        let got = stmts.get(*at..*at + want.len());
        if got != Some(&want[..]) || ops::reads(&x, &h) || ops::reads(&c, &h) {
            return Err(format!(
                "a read-modify-write into word {base}: not its rule rmw's instance"
            ));
        }
        *at += want.len();
        self.instances += 1;
        let rule = recant_lift::rules::rmw;
        for c in [
            lemma(self.f, (b, k), rule)?,
            crate::lift_load::bound(self.f, r.store)?,
        ] {
            self.lemmas.entry(c.query.clone()).or_insert(c);
        }
        // `h` is 0 again, but no value of the path
        p.written.insert(h);
        Ok(())
    }
}

/// The R-MIR memory after `body` from memory `lm` and carrier 0: each
/// statement an exchange or an update of `h`, each expression on the
/// words `words` of the placeholders.
fn run(
    s: &mut Script,
    body: &[Stmt],
    words: &HashMap<Value, String>,
) -> Result<(String, String), String> {
    let (mut lm, mut h) = ("lm".to_string(), lit(32, 0));
    for st in body {
        match &st.kind {
            StmtKind::Mem {
                op: MemOp::Exch,
                x,
                e,
            } if x.text == "h" => {
                let a = crate::lift_rules::word(e, words)?;
                let old = app("select", &[&lm, &a]);
                lm = s.define("rm", Sort::Mem, &app("store", &[&lm, &a, &h]));
                h = s.define("rh", Sort::Bv(32), &old);
            }
            StmtKind::Update { op, x, e } if x.text == "h" => {
                let k = crate::lift_rules::word(e, words)?;
                let t = crate::rmir_word::update(*op, &h, &k);
                h = s.define("rh", Sort::Bv(32), &t);
            }
            _ => return Err("a read-modify-write step that is not one of its carrier".into()),
        }
    }
    Ok((lm, h))
}

/// The constant operand `c` as the check reads it (`St::read`).
fn constant(c: &Arg) -> Expr {
    match c {
        Arg::Int(k) => ops::lit(*k as u32),
        _ => ops::lit(0),
    }
}

/// A read-modify-write's statements: carrier, address and operand (the
/// check's is the lifter's table, `recant_lift::rules::rmw`).
pub type Steps = fn(u32, &str, Expr, &Expr) -> Vec<Stmt>;

/// The lemma of the read-modify-write at instruction `k` of block `b` of
/// `f` (the module documentation), its R-MIR side the statements `steps`
/// gives. The check proves the table's; a test gives others, to show that
/// the lemma refutes a wrong template.
pub fn lemma(f: &Func, (b, k): (usize, usize), steps: Steps) -> Result<Certificate, String> {
    let r = &triple(f, b, k).ok_or("not a read-modify-write")?;
    let (s0, n, w) = shadow(f, r.store)?;
    let Kind::Store {
        base,
        len,
        idx,
        from,
        ..
    } = &r.store.kind
    else {
        return Err("not a run-time store".into());
    };
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-rule lemma: read-modify-write at base {base}, width {w}\nclaim: from the memory relation at word a and h = 0, rules::rmw({w}) keeps the relation at a (below 2^w in the shadow, unchanged outside it) and restores h = 0"
    ));
    s.declare("lm", Sort::Mem);
    s.declare("mm", Sort::Mem);
    s.declare("q", Sort::Bool);
    s.declare("qx", Sort::Bool);
    let a = s.declare("a", Sort::Bv(32));
    let (iv, x0) = operand(&mut s, 0, idx, *from)?;
    let mut words = HashMap::from([(Value(0), x0.clone())]);
    let (cv, ce): (V, Expr) = match r.c {
        Arg::Local(_) => {
            let (v, x1) = operand(&mut s, 1, r.c, w)?;
            words.insert(Value(1), x1);
            (v, ops::var(&crate::lift_rules::operand(1)))
        }
        c => (llvm_bv::operand(&HashMap::new(), c, w)?, constant(c)),
    };
    let addr = smt_bounded_address(*base, *len, &x0);
    let inside = within(&a, (s0, n));
    // the relation at `a` is the one at the store's word where they meet
    // (`one_word`); elsewhere the claim at `a` reads no other word
    s.assert_named("relation", &relation("lm", "mm", &a, "q", (&inside, w)));
    s.assert_named("one_word", &app("=>", &[&eq(&a, &addr), &eq("q", "qx")]));
    s.assert_named("bound", &bounded(&iv, *from, *len));
    let premises = s.clone();
    // LLVM: the load (poison with its index or its word), the add, the
    // store, and LLVM's poison word by word
    let mm = Mem {
        bits: "mm".into(),
        poison: None,
    };
    let ld = crate::llvm_store::load(&mm, *base, &iv, *from, w);
    let ld = llvm_bv::value(&ld.bits, &or(&[iv.poison.clone(), "qx".into()]), w);
    let mut env = HashMap::from([(r.load.name.clone().unwrap_or_default(), ld)]);
    if let Arg::Local(c) = r.c {
        env.insert(c.clone(), cv);
    }
    let y = llvm_bv::inst(&mut s, &env, r.add)?;
    let mm2 = crate::llvm_store::store(&mut s, &mm, (*base, &iv, *from), &y);
    let raddr = crate::llvm_store::address(*base, &iv, *from);
    let q2 = ite(&eq(&a, &raddr), &y.poison, "q");
    // R-MIR: the template's own statements on placeholders
    let x =
        recant_lift::store::bounded_address(*base, *len, ops::var(&crate::lift_rules::operand(0)));
    let (lm2, h2) = run(&mut s, &steps(w, "h", x, &ce), &words)?;
    let kept = and(&[
        eq(&h2, &lit(32, 0)),
        relation(&lm2, &mm2.bits, &a, &q2, (&inside, w)),
        app(
            "=>",
            &[
                &not(&inside),
                &eq(&app("select", &[&lm2, &a]), &app("select", &["lm", &a])),
            ],
        ),
    ]);
    s.assert_named("rmw_differs", &not(&app("=>", &[&not(&iv.poison), &kept])));
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: "lift-rule read-modify-write".into(),
        query: two_checks(&premises, &s),
        inputs: vec![a],
        lemmas: Vec::new(),
        refine: None,
    })
}

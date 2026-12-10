//! A two-word `i64` or four-word `i128` group run as its effect (#1227,
//! #1237). Trusted code.
//!
//! The lifter emits each 32-bit line of a two-word group
//! ([`crate::llvm_two64`]) or a four-word group ([`crate::llvm_wide128`])
//! by its rule, so a whole-run `lift` or
//! `lift-sim` query holds two different circuits of each group: the
//! reading's lines and the lifted statements. Z3 decides no such query of
//! `q16::div` (#1224: a 128-stage restoring `sdiv`, a general product and
//! a four-word rounding chain), though the structural check proves every
//! statement by its rule's lemma; nor the whole-run `lift` or `lift-sim`
//! of `poly1305::mul_mod` (#998: 25 two-word products of free words in one
//! claim). This module lets both sides take each
//! group by its effect: every output of the group (a value its lines give
//! to the rest of the function) is one uninterpreted function of the
//! inputs it reads (the values its lines read from outside), the same
//! function on both sides, as [`crate::rmir_scall`] does for a call.
//!
//! **The groups and their lemmas come from one check.** The plan
//! ([`crate::rmir_wide_plan`]) takes a group whose lines are one run of
//! one block, each total. The structural check ([`crate::lift_struct::check`])
//! records each walk of such a run ([`crate::lift_struct_wide`]): the
//! statements its lines took, the read of each input before them and the
//! variable that holds each output after them. A certificate whose
//! encoding used an effect carries all of the check's lemmas
//! ([`Groups::lemmas`]).
//!
//! **The matcher is equality with the generator.** [`Groups::of`] lowers
//! each walk's statements with the lifter's lowering on the program's
//! store, read by store variable ([`crate::rmir_div::var_code`]), and the
//! inputs' reads the same way; an encoder takes instructions of a block as
//! a group only when they are that code, read the same way. A group is
//! kept only when the lift has no loop and copies (`C; out ^= r; inv(C)`,
//! no erase), every walk of it lowers, and each
//! read the code makes before it writes the variable is of a variable an
//! input's read reads; its outputs are those held after every walk by a
//! variable the code writes. Walks of one group with the same code must
//! have the same wraps, and no walk's code may be another group's: then
//! the code an encoder matches names one group and its outputs.
//!
//! **The effect.** With `x_k` the input reads' words where the code starts
//! and `g` = each variable the code writes but no input read reads is 0
//! there, and each input of width `w < 32` is below `2^w`: the word the
//! code's last write of an output's variable defines is `ite(g,
//! zext(f_o(x)), own)`, `f_o` the output's function on the inputs it
//! reads, `own` the code's own word. Every other word is the code's own.
//! The reading ([`Groups::reading`]) defines each kept output as
//! `call @f_o(inputs)`: its bits `f_o` of the inputs' bits and its poison
//! the inputs' (`crate::llvm_bv`), which is the line's own poison for a
//! total group.
//!
//! **The undoing.** The uncompute half runs each walk's inverse
//! ([`crate::lift_cfg::inv`] of its statements, read the same way) on
//! words the branch join has merged, so its own terms do not cancel the
//! effect's. An encoder that ran a walk as its effect keeps the words of
//! the variables the walk reads or writes where it started and where it
//! ended (`rmir_word::Known`'s `walks`); where the inverse
//! starts, with `h` = each of those variables holds the word the walk
//! ended with, the word the inverse's last write of each variable the
//! walk writes defines is `ite(h, start, own)`, `start` the variable's
//! word where the walk started.
//!
//! **Why it holds** (the argument, written once). Take `F_o` the function
//! the group's lines compute (in the reading, from the inputs' bits). Each
//! line is total, so each rule lemma of the check (a statement's word is
//! the zero extension of its line's bits unless the line is poison) gives
//! it on every input word below its width; the walk gives each statement
//! its operands' words; so, by induction over the statements (the check's
//! own argument, `crate::lift_struct`), under `g` the code leaves `F_o(x)`
//! in each output's variable: `own = F_o(x)`, and the effect's word is the
//! code's own word. For `f_o := F_o` the reading's call is the line
//! itself. So every run of the program and of the function is a model of
//! the query with `f_o` interpreted as `F_o`, and a query that is `unsat`
//! for every `f_o` proves the claim. Leaving `f_o` uninterpreted only
//! weakens what the solver may use: it can make a query undecided or `sat`,
//! never `unsat` where the exact one is `sat`. The undoing is exact
//! without `f_o`: under `h` the inverse runs on the state the walk ended
//! with (on every variable it reads or writes, the only ones the inverse
//! reads or writes), so it ends with the state the walk started from
//! (core's inverse theorem).
//! Elsewhere the inverse's own words stay.

use crate::cert::Certificate;
use crate::lift_struct::Found;
use crate::lift_struct_wide::Site;
use crate::llvm_ir::Func;
use crate::rmir::EncodeError;
use crate::rmir_div::{By, Effect, mapped, var_code};
use crate::rmir_wide_plan::{Out, Part};
use crate::rmir_word::Words;
use crate::smtlib::{Script, Sort, and, app, eq, extract, lit, zext};
use recant_ast::ast::{Program, Stmt, UpdateOp};
use recant_lift::{Lifted, ops};
use recant_mir::ir::{Expr as IExpr, Instr, Value};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The comment of a query whose encoding ran a two-word or four-word
/// group as its effect.
pub const MARK: &str =
    "word groups run as their effect, with the structural check's lemmas (rmir_wide)";

/// One walk of a group lowered and read by store variable.
#[derive(Debug)]
pub(crate) struct Lowered {
    pub(crate) group: usize,
    pub(crate) code: Vec<Instr>,
    /// Each input's read, by store variable, and its width.
    pub(crate) ins: Vec<(IExpr, u32)>,
    /// The store variables that must be 0 where the code starts.
    pub(crate) zero: Vec<usize>,
    /// Each kept output: the code's instruction that defines its word,
    /// and the output, by index.
    pub(crate) wraps: Vec<(usize, usize)>,
    /// The code's inverse ([`crate::lift_cfg::inv`]), read the same way.
    pub(crate) inverse: Vec<Instr>,
    /// The store variables the code writes.
    pub(crate) written: Vec<usize>,
    /// The store variables it reads or writes.
    pub(crate) touched: Vec<usize>,
    /// True when every external value is in `wraps`, every internal written
    /// variable is private to the walk/inverse, and the walk has >= 32 ops.
    pub(crate) fast: bool,
}

/// The groups of one lifted function an encoder may run as their effect,
/// and which it ran.
#[derive(Debug)]
pub struct Groups {
    pub(crate) parts: Vec<Option<Part>>,
    pub(crate) list: Vec<Lowered>,
    lemmas: Vec<Certificate>,
    used: RefCell<BTreeSet<usize>>,
    runs: Cell<usize>,
    undone: Cell<usize>,
}

/// A walk lowered: its code, its inputs' reads, the variables that must be
/// 0 where it starts, the defining instruction of each output (where the
/// code writes its variable), its inverse, and the variables it writes and
/// reads.
struct Walk {
    code: Vec<Instr>,
    ins: Vec<(IExpr, u32)>,
    zero: Vec<usize>,
    outs: Vec<Option<usize>>,
    inverse: Vec<Instr>,
    written: Vec<usize>,
    touched: Vec<usize>,
}

/// The words of the store variables a walk touches: where it started, and
/// where it ended.
pub(crate) type Ends = (Vec<(usize, String)>, Vec<(usize, String)>);

/// The last instruction of `code` that writes store variable `x`.
fn last(code: &[Instr], x: usize) -> Option<usize> {
    (0..code.len())
        .rev()
        .find(|j| matches!(&code[*j], Instr::Update { dst, .. } if dst.0 as usize == x))
}

/// The walk `site` of `part` lowered on the store of `p`.
fn lowered(p: &Program, part: &Part, site: &Site) -> Option<Walk> {
    let var = |x: &str| p.vars.iter().position(|v| v.text == x);
    let code = var_code(p, site.stmts.clone())?;
    let reads: Vec<Stmt> = (site.ins.iter())
        .map(|e| {
            let z = p.vars.iter().find(|v| !ops::reads(e, &v.text))?;
            Some(recant_lift::walk::update(UpdateOp::Xor, &z.text, e.clone()))
        })
        .collect::<Option<_>>()?;
    let ins: Vec<(IExpr, u32)> = (var_code(p, reads)?.into_iter())
        .zip(&part.ins)
        .map(|(i, (_, w))| match i {
            Instr::Update { e, .. } => Some((e, *w)),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let read = |v: usize| ins.iter().any(|(e, _)| e.reads(Value(v as u32)));
    let mut written = BTreeSet::new();
    for i in &code {
        let Instr::Update { dst, e, .. } = i else {
            return None;
        };
        let before = (0..p.vars.len()).filter(|v| e.reads(Value(*v as u32)));
        if before
            .into_iter()
            .any(|v| !written.contains(&v) && !read(v))
        {
            return None;
        }
        written.insert(dst.0 as usize);
    }
    let zero = written.iter().copied().filter(|v| !read(*v)).collect();
    let outs = (site.outs.iter())
        .map(|x| x.as_deref().and_then(var).and_then(|x| last(&code, x)))
        .collect();
    let inverse = var_code(p, crate::lift_cfg::inv(&site.stmts).ok()?)?;
    let touched = (0..p.vars.len())
        .filter(|v| written.contains(v) || read(*v))
        .collect();
    Some(Walk {
        code,
        ins,
        zero,
        outs,
        inverse,
        written: written.into_iter().collect(),
        touched,
    })
}

/// Is the lift `l` of `f` one whose groups may run as their effect: it
/// copies, with no loop and no erase, and `f` has a group?
fn applies(f: &Func, l: &Lifted) -> bool {
    let copy = l.contract == recant_lift::Contract::Copy && !l.erased;
    let grouped = !f.wide.is_empty() || !f.groups.is_empty();
    copy && l.headers.is_empty() && l.unrolled.is_empty() && grouped
}

/// A kept walk and its wraps: each kept output's defining instruction,
/// and the output, by its index among the kept.
type Kept = (Walk, Vec<(usize, usize)>);

/// The walks `ws` of one group with the outputs `outs` kept, each code
/// once; `None` when two of them have the same code but not the same
/// wraps (the code would not say which output is where).
fn distinct(ws: Vec<Walk>, outs: &[usize]) -> Option<Vec<Kept>> {
    let mut mine: Vec<Kept> = Vec::new();
    for w in ws {
        let wraps: Vec<(usize, usize)> = (outs.iter().enumerate())
            .map(|(k, o)| Some((w.outs[*o]?, k)))
            .collect::<Option<_>>()?;
        match mine.iter().find(|(x, _)| x.code == w.code) {
            Some((_, same)) if *same == wraps => {}
            Some(_) => return None,
            None => mine.push((w, wraps)),
        }
    }
    Some(mine)
}

/// Is no code of `mine` one of a walk of another group in `list` (so an
/// encoder's match of a code names one group)?
fn fresh(list: &[Lowered], mine: &[Kept]) -> bool {
    !(mine.iter()).any(|(w, _)| list.iter().any(|x| x.code == w.code))
}

impl Groups {
    /// The groups of the lift `l` of `f` the check `found` walked (the
    /// module documentation); none when it kept none.
    pub(crate) fn of(f: &Func, l: &Lifted, found: &Found) -> Option<Groups> {
        if !applies(f, l) {
            return None;
        }
        let (parts, sites) = &found.wide;
        let mut walks: BTreeMap<usize, Vec<Option<Walk>>> = BTreeMap::new();
        for site in sites {
            let part = parts.get(site.group)?.as_ref()?;
            let w = lowered(&l.program, part, site);
            walks.entry(site.group).or_default().push(w);
        }
        let mut list: Vec<Lowered> = Vec::new();
        let mut kept = vec![None; parts.len()];
        for (group, ws) in walks {
            let Some(ws) = ws.into_iter().collect::<Option<Vec<Walk>>>() else {
                continue;
            };
            let n = parts[group].as_ref()?.outs.len();
            let outs: Vec<usize> = (0..n)
                .filter(|o| ws.iter().all(|w| w.outs[*o].is_some()))
                .collect();
            let mine = distinct(ws, &outs);
            let Some(mine) = mine.filter(|m| !outs.is_empty() && fresh(&list, m)) else {
                continue;
            };
            let mut part = parts[group].clone()?;
            let closed = part.closed && outs.len() == n;
            part.outs = outs.iter().map(|o| part.outs[*o].clone()).collect();
            kept[group] = Some(part);
            for (w, wraps) in mine {
                let fast = closed
                    && w.code.len() >= 32
                    && crate::rmir_wide_fast::output_vars(&w.code, &wraps).is_some_and(|ov| {
                        crate::rmir_wide_fast::is_private(
                            &l.module, &l.outputs, &w.code, &w.inverse, &w.written, &w.zero, &ov,
                        )
                    });
                list.push(Lowered {
                    group,
                    code: w.code,
                    ins: w.ins,
                    zero: w.zero,
                    wraps,
                    inverse: w.inverse,
                    written: w.written,
                    touched: w.touched,
                    fast,
                });
            }
        }
        (!list.is_empty()).then(|| Groups {
            parts: kept,
            list,
            lemmas: found.lemmas.clone(),
            used: RefCell::default(),
            runs: Cell::new(0),
            undone: Cell::new(0),
        })
    }

    /// The reading of `f` with each kept output defined as its function
    /// of its inputs ([`crate::rmir_wide_plan::reading`]).
    pub fn reading(&self, f: &Func) -> Func {
        let outs: Vec<(&Part, &Out)> = (self.parts.iter().flatten())
            .flat_map(|p| p.outs.iter().map(move |o| (p, o)))
            .collect();
        crate::rmir_wide_plan::reading(f, &outs)
    }

    /// The group walk whose code starts at instruction `j` of a block
    /// whose instructions read by store variable are `code`.
    pub(crate) fn at(&self, code: &[Option<Instr>], j: usize) -> Option<usize> {
        self.list.iter().position(|c| starts(code, j, &c.code))
    }

    /// The group walk whose inverse starts at instruction `j` of a block
    /// whose instructions read by store variable are `code`.
    pub(crate) fn undo_at(&self, code: &[Option<Instr>], j: usize) -> Option<usize> {
        self.list.iter().position(|c| starts(code, j, &c.inverse))
    }

    /// The effect of walk `k`, starting at instruction `j` with the live
    /// words `words` and each store variable's value `slots`, and the words
    /// of the variables it touches there.
    pub(crate) fn start(
        &self,
        k: usize,
        s: &mut Script,
        words: &Words,
        slots: &[Value],
        j: usize,
    ) -> Result<(Effect, Vec<(usize, String)>), EncodeError> {
        let c = &self.list[k];
        let part = self.parts[c.group].as_ref().expect("a kept group");
        let malformed = |msg: &str| EncodeError::Malformed {
            proc: words.proc.to_string(),
            msg: msg.to_string(),
        };
        let mut guard = Vec::new();
        let mut xs = Vec::new();
        for (e, w) in &c.ins {
            let e = mapped(e, &|v| slots.get(v.0 as usize).copied())
                .ok_or_else(|| malformed("a group's input reads no live value"))?;
            let x = words.expr(&e)?;
            if *w < 32 {
                guard.push(app("bvult", &[&x, &lit(32, 1 << w)]));
                xs.push(extract(w - 1, 0, &x));
            } else {
                xs.push(x);
            }
        }
        for v in &c.zero {
            guard.push(eq(&words.read(slots[*v])?, &lit(32, 0)));
        }
        let g = match and(&guard).as_str() {
            "true" => "true".to_string(),
            t => s.define("g", Sort::Bool, t),
        };
        let wraps = (c.wraps.iter())
            .map(|(at, o)| {
                let out = &part.outs[*o];
                let args: Vec<&str> = out.deps.iter().map(|d| xs[*d].as_str()).collect();
                let f = app(&crate::llvm_scall::uf(&out.uf), &args);
                let word = match out.width {
                    32 => f,
                    w => zext(32 - w, &f),
                };
                (j + at, (g.clone(), word))
            })
            .collect();
        let at = (c.touched.iter())
            .map(|v| Ok((*v, words.read(slots[*v])?)))
            .collect::<Result<_, EncodeError>>()?;
        Ok((Effect::new(k, wraps, j + c.code.len(), By::Group), at))
    }

    /// Walk `k` ended with the live words `env`, each store variable's
    /// value `slots`: the words of the variables it writes there, in its
    /// record of `walks` (none when one is not live).
    pub(crate) fn ended(
        &self,
        k: usize,
        walks: &mut HashMap<usize, Ends>,
        (env, slots): (&HashMap<Value, String>, &[Value]),
    ) {
        let written = &self.list[k].written;
        let Some((_, end)) = walks.get_mut(&k) else {
            return;
        };
        for (v, word) in end.iter_mut().filter(|(v, _)| written.contains(v)) {
            match slots.get(*v).and_then(|x| env.get(x)) {
                Some(w) => *word = w.clone(),
                None => {
                    walks.remove(&k);
                    return;
                }
            }
        }
    }

    /// The undoing of walk `k`, its inverse starting at instruction `j`
    /// with the live words `words` and each store variable's value
    /// `slots`, `ends` the walk's words where it started and ended: where
    /// the variables it touches hold the words it ended with, its inverse
    /// gives each variable it writes the word it started with (core's
    /// inverse theorem), the last write of each its word.
    pub(crate) fn undo(
        &self,
        k: usize,
        s: &mut Script,
        words: &Words,
        slots: &[Value],
        (j, (start, end)): (usize, &Ends),
    ) -> Result<Effect, EncodeError> {
        let c = &self.list[k];
        let mut same = Vec::new();
        for (v, w) in end {
            same.push(eq(&words.read(slots[*v])?, w));
        }
        let g = s.define("g", Sort::Bool, &and(&same));
        let wraps = (start.iter())
            .filter(|(v, _)| c.written.contains(v))
            .filter_map(|(v, w)| Some((j + last(&c.inverse, *v)?, (g.clone(), w.clone()))))
            .collect();
        Ok(Effect::new(k, wraps, j + c.inverse.len(), By::Undo))
    }

    /// A word of walk `k` was defined as its effect.
    pub(crate) fn mark(&self, k: usize) {
        self.used.borrow_mut().insert(k);
    }

    /// A walk (or its undoing, `by`) ran with each of its words defined
    /// as its effect.
    pub(crate) fn ran(&self, by: By) {
        let n = match by {
            By::Undo => &self.undone,
            _ => &self.runs,
        };
        n.set(n.get() + 1);
    }

    /// How many group walks ran as their effect, every output wrapped.
    pub fn runs(&self) -> usize {
        self.runs.get()
    }

    /// How many group walks were undone as their effect, every variable
    /// they write wrapped.
    pub fn undone(&self) -> usize {
        self.undone.get()
    }

    /// How many distinct walks the check kept.
    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// Whether it kept none (never: [`Groups::of`] gives none then).
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// How many outputs the reading defines as their functions.
    pub fn outputs(&self) -> usize {
        self.parts.iter().flatten().map(|p| p.outs.len()).sum()
    }

    /// Did an encoder run a group as its effect?
    pub fn used(&self) -> bool {
        !self.used.borrow().is_empty()
    }

    /// The structural check's lemmas.
    pub fn lemmas(&self) -> &[Certificate] {
        &self.lemmas
    }
}

/// Does `want` start at instruction `j` of `code`?
pub(crate) fn starts(code: &[Option<Instr>], j: usize, want: &[Instr]) -> bool {
    !want.is_empty()
        && code
            .get(j..j + want.len())
            .is_some_and(|got| got.iter().zip(want).all(|(g, w)| g.as_ref() == Some(w)))
}

#[cfg(test)]
#[path = "rmir_wide_tests.rs"]
mod tests;

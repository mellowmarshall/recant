//! The reversible embedding: the store is the inputs, the outputs (one
//! per result word) and the ancillas, all zero but the inputs. The program
//! is the compute half `C` (`crate::walk`), the copy `out_j ^= r_j` of
//! each returned word, and the uncompute half `inv(C)`: the statements of
//! `C` inverted (core.bend's `inv`) in reverse order. After `inv(C)` every
//! ancilla is zero again, so the run maps `(x, 0, 0)` to `(x, f(x), 0)`
//! and leaves no garbage; run backward it maps `(x, f(x), 0)` back to
//! `(x, 0, 0)`. A function of one counted in-place loop may end with a
//! closed-form erase in place of `inv(C)` (`crate::erase`, #762): the same
//! contract, a shorter program; its slice loop then counts down
//! (`crate::inplace`, #787). A bijection made of updates in place is
//! lifted as `C` alone instead, `x → f(x)` (`crate::consume`, the one
//! statement of the choice).

use crate::cfg::Cfg;
use crate::consume::Contract;
use crate::error::Error;
use crate::llvm::Function;
use crate::position::Positions;
use crate::pure::fresh_update_op;
use crate::relation::Header;
use crate::unroll::{self, Unrolled};
use crate::walk::{RetVal, Role, Walk, ident, update};
use crate::{bound, parse};
use recant_mir::ir::Module;
use recant_mir::lower::lower;
use recant_mir::wf::{self, Checked, WfError};
use recant_syntax::ast::{Name, Procedure, Program, Stmt, StmtKind, UpdateOp};
use recant_syntax::check::MAIN;
use recant_syntax::span::Span;
use std::collections::BTreeMap;

/// The fuel a lifted program needs: one unit for `main` and one for the
/// loops it holds (they do not nest: a loop inside a loop is unrolled
/// with its outer loop, and an unrolled loop is no loop).
pub const FUEL: u32 = 2;

/// The name of the output variable (`out0`, `out1`, ... for several
/// result words).
pub const OUT: &str = "out";

/// What lifting a function cost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stats {
    /// Instructions in the function's IR (phis and terminators included).
    pub llvm_instructions: usize,
    /// Ancilla variables. Nothing is uncomputed before the copy, so all of
    /// them may hold a word at once there: this is also the peak.
    pub ancillas: usize,
    /// Of those, the loops' state variables.
    pub carried: usize,
    /// Of those, the loops' iteration counters.
    pub counters: usize,
    /// Updates in the compute half (both arms of each `if` counted).
    pub compute: usize,
    /// Updates in the uncompute half: equal to `compute` for `inv(C)`,
    /// fewer for a closed-form erase (`crate::erase`, #762); 0 under the
    /// consuming contract.
    pub uncompute: usize,
    /// R-MIR instructions of the lowered module.
    pub rmir_instructions: usize,
}

/// A lifted function.
#[derive(Clone, Debug)]
pub struct Lifted {
    /// The program as a core syntax tree (one procedure, `main`).
    pub program: Program,
    /// The program in R-MIR.
    pub module: Module,
    /// The width of each input, in store order (the first variables). The
    /// program assumes each input is below `2^width` ([`Lifted::store`]
    /// cuts them).
    pub inputs: Vec<u32>,
    /// The store index of each result word: the outputs after the inputs
    /// (copy contract), or the input variables of the output map
    /// (consuming contract, `crate::consume`).
    pub outputs: Vec<usize>,
    /// The width of each result word.
    pub out_widths: Vec<u32>,
    /// The contract the program meets (`crate::consume`).
    pub contract: Contract,
    /// The program's last half is a closed-form erase (`crate::erase`,
    /// #762) in place of `inv(C)`: still the copy contract.
    pub erased: bool,
    /// What each ancilla holds, in store order (after the output).
    pub roles: Vec<Role>,
    /// The relation at the top of each loop, in the order the loops are
    /// emitted (`crate::relation`).
    pub headers: Vec<Header>,
    /// The loops unrolled, with the iterations each may run
    /// (`crate::unroll`): every loop of the function is one of these or
    /// has a header in [`Lifted::headers`].
    pub unrolled: Vec<Unrolled>,
    /// The pass count of each in-place loop under the entry contract, or
    /// why the lifter states none (`crate::trips`, #440).
    pub trips: Vec<crate::trips::Trip>,
    /// A whole-run pass cap across the in-place loops under the entry
    /// contract, when one holds (`crate::trips::Whole`, #470).
    pub whole: Option<crate::trips::Whole>,
    /// The rule each instruction outside loops is emitted by
    /// (`crate::rules`), by LLVM value: what the structural lift check
    /// matches (recant-smt `lift_struct`).
    pub rules: BTreeMap<String, &'static str>,
    /// The variable of each LLVM value the program holds (its ancilla),
    /// by LLVM value.
    pub values: BTreeMap<String, String>,
    /// The guarded panics of the function (`crate::panic`): each a
    /// precondition of the lift, stated by name, never hidden. The program
    /// has no panic path; on an input that would take one it computes as
    /// if the guard were false.
    pub panics: Vec<crate::panic::Panic>,
    /// The read-only slice parameters given an external capacity
    /// (`crate::slice`): each a precondition `len <= capacity` of the lift,
    /// stated by name, never hidden.
    pub slices: Vec<crate::slice::Slice>,
    /// The costs.
    pub stats: Stats,
    /// The program with the data memory, for a function that touches
    /// arrays (`crate::memory`, `crate::wrap`): then [`Lifted::module`] is
    /// the scalar program on the words it touches.
    pub memory: Option<crate::wrap::Wrapped>,
    /// The pure scalar functions it calls, each lifted once, each after
    /// its own callees (#1026, `crate::scall`): their procedures come
    /// before `main`, their variables after its own.
    pub callees: Vec<crate::scall::Callee>,
}

impl Lifted {
    /// The store index of the output of a one-word program under the copy
    /// contract (the variable after the inputs). It panics on any other
    /// program: a consuming program's results are in input variables and
    /// a program of several words has several outputs ([`Lifted::outputs`]
    /// names them all).
    pub fn out(&self) -> usize {
        assert!(
            self.contract == Contract::Copy && self.outputs.len() == 1,
            "Lifted::out: a one-word copy program only (contract {:?}, {} outputs)",
            self.contract,
            self.outputs.len()
        );
        self.outputs[0]
    }

    /// The start store: the inputs (each cut to its width), then zeros.
    pub fn store(&self, args: &[u32]) -> Vec<u32> {
        let mut s: Vec<u32> = args
            .iter()
            .zip(&self.inputs)
            .map(|(a, w)| a & crate::ops::mask(*w))
            .collect();
        s.resize(self.module.vars.len(), 0);
        s
    }

    /// The lifter's entry contract: per variable, the bits that
    /// [`Lifted::store`] makes 0 for every input (each input's bits at and
    /// above its width, all of every other variable), as
    /// `recant_opt::pipeline::optimize_under` reads it. It is the
    /// complement of the start store from all-ones inputs.
    pub fn contract(&self) -> Vec<u32> {
        let ones = vec![u32::MAX; self.inputs.len()];
        self.store(&ones).iter().map(|w| !w).collect()
    }

    /// The checked R-MIR module, for `recant_mir::interp::run` (`lift`
    /// already checked it once).
    pub fn checked(&self) -> Result<Checked<'_>, Vec<WfError>> {
        wf::check(&self.module)
    }
}

/// The most instructions (phis and terminators counted) an unrolled
/// function may have: the stated relation holds every store variable at
/// every iteration's top, so its size grows with the square of the
/// unrolling's (the crate README gives the suite's `gcd` with both loops
/// unrolled, refused by it). It is 7,000, not 4,000, for `poly1305::mac`
/// at Baseline A's 34-byte message (#962 S5): its three block iterations
/// and each one's byte loop unroll to 6,796 instructions (2,582 at 16
/// bytes); `gaps::refused_nested`'s 7,991 stay refused.
pub const MAX_UNROLLED: usize = 7_000;

/// What the bound rules are, for a refusal (`crate::bound`).
const RULES: &str = "a constant trip count, a word shifted to zero, a Newton step for the square root, a Euclid step, or a counter up to a slice length";

/// Lift function `@name` of the LLVM IR text `ir`. Loops of more than one
/// block are unrolled; a loop of one block is lifted in place, or unrolled
/// when it is not in place (`crate::unroll`).
pub fn lift(ir: &str, name: &str) -> Result<Lifted, Error> {
    lift_with(ir, name, &[])
}

/// [`lift`] under the copy contract always (`crate::consume`).
pub fn lift_copy(ir: &str, name: &str) -> Result<Lifted, Error> {
    lift_copy_with(ir, name, &[])
}

/// [`lift`], placing each named read-only slice parameter at its given
/// capacity (`crate::slice`).
pub fn lift_with(ir: &str, name: &str, slices: &[(&str, u32)]) -> Result<Lifted, Error> {
    let g = crate::gate_text::gate(ir).map_err(|e| crate::gate_text::error(name, e))?;
    lift_as(&g, name, slices, Contract::Consume)
}

/// [`lift_copy`], placing each named read-only slice parameter at its
/// given capacity (`crate::slice`).
pub fn lift_copy_with(ir: &str, name: &str, slices: &[(&str, u32)]) -> Result<Lifted, Error> {
    let g = crate::gate_text::gate(ir).map_err(|e| crate::gate_text::error(name, e))?;
    lift_as(&g, name, slices, Contract::Copy)
}

/// Lift function `@name` of the gated IR `gated` ([`crate::gate`]).
pub fn lift_gated(gated: &crate::Gated<'_>, name: &str) -> Result<Lifted, Error> {
    lift_as(gated, name, &[], Contract::Consume)
}

/// [`lift_gated`] under the copy contract always (`crate::consume`).
pub fn lift_copy_gated(gated: &crate::Gated<'_>, name: &str) -> Result<Lifted, Error> {
    lift_as(gated, name, &[], Contract::Copy)
}

/// [`lift_gated`], placing each named read-only slice parameter at its given
/// capacity (`crate::slice`).
pub fn lift_with_gated(
    gated: &crate::Gated<'_>,
    name: &str,
    slices: &[(&str, u32)],
) -> Result<Lifted, Error> {
    lift_as(gated, name, slices, Contract::Consume)
}

/// [`lift_copy_gated`], placing each named read-only slice parameter at its
/// given capacity (`crate::slice`).
pub fn lift_copy_with_gated(
    gated: &crate::Gated<'_>,
    name: &str,
    slices: &[(&str, u32)],
) -> Result<Lifted, Error> {
    lift_as(gated, name, slices, Contract::Copy)
}

/// [`lift_gated`], consuming the inputs when `most` is [`Contract::Consume`]
/// and the function qualifies (`crate::consume`).
fn lift_as(
    gated: &crate::Gated<'_>,
    name: &str,
    slices: &[(&str, u32)],
    most: Contract,
) -> Result<Lifted, Error> {
    lift_in(gated, (name, slices), most, &[])
}

/// [`lift_as`] with the lifts of `stack` under way (`crate::scall_module`).
fn lift_in(
    gated: &crate::Gated<'_>,
    (name, slices): (&str, &[(&str, u32)]),
    most: Contract,
    stack: &[String],
) -> Result<Lifted, Error> {
    let f = parse::function_with_gated(gated, name, slices)?;
    let lift = |c: &str, s: &[String]| lift_in(gated, (c, &[]), Contract::Copy, s);
    let callees = crate::scall_module::callees(&f, stack, &lift)?;
    let pos = Positions::of(gated.ir());
    let mut plan = Vec::new();
    // the loops of more than one block, the outermost first: unrolling a
    // loop makes copies of the loops inside it loops of the result
    let mut g = f.clone();
    while let Some(lp) = unroll::outermost(&g)? {
        let block = g.blocks[lp.header].label.clone();
        let (times, steps) = bound::bound(&g, &lp).ok_or_else(|| Error::Unstructured {
            func: f.name.clone(),
            msg: format!(
                "a loop of more than one block (`%{}` jumps back to `%{block}`) with no trip-count bound the lifter can state ({RULES})",
                unroll::latch_label(&g, &lp)
            ),
        })?;
        g = unroll::unroll(&g, &lp, times)?;
        sized(&g, &f.name)?;
        plan.push(Unrolled {
            block,
            times,
            steps,
        });
    }
    loop {
        let mut g = f.clone();
        for u in &plan {
            g = unroll::unroll(&g, &unroll::find(&g, &u.block)?, u.times)?;
        }
        // the instructions of each attempt, unrolled, charged once
        // (recant-meter, scripts/ship/tiers.md); an attempt past the size
        // limit lifts nothing
        let insts = sized(&g, &f.name)?;
        recant_meter::charge(recant_meter::Unit::Lift, insts as u64);
        let walk = |preserve: bool, down: Option<(String, String)>| {
            build((&pos, &callees), &g, plan.clone(), most, (preserve, down))
        };
        let (e, at) = match walk(false, None) {
            // (erased here when the first walk changed no input:
            // `crc32::checksum`'s slice loop then counts down)
            Ok((l, false)) => return Ok(countdown(l, insts, |d| walk(false, Some(d)))),
            // the walk again with the inputs kept (`crate::erase`), charged
            // once more; any failure keeps the first walk's `inv(C)`
            Ok((l, true)) => {
                recant_meter::charge(recant_meter::Unit::Lift, insts as u64);
                return Ok(match walk(true, None) {
                    Ok((kept, _)) if kept.erased => countdown(kept, insts, |d| walk(true, Some(d))),
                    _ => l,
                });
            }
            Err(failed) => failed,
        };
        let (Error::NotInPlace { func, line, msg }, Some(b)) = (&e, at) else {
            return Err(e);
        };
        // the loop that failed, and every other copy of its LLVM block
        // that is a loop not yet unrolled: the copies are one loop renamed,
        // so each would fail in place alike
        let base = unroll::original(&g.blocks[b].label).to_string();
        let mut found = false;
        for lp in unroll::loops(&g)? {
            let block = g.blocks[lp.header].label.clone();
            if unroll::original(&block) != base || plan.iter().any(|u| u.block == block) {
                continue;
            }
            let Some((times, steps)) = bound::bound(&g, &lp) else {
                return Err(Error::NotInPlace {
                    func: func.clone(),
                    line: *line,
                    msg: format!(
                        "{msg}, and it has no trip-count bound the lifter can state ({RULES})"
                    ),
                });
            };
            found = true;
            plan.push(Unrolled {
                block,
                times,
                steps,
            });
        }
        if !found {
            return Err(Error::NotInPlace {
                func: func.clone(),
                line: *line,
                msg: format!(
                    "{msg}, and it has no trip-count bound the lifter can state ({RULES})"
                ),
            });
        }
    }
}

/// `l` in the countdown form (#787, `crate::inplace`) when it is an erased
/// slice loop: the walk again by `walk` with the loop's counter phi and
/// length, charged once more; any failure keeps `l`.
fn countdown<E>(
    l: Lifted,
    insts: usize,
    walk: impl FnOnce((String, String)) -> Result<(Lifted, bool), E>,
) -> Lifted {
    let form = l.trips.first().and_then(|t| t.passes.as_ref().ok());
    let Some(crate::trips::Form::SliceLen { phi, len, .. }) = form.map(|c| &c.form) else {
        return l;
    };
    if !l.erased {
        return l;
    }
    recant_meter::charge(recant_meter::Unit::Lift, insts as u64);
    match walk((phi.clone(), len.clone())) {
        Ok((down, _)) if down.erased => down,
        _ => l,
    }
}

/// The instructions of the unrolled function `g` (phis and terminators
/// counted), or its refusal past [`MAX_UNROLLED`].
fn sized(g: &Function, func: &str) -> Result<usize, Error> {
    let insts: usize = g
        .blocks
        .iter()
        .map(|b| b.phis.len() + b.insts.len() + 1)
        .sum();
    if insts > MAX_UNROLLED {
        return Err(Error::Unstructured {
            func: func.to_string(),
            msg: format!(
                "the unrolled function has {insts} instructions, more than the lifter's limit of {MAX_UNROLLED}"
            ),
        });
    }
    Ok(insts)
}

/// Lift `f`, whose loops in `unrolled` are unrolled already, keeping the
/// inputs when `preserve` (`crate::erase`) and emitting the slice loop of
/// `down` (its counter phi and length) in the countdown form
/// (`crate::inplace`); whether a walk with the inputs kept may erase it,
/// or on a failure the loop block whose in-place lift failed, if one did.
fn build(
    (pos, callees): (&Positions, &[crate::scall::Callee]),
    f: &Function,
    unrolled: Vec<Unrolled>,
    most: Contract,
    (preserve, down): (bool, Option<(String, String)>),
) -> Result<(Lifted, bool), (Error, Option<usize>)> {
    let cfg = Cfg::new(f).map_err(|e| (e, None))?;
    let inputs: Vec<String> = f
        .params
        .iter()
        .enumerate()
        .map(|(i, (p, _))| format!("in{i}_{}", ident(p)))
        .collect();
    let mut w = Walk::new(f, cfg, &inputs);
    w.copies = crate::scall_module::copies(callees);
    w.at = pos;
    w.preserve_inputs = preserve;
    w.down = down;
    w.iterations = unrolled
        .iter()
        .flat_map(|u| {
            (0..u.times).map(move |j| (unroll::copy_label(&u.block, j), (u.block.clone(), j)))
        })
        .collect();
    let mut compute = match &f.memory {
        Some(m) => crate::store::fill(m, &inputs[inputs.len() - m.words.len()..]),
        None => Vec::new(),
    };
    // each filled input then holds its shadow's old word, no LLVM value
    // (a loop's relation must not state it, #403)
    for s in &compute {
        if let recant_syntax::ast::StmtKind::Mem { x, .. } = &s.kind {
            w.path.lost(&x.text);
        }
    }
    compute.extend(w.region(0, None).map_err(|e| (e, w.retry.get()))?);
    crate::slice::check_bounds(f).map_err(|e| (e, None))?;
    let ret = w
        .ret
        .take()
        .ok_or_else(|| (Error::Internal("no return".to_string()), None))?;
    // a written array's results are copied from its shadow, not returned
    // (`crate::store`): only the copy contract
    let written = f
        .memory
        .as_ref()
        .filter(|m| m.arrays.iter().any(|a| a.shadow.is_some()));
    let consume = match (most, written) {
        (Contract::Consume, None) if callees.is_empty() => {
            crate::consume::outputs(&w, &inputs, &ret)
        }
        _ => None,
    };
    let results = f.rets.len();
    let outs: Vec<String> = match (&consume, results) {
        (Some(_), _) => Vec::new(),
        (None, 1) => vec![OUT.to_string()],
        (None, k) => (0..k).map(|j| format!("{OUT}{j}")).collect(),
    };
    let mut copies = Vec::new();
    if consume.is_none() {
        let n = written.map_or(ret.len(), |m| crate::store::returned(m, ret.len()));
        let mut ret = ret.into_iter();
        for (j, o) in outs.iter().enumerate() {
            let copy =
                written.and_then(|m| j.checked_sub(n).and_then(|j| crate::store::copy(m, j, o)));
            let s = match copy {
                Some(s) => s,
                None => match ret.next().ok_or_else(|| {
                    (
                        Error::Internal("fewer return operands than results".into()),
                        None,
                    )
                })? {
                    RetVal::Expr(expr) => {
                        let op = fresh_update_op(&expr);
                        update(op, o, expr)
                    }
                    RetVal::Load { base, len, idx } => crate::rules::load(o, (base, len), idx),
                },
            };
            copies.push(w.at.place(s, w.ret_line));
        }
    }
    let consuming = consume.is_some();
    let (contract, outputs) = match consume {
        Some(map) => (Contract::Consume, map),
        None => (
            Contract::Copy,
            (0..outs.len()).map(|j| inputs.len() + j).collect(),
        ),
    };
    let name_of = |t: &str| Name {
        text: t.to_string(),
        span: Span::default(),
    };
    let store: Vec<&str> = inputs
        .iter()
        .chain(&outs)
        .map(String::as_str)
        .chain(w.ancillas.iter().map(|(v, _)| v.as_str()))
        .collect();
    // each callee's variables and procedure (`crate::scall_module`): the
    // relations state the whole store
    let (their, mut procs) = crate::scall_module::procs(callees);
    let all: Vec<&str> = store
        .iter()
        .copied()
        .chain(their.iter().map(String::as_str))
        .collect();
    let headers: Vec<_> = w.tops.iter().map(|t| t.header(&all)).collect();
    let trips = crate::trips::state(f, &headers);
    let whole = crate::trips::whole(f, &trips);
    let one = crate::erase::eligible(f, w.tops.len(), &trips)
        .filter(|_| unrolled.is_empty() && callees.is_empty());
    let erase = match (consuming, one) {
        (false, Some(trip)) => crate::erase::build(&crate::erase::Input {
            params: f.params.iter().map(|(p, _)| p.clone()).collect(),
            inputs: &inputs,
            outs: &outs,
            ancillas: &w.ancillas,
            compute: &compute,
            copies: &copies,
            trip,
        }),
        _ => None,
    };
    if preserve && erase.is_none() {
        return Err((Error::Internal("no closed-form erase".into()), None));
    }
    let again = !preserve
        && erase.is_none()
        && one.is_some()
        && !consuming
        && crate::erase::writes_input(&compute, &inputs);
    let erased = erase.is_some();
    let uncompute = match (erase, consuming) {
        (Some(e), _) => e,
        (None, false) => invert(&compute).map_err(|e| (Error::Internal(e), None))?,
        (None, true) => Vec::new(),
    };
    let mut body = compute.clone();
    body.extend(copies);
    body.extend(uncompute.iter().cloned());
    let vars: Vec<Name> = all.iter().copied().map(name_of).collect();
    procs.push(Procedure {
        name: Name {
            text: MAIN.to_string(),
            span: pos.line(f.line),
        },
        body,
        span: Span::default(),
    });
    let program = Program {
        vars,
        procs,
        span: Span::default(),
    };
    let module = lower(&program).map_err(|d| (Error::Internal(format!("{d:?}")), None))?;
    if let Err(e) = wf::check(&module) {
        return Err((Error::Internal(format!("{e:?}")), None));
    }
    let count = |r: Role| w.ancillas.iter().filter(|(_, x)| *x == r).count();
    let stats = Stats {
        llvm_instructions: f.instructions,
        ancillas: w.ancillas.len(),
        carried: count(Role::Carried),
        counters: count(Role::Counter),
        compute: updates(&compute),
        uncompute: updates(&uncompute),
        rmir_instructions: module.main.blocks.iter().map(|b| b.body.len()).sum(),
    };
    let mut l = Lifted {
        program,
        module,
        inputs: f.params.iter().map(|(_, w)| (*w).min(32)).collect(),
        outputs,
        out_widths: f.rets.clone(),
        contract,
        erased,
        roles: w.ancillas.iter().map(|(_, r)| *r).collect(),
        headers,
        unrolled,
        trips,
        whole,
        rules: w.rules.clone(),
        values: w
            .var_of
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        panics: f.panics.clone(),
        slices: f.slices.clone(),
        stats,
        memory: None,
        callees: callees.to_vec(),
    };
    if let Some(m) = f.memory.clone() {
        l.memory = Some(crate::wrap::wrap(&l, m).map_err(|e| (Error::Internal(e), None))?);
    }
    Ok((l, again))
}

/// The inverse of a statement list (core.bend `inv`): the inverted
/// statements in reverse order. A burn has none: its inverse stops with
/// `SHorizon` (core.bend `SUnburn`), and the surface language has no form
/// for it, so a list with a burn is an error (the lifter emits no burn).
pub fn invert(body: &[Stmt]) -> Result<Vec<Stmt>, String> {
    body.iter().rev().map(invert_stmt).collect()
}

fn invert_stmt(s: &Stmt) -> Result<Stmt, String> {
    let kind = match &s.kind {
        StmtKind::Update { op, x, e } => StmtKind::Update {
            op: match op {
                UpdateOp::Add => UpdateOp::Sub,
                UpdateOp::Sub => UpdateOp::Add,
                UpdateOp::Xor => UpdateOp::Xor,
                UpdateOp::Rotl => UpdateOp::Rotr,
                UpdateOp::Rotr => UpdateOp::Rotl,
            },
            x: x.clone(),
            e: e.clone(),
        },
        StmtKind::If { c, t, f, d } => StmtKind::If {
            c: d.clone(),
            t: invert(t)?,
            f: invert(f)?,
            d: c.clone(),
        },
        StmtKind::Loop { a, b, r, c } => StmtKind::Loop {
            a: c.clone(),
            b: invert(b)?,
            r: invert(r)?,
            c: a.clone(),
        },
        StmtKind::Call(p) => StmtKind::Uncall(p.clone()),
        StmtKind::Uncall(p) => StmtKind::Call(p.clone()),
        StmtKind::Park { z, x } => StmtKind::Wake {
            z: *z,
            x: x.clone(),
        },
        StmtKind::Wake { z, x } => StmtKind::Park {
            z: *z,
            x: x.clone(),
        },
        // a memory access is its own inverse
        k @ (StmtKind::Skip | StmtKind::Swap(..) | StmtKind::Mem { .. }) => k.clone(),
        StmtKind::Burn(x) => {
            return Err(format!(
                "`burn {}` has no inverse statement: its inverse stops with SHorizon",
                x.text
            ));
        }
    };
    Ok(Stmt { kind, span: s.span })
}

/// The updates of a statement list, the bodies of `if`s and loops
/// included.
fn updates(body: &[Stmt]) -> usize {
    body.iter()
        .map(|s| match &s.kind {
            StmtKind::Update { .. } => 1,
            StmtKind::If { t, f, .. } => updates(t) + updates(f),
            StmtKind::Loop { b, r, .. } => updates(b) + updates(r),
            _ => 0,
        })
        .sum()
}

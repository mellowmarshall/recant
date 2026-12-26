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

use crate::consume::Contract;
use crate::error::Error;
use crate::llvm::Function;
use crate::parse;
use crate::relation::Header;
use crate::unroll::{self, Unrolled};
use crate::walk::Role;
use recant_ast::ast::{Program, Stmt, StmtKind, UpdateOp};
use recant_mir::ir::Module;
use std::collections::{BTreeMap, BTreeSet};

#[path = "embed_plan.rs"]
mod plan;
#[path = "embed_store.rs"]
mod store;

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
    /// The guarded panics of the function (`crate::panic`).
    pub panics: Vec<crate::panic::Panic>,
    /// Whether the local panic paths stop with an assertion.
    pub guarded_panics: bool,
    /// The slice parameters given an external capacity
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

/// The most instructions (phis and terminators counted) an unrolled
/// function may have: the stated relation holds every store variable at
/// every iteration's top, so its size grows with the square of the
/// unrolling's (the crate README gives the suite's `gcd` with both loops
/// unrolled, refused by it). It is 7,000, not 4,000, for `poly1305::mac`
/// at Baseline A's 34-byte message (#962 S5): its three block iterations
/// and each one's byte loop unroll to 6,796 instructions (2,582 at 16
/// bytes); `gaps::refused_nested`'s 7,991 stay refused.
pub const MAX_UNROLLED: usize = 7_000;

/// [`MAX_UNROLLED`] for a function read with each `i128` value as four
/// words (`crate::wide128`, #1211), where each `i128` line is up to 20
/// lines of 32-bit words: `q16::isqrt`'s two loops, inlined into
/// `q16::sqrt_round` and `q16::sqrt`, each shift a four-word value to 0
/// by 2 bits (65 iterations, `crate::bound_wide`), and unroll to 9,344
/// and 9,398 instructions. A function of 32-bit words keeps
/// [`MAX_UNROLLED`].
pub const MAX_UNROLLED_WIDE: usize = 10_000;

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

/// [`lift`], placing each named slice parameter at its given
/// capacity (`crate::slice`).
pub fn lift_with(ir: &str, name: &str, slices: &[(&str, u32)]) -> Result<Lifted, Error> {
    let g = crate::gate_text::gate(ir).map_err(|e| crate::gate_text::error(name, e))?;
    lift_as(&g, name, slices, Contract::Consume)
}

/// [`lift_copy`], placing each named slice parameter at its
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

/// [`lift_gated`], placing each named slice parameter at its given
/// capacity (`crate::slice`).
pub fn lift_with_gated(
    gated: &crate::Gated<'_>,
    name: &str,
    slices: &[(&str, u32)],
) -> Result<Lifted, Error> {
    lift_as(gated, name, slices, Contract::Consume)
}

/// [`lift_copy_gated`], placing each named slice parameter at its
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

/// Lift a single stratified layer of a bounded self-recursive function.
pub(crate) fn attempt_layer(
    f: &Function,
    keep: &BTreeSet<String>,
    ctx: (&crate::position::Positions, &[crate::scall::Callee]),
    most: Contract,
    guarded: bool,
    ranges: &crate::bound_facts::Ranges,
) -> Result<Lifted, Error> {
    plan::attempt(f, keep, ctx, most, guarded, ranges, &[]).map_err(|(e, _)| e)
}

/// [`lift_as`] with the lifts of `stack` under way (`crate::scall_module`).
fn lift_in(
    gated: &crate::Gated<'_>,
    (name, slices): (&str, &[(&str, u32)]),
    most: Contract,
    stack: &[String],
) -> Result<Lifted, Error> {
    let (f, counted, guard_stack_panics) = parse::planned(gated, name, slices)?;
    let guard_local = !stack.is_empty() || (guard_stack_panics && f.memory.is_none());
    let ranges = gated
        .index()
        .lines()
        .get(f.line.saturating_sub(1))
        .map_or_else(Default::default, |l| crate::bound_facts::parse_ranges(l));
    let lift = |c: &str, s: &[String]| lift_in(gated, (c, &[]), Contract::Copy, s);
    if crate::recur::is_self_recursive(&f, stack)
        && let Some(depth) = crate::recur::depth_bound(&f, &ranges)
    {
        let non_self = crate::scall_module::non_self_callees(&f, stack, &lift)?;
        let guarded = !f.panics.is_empty()
            && (guard_local || non_self.iter().any(|c| !c.lifted.panics.is_empty()));
        if guarded && !unroll::loops(&f)?.is_empty() {
            return Err(Error::Unstructured {
                func: f.name.clone(),
                msg: "a scalar panic assertion in a function with a loop".into(),
            });
        }
        return crate::recur::lift(&f, depth, &ranges, gated.positions(), &non_self, guarded);
    }
    let callees = crate::scall_module::callees(&f, stack, &lift)?;
    let guarded = !f.panics.is_empty()
        && (guard_local || callees.iter().any(|c| !c.lifted.panics.is_empty()));
    if guarded && !unroll::loops(&f)?.is_empty() {
        return Err(Error::Unstructured {
            func: f.name.clone(),
            msg: "a scalar panic assertion in a function with a loop".into(),
        });
    }
    let pos = gated.positions();
    let run = |f: &Function, keep: &BTreeSet<String>| {
        plan::attempt(f, keep, (pos, &callees), most, guarded, &ranges, &counted)
    };
    match run(&f, &BTreeSet::new()) {
        Err((e, true)) if counted.is_empty() => match crate::store_loop::looped(&f)? {
            Some((g, keep)) => run(&g, &keep).map_err(|(e, _)| e),
            None => Err(e),
        },
        r => r.map_err(|(e, _)| e),
    }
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
        k @ (StmtKind::Skip | StmtKind::Swap(..) | StmtKind::Mem { .. }) => k.clone(),
        StmtKind::InExch(_) | StmtKind::InEnd(_) | StmtKind::OutCommit(_) => {
            return Err("an I/O horizon has no inverse statement".into());
        }
        StmtKind::Burn(x) => {
            return Err(format!(
                "`burn {}` has no inverse statement: its inverse stops with SHorizon",
                x.text
            ));
        }
    };
    Ok(Stmt { kind, span: s.span })
}

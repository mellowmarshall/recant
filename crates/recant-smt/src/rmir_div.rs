//! A division chain run as its effect (#548). Trusted code.
//!
//! The lifter emits a `w`-bit `udiv` or `urem` by a divisor that is not
//! one expression as a restoring chain on two scratch ancillas (crate
//! README, The division chain): the load `R ^= a`, then for each bit `i`
//! from `w - 1` down the carry `Q ^= c_i` and the take `R -= t_i`. Z3
//! decides no query that links such a chain at 32 bits to `bvudiv` or
//! `bvurem` (`lift-sim` of `adler32` and `ops_divide` on RV32IM, and of
//! the host's `adler32` at capacity 2 and 3, are undecided). The
//! structural check proves the chain by lemmas; this module lets the run
//! encoders ([`crate::rmir`]'s `Body`, so every `lift-sim` segment and
//! both halves of the whole-run `lift`) use what those lemmas prove.
//!
//! **The instance and its lemmas come from one call.** The structural
//! check ([`crate::lift_struct::check`]) matches each division instruction
//! to its rule by [`crate::lift_rules::matched`], which builds the chain
//! of the instance with [`crate::lift_div::chain`] (the template, on
//! placeholders). From that one `Matched` value it checks the program's
//! statements (`lift_struct_match`: the steps renamed onto the operands'
//! reads and two fresh scratch ancillas) and builds the instance's lemmas
//! ([`crate::lift_rules::lemmas`], [`crate::lift_div::lemmas`]: one step
//! lemma per bit, the floor lemmas and the end lemma). It keeps both as a
//! [`Chain`].
//!
//! **The matcher is equality with the generator.** [`Chains::of`] lowers
//! each chain's statements with the lifter's lowering
//! ([`recant_mir::lower::lower`], on a program of the same store
//! variables whose `main` is the chain and one more statement that reads
//! the divisor), and reads each instruction by store variable (a value is
//! the variable whose place it holds: [`var_level`]). An encoder takes a
//! run of `1 + 2w` instructions (`1 + 2 bits` for a chain of fewer steps)
//! of a block as a chain only when they are
//! equal, instruction by instruction, to one lowered chain, read by store
//! variable the same way. So the code an effect stands for is exactly the
//! code the attached lemmas are about. Anything else is encoded as before.
//!
//! **The effect.** With `a` and `b` the dividend's and the divisor's
//! words and `R0`, `Q0` the scratch words where the chain starts, and
//! `g = (b != 0) and (a, b < 2^w) and (R0 = Q0 = 0)`, the last carry's
//! word is `ite(g, zext(udiv_w(a, b)), chainQ)` and the last take's
//! `ite(g, zext(urem_w(a, b)), chainR)`, `chainQ` and `chainR` the words
//! the chain's own instructions give. Outside `g` the chain's terms stay,
//! so the encoding is exact. Every word before them is the chain's own.
//!
//! **Why it holds** (the argument, written once). Under `g`:
//! 1. each step lemma `i/w` of the instance (proved by Z3) gives, from
//!    the remainder of the bits above `i` and the floor at `i`, the
//!    quotient's bit `i` and the remainder of the bits so far; each floor
//!    lemma gives the floor one bit up;
//! 2. composed by the induction over the steps, top down from the load
//!    (`R = a`, `Q = 0`), after the last step `R` is the Euclid remainder
//!    `r` and `Q` the Euclid quotient `q` of `a` by `b` (`a = q*b + r`,
//!    `r < b`). This composition is trusted reasoning: it is
//!    [`crate::lift_div`]'s argument (its module documentation), the one
//!    `lift-struct` rests on;
//! 3. for `b != 0` the Euclid pair is unique, so `q` and `r` are SMT-LIB's
//!    `bvudiv` and `bvurem` of `a` and `b` at width `w`. This is trusted
//!    reasoning too (the reading of `crate::llvm_bv::euclid`), pinned by
//!    the test `the_euclid_reading_is_smtlib_division_at_8_bits`.
//!
//! **A chain of fewer steps** (#797): by a constant `c`, the lifter may
//! emit only the steps of bits `bits - 1` down to 0 (`bits < w`), which
//! the structural check takes under its own dividend bound
//! ([`crate::lift_div::chosen`]). Such a chain's code is `1 + 2 bits`
//! instructions, and its guard also states `a <= A'`, `A' = min(2^w - 1,
//! c 2^bits - 1)` ([`crate::lift_div::canonical_bound`]): then the
//! instance's top lemma gives `P_bits = 0` (the quotient has no bit from
//! `bits` up), and the induction runs from the load down as above. The
//! guard takes no bound on trust: where the encoder cannot show `a <= A'`
//! the chain's own terms stay. `lift-sim` states the bounds it needs at
//! loop tops and claims each at every arrival there
//! ([`crate::sim_lift_div`]), so it adds no trust; the bound the
//! structural check uses is its own static analysis
//! ([`crate::llvm_div_bound`]).
//!
//! A certificate whose encoding used an effect carries the instance's
//! lemmas ([`Chains::lemmas`], [`crate::cert::Certificate::lemmas`]): it
//! is proved only when each of them is proved in the same run. Its query
//! holds [`MARK`]; only such a query's abstract form makes divisions
//! uninterpreted ([`crate::smtlib::abstract_products`]).

use crate::cert::Certificate;
use crate::lift_struct::check;
use crate::llvm_ir::{Func, Kind};
use crate::rmir::{Enc, EncodeError, Run, Start, Target};
use crate::rmir_block::{Slots, advance};
use crate::rmir_state::Side;
use crate::rmir_word::Words;
use crate::smtlib::{Script, Sort, and, app, eq, extract, lit, not, zext};
use recant_ast::ast::{Expr, Name, Procedure, Program, Stmt, StmtKind, UpdateOp};
use recant_lift::Lifted;
use recant_mir::ir::{Dir, Expr as IExpr, Instr, Value};
use recant_mir::wf::Checked;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};

/// The comment of a query whose encoding ran a division chain as its
/// effect.
pub const MARK: &str = "division chains run as their effect, with their lemmas (rmir_div)";

/// A division chain the structural check matched: its statements (the
/// load, then each bit's carry and take) on the program's variables, its
/// divisor, its width, and its instance's lemmas.
#[derive(Clone, Debug)]
pub struct Chain {
    /// The load and the steps.
    pub steps: Vec<Stmt>,
    /// The divisor, as the steps read it.
    pub divisor: Expr,
    /// The width `w`.
    pub width: u32,
    /// The steps: `w`, or fewer by a constant under a dividend bound.
    pub bits: u32,
    /// The instance's `lift-div` lemmas.
    pub lemmas: Vec<Certificate>,
}

/// A chain lowered and read by store variable.
#[derive(Debug)]
struct Lowered {
    code: Vec<Instr>,
    divisor: IExpr,
    r: usize,
    q: usize,
    width: u32,
    /// `A'` of a chain of fewer than `width` steps (its guard's bound).
    top: Option<u32>,
    lemmas: Vec<Certificate>,
}

/// The chains of one lifted function, and which an encoder ran as their
/// effect; with the two-word and four-word groups it may run as theirs
/// ([`crate::rmir_wide`]).
#[derive(Debug)]
pub struct Chains {
    list: Vec<Lowered>,
    used: RefCell<BTreeSet<usize>>,
    runs: Cell<usize>,
    words: Cell<usize>,
    wide: Option<crate::rmir_wide::Groups>,
}

impl Chains {
    /// The chains of the lift `l` of `f`, and its word groups: none when
    /// `f` has neither a `udiv` or `urem` nor a group, when the
    /// structural check refuses the lift, or when it matched no chain and
    /// kept no group.
    pub fn of(f: &Func, l: &Lifted) -> Option<Chains> {
        let divides = f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .any(|i| matches!(&i.kind, Kind::Bin { op, .. } if op == "udiv" || op == "urem"));
        if !divides && f.wide.is_empty() && f.groups.is_empty() {
            return None;
        }
        let found = check(f, l).ok()?;
        let wide = crate::rmir_wide::Groups::of(f, l, &found);
        let mut list: Vec<Lowered> = Vec::new();
        for c in found.chains.into_iter().filter(|_| divides) {
            if let Some(x) = lowered(&l.program, c)
                && !list.iter().any(|y| y.code == x.code)
            {
                list.push(x);
            }
        }
        (!list.is_empty() || wide.is_some()).then(|| Chains {
            list,
            used: RefCell::default(),
            runs: Cell::new(0),
            words: Cell::new(0),
            wide,
        })
    }

    /// The two-word and four-word groups an encoder may run as their effect.
    pub fn wide(&self) -> Option<&crate::rmir_wide::Groups> {
        self.wide.as_ref()
    }

    /// The chain whose code starts at instruction `j` of a block whose
    /// instructions read by store variable are `code`.
    pub(crate) fn at(&self, code: &[Option<Instr>], j: usize) -> Option<usize> {
        self.list.iter().position(|c| {
            code.get(j..j + c.code.len())
                .is_some_and(|got| got.iter().zip(&c.code).all(|(g, w)| g.as_ref() == Some(w)))
        })
    }

    /// The effect of chain `k`, starting at its load `load` with the live
    /// words `words` and each store variable's value `slots`.
    pub(crate) fn start(
        &self,
        k: usize,
        s: &mut Script,
        words: &Words,
        slots: &[Value],
        (j, load): (usize, &Instr),
    ) -> Result<Effect, EncodeError> {
        let c = &self.list[k];
        let Instr::Update { e, .. } = load else {
            return Err(EncodeError::Malformed {
                proc: words.proc.to_string(),
                msg: "a division chain's load is not an update".into(),
            });
        };
        let divisor =
            mapped(&c.divisor, &|v| slots.get(v.0 as usize).copied()).ok_or_else(|| {
                EncodeError::Malformed {
                    proc: words.proc.to_string(),
                    msg: "a division chain's divisor reads no live value".into(),
                }
            })?;
        let a = words.expr(e)?;
        let b = words.expr(&divisor)?;
        let r0 = words.read(slots[c.r])?;
        let q0 = words.read(slots[c.q])?;
        let w = c.width;
        let g = s.define(
            "g",
            Sort::Bool,
            &guard_under(w, c.top, (&a, &b), (&r0, &q0)),
        );
        let of = |op: &str| match w {
            32 => app(op, &[&a, &b]),
            _ => zext(
                32 - w,
                &app(op, &[&extract(w - 1, 0, &a), &extract(w - 1, 0, &b)]),
            ),
        };
        let end = j + c.code.len();
        let wraps = vec![
            (end - 2, (g.clone(), of("bvudiv"))),
            (end - 1, (g, of("bvurem"))),
        ];
        Ok(Effect::new(k, wraps, end, By::Chain))
    }

    /// A word of chain `k` was defined as its effect: the chain's lemmas
    /// are the certificate's.
    pub(crate) fn mark(&self, k: usize) {
        self.used.borrow_mut().insert(k);
        self.words.set(self.words.get() + 1);
    }

    /// How many chain occurrences ran as their effect, both words wrapped.
    pub fn runs(&self) -> usize {
        self.runs.get()
    }

    /// How many words were defined as a chain's effect.
    pub fn words(&self) -> usize {
        self.words.get()
    }

    /// How many chains the structural check matched (distinct code).
    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// Whether there is none (a lift with word groups only).
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Did an encoder run a chain as its effect?
    pub fn used(&self) -> bool {
        !self.used.borrow().is_empty()
    }

    /// Did an encoder run a word group as its effect?
    pub fn wide_used(&self) -> bool {
        self.wide.as_ref().is_some_and(|w| w.used())
    }

    /// The lemmas of the chains run as their effect, then the structural
    /// check's when a group ran as its effect, one per distinct query.
    pub fn lemmas(&self) -> Vec<Certificate> {
        let mut out: Vec<Certificate> = Vec::new();
        let chains = self.used.borrow();
        let chains = chains.iter().flat_map(|k| &self.list[*k].lemmas);
        let wide = self.wide.iter().filter(|w| w.used());
        for c in chains.chain(wide.flat_map(|w| w.lemmas())) {
            if !out.iter().any(|o| o.query == c.query) {
                out.push(c.clone());
            }
        }
        out
    }
}

/// The guard of a `w`-bit chain's effect: the divisor `b` is not 0, the
/// dividend `a` and `b` are below `2^w`, and the scratch words `r0`, `q0`
/// where it starts are 0 (the lemmas' and the induction's premises).
pub fn guard(w: u32, ab: (&str, &str), r0q0: (&str, &str)) -> String {
    guard_under(w, None, ab, r0q0)
}

/// [`guard`] of a chain of fewer than `w` steps whose dividend must be at
/// most `top` (`A'`, the top lemma's premise), stated last; `None`: the
/// whole chain's guard.
pub fn guard_under(
    w: u32,
    top: Option<u32>,
    (a, b): (&str, &str),
    (r0, q0): (&str, &str),
) -> String {
    let mut g = vec![not(&eq(b, &lit(32, 0)))];
    if w < 32 {
        g.push(app("bvult", &[a, &lit(32, 1 << w)]));
        g.push(app("bvult", &[b, &lit(32, 1 << w)]));
    }
    g.push(eq(r0, &lit(32, 0)));
    g.push(eq(q0, &lit(32, 0)));
    if let Some(t) = top {
        g.push(app("bvule", &[a, &lit(32, u64::from(t))]));
    }
    and(&g)
}

/// What an [`Effect`] runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum By {
    /// A division chain.
    Chain,
    /// A word group's walk ([`crate::rmir_wide`]).
    Group,
    /// A word group's walk undone.
    Undo,
}

/// One chain's effect while an encoder runs it: at the last carry and the
/// last take, the term that wraps the word they define; or a word group
/// walk's, or its undoing's ([`By`]).
pub(crate) struct Effect {
    k: usize,
    wraps: Vec<(usize, (String, String))>,
    end: usize,
    made: usize,
    by: By,
}

impl Effect {
    /// The effect of chain (or group walk) `k`: its wraps, by instruction,
    /// and the instruction after its code.
    pub(crate) fn new(k: usize, wraps: Vec<(usize, (String, String))>, end: usize, by: By) -> Self {
        Effect {
            k,
            wraps,
            end,
            made: 0,
            by,
        }
    }

    /// The wrap of instruction `j`'s word: the guard and the effect's word.
    pub(crate) fn wrap(&self, j: usize) -> Option<(String, String)> {
        self.wraps
            .iter()
            .find(|(at, _)| *at == j)
            .map(|(_, w)| w.clone())
    }

    /// Instruction `j` ran; `made` whether it defined its word wrapped
    /// (each such word puts the chain's lemmas in the certificate). At the
    /// chain's end, the occurrence counts as run as its effect when both
    /// words were.
    pub(crate) fn ran(&mut self, chains: &Chains, j: usize, made: bool) -> bool {
        let wide = chains.wide.as_ref();
        if made {
            match (self.by, wide) {
                (By::Chain, _) => chains.mark(self.k),
                (_, Some(w)) => w.mark(self.k),
                (_, None) => {}
            }
            self.made += 1;
        }
        if j + 1 < self.end {
            return false;
        }
        match (self.by, wide, self.made == self.wraps.len()) {
            (By::Chain, _, true) => chains.runs.set(chains.runs.get() + 1),
            (by, Some(w), true) => w.ran(by),
            _ => {}
        }
        true
    }
}

/// `i` read by store variable: an update whose values are the indexes of
/// the variables whose places they hold in `slots`; `None` for any other
/// instruction or a value in no place.
pub(crate) fn var_level(slots: &[Value], i: &Instr) -> Option<Instr> {
    let Instr::Update { op, src, e, .. } = i else {
        return None;
    };
    let at = |v: Value| slots.iter().position(|s| *s == v).map(|k| Value(k as u32));
    let x = at(*src)?;
    Some(Instr::Update {
        op: *op,
        dst: x,
        src: x,
        e: mapped(e, &at)?,
    })
}

/// `e` with each value mapped by `at`.
pub(crate) fn mapped(e: &IExpr, at: &dyn Fn(Value) -> Option<Value>) -> Option<IExpr> {
    Some(match e {
        IExpr::Lit(k) => IExpr::Lit(*k),
        IExpr::Val(v) => IExpr::Val(at(*v)?),
        IExpr::Bin(op, a, b) => IExpr::Bin(*op, Box::new(mapped(a, at)?), Box::new(mapped(b, at)?)),
        IExpr::Not(a) => IExpr::Not(Box::new(mapped(a, at)?)),
        IExpr::Shift(op, a, k) => IExpr::Shift(*op, Box::new(mapped(a, at)?), *k),
        IExpr::Wide(lane, args) => {
            let [a0, a1, b0, b1] = &**args;
            let args = [
                mapped(a0, at)?,
                mapped(a1, at)?,
                mapped(b0, at)?,
                mapped(b1, at)?,
            ];
            IExpr::Wide(*lane, Box::new(args))
        }
    })
}

/// `body` as `main` of a program of the store variables of `p`, lowered
/// by the lifter's lowering ([`recant_mir::lower::lower`]) and read by
/// store variable ([`var_level`]); `None` when it is not one block of
/// updates.
pub(crate) fn var_code(p: &Program, body: Vec<Stmt>) -> Option<Vec<Instr>> {
    let main = Procedure {
        name: Name {
            text: recant_ast::check::MAIN.to_string(),
            span: Default::default(),
        },
        body,
        span: Default::default(),
    };
    let prog = Program {
        vars: p.vars.clone(),
        procs: vec![main],
        span: Default::default(),
    };
    let m = recant_mir::lower::lower(&prog).ok()?;
    let [b] = m.main.blocks.as_slice() else {
        return None;
    };
    let mut slots = b.head.values().to_vec();
    let mut code = Vec::new();
    for i in &b.body {
        code.push(var_level(&slots, i)?);
        advance(&mut slots, i);
    }
    Some(code)
}

/// `c` lowered by the lifter's lowering on the store variables of `p`.
fn lowered(p: &Program, c: Chain) -> Option<Lowered> {
    if c.bits == 0 || c.bits > c.width {
        return None;
    }
    let n = 1 + 2 * c.bits as usize;
    let name = |st: &Stmt| match &st.kind {
        StmtKind::Update { x, .. } => Some(x.text.clone()),
        _ => None,
    };
    let (r, q) = (name(c.steps.first()?)?, name(c.steps.get(1)?)?);
    if c.steps.len() != n || r == q {
        return None;
    }
    let mut body = c.steps.clone();
    // one more statement: the divisor's read, lowered the same way
    body.push(recant_lift::walk::update(
        UpdateOp::Xor,
        &r,
        c.divisor.clone(),
    ));
    let mut code = var_code(p, body)?;
    let Some(Instr::Update { e: divisor, .. }) = code.pop() else {
        return None;
    };
    let var = |x: &str| p.vars.iter().position(|v| v.text == x);
    let (r, q) = (var(&r)?, var(&q)?);
    // the dividend and the divisor read neither scratch word, so their
    // words at the load are theirs at every step
    let Instr::Update { e: dividend, .. } = code.first()? else {
        return None;
    };
    let scratch = |e: &IExpr| e.reads(Value(r as u32)) || e.reads(Value(q as u32));
    if code.len() != n || scratch(dividend) || scratch(&divisor) {
        return None;
    }
    // a chain of fewer steps is by a constant: its `A'`
    let top = match (&divisor, c.bits < c.width) {
        (_, false) => None,
        (IExpr::Lit(k), true) => {
            let k = (u64::from(*k) & crate::llvm_div_bound::mask(c.width)) as u32;
            if k == 0 {
                return None;
            }
            Some(crate::lift_div::canonical_bound(c.width, k, c.bits))
        }
        _ => return None,
    };
    Some(Lowered {
        code,
        divisor,
        r,
        q,
        width: c.width,
        top,
        lemmas: c.lemmas,
    })
}

/// The lemmas a certificate takes for the chains and the word groups
/// of `div` its encoding ran as their effect, with [`MARK`] (chains) and
/// [`crate::rmir_wide::MARK`] (groups) in `s` when there are any (none
/// when it ran none: the query is as without this module).
pub(crate) fn used(s: &mut Script, div: Option<&Chains>) -> Vec<Certificate> {
    let Some(d) = div.filter(|d| d.used() || d.wide_used()) else {
        return Vec::new();
    };
    if d.used() {
        s.comment(MARK);
    }
    if d.wide_used() {
        s.comment(crate::rmir_wide::MARK);
    }
    d.lemmas()
}

/// [`crate::rmir::encode`], each chain of `div` run as its effect.
pub fn encode(
    s: &mut Script,
    c: &Checked,
    (target, dir): (Target, Dir),
    start: &[String],
    (div, calls): (Option<&Chains>, Option<&crate::rmir_scall::Sites>),
) -> Result<Run, EncodeError> {
    let parks = vec![crate::machine::live(); start.len()];
    crate::rmir::run(
        s,
        c,
        (target, dir),
        start,
        (Side::words(), parks),
        (div, calls),
    )
}

/// [`crate::rmir::encode_machine`], each chain of `div` run as its effect.
pub fn encode_machine(
    s: &mut Script,
    c: &Checked,
    (target, dir): (Target, Dir),
    start: &Start,
    (div, calls): (Option<&Chains>, Option<&crate::rmir_scall::Sites>),
) -> Result<Run, EncodeError> {
    let side = Side::machine(&[], &[], Some(start.mem.clone()));
    let parks = start.parks.clone();
    crate::rmir::run(
        s,
        c,
        (target, dir),
        &start.words,
        (side, parks),
        (div, calls),
    )
}

/// One block's run in an encoder ([`crate::rmir`]'s `Body`): its
/// instructions read by store variable, and the chain whose effect it is
/// running.
pub(crate) struct Block<'d> {
    div: Option<&'d Chains>,
    code: Vec<Option<Instr>>,
    effect: Option<Effect>,
    wrapped: bool,
    skip_until: usize,
}

impl<'d> Block<'d> {
    /// The block whose head's values are `slots` and whose instructions
    /// are `body`.
    pub(crate) fn new(div: Option<&'d Chains>, slots: &[Value], body: &[Instr]) -> Self {
        let mut at = slots.to_vec();
        let code = match div {
            Some(_) => body
                .iter()
                .map(|i| {
                    let v = var_level(&at, i);
                    advance(&mut at, i);
                    v
                })
                .collect(),
            None => Vec::new(),
        };
        Block {
            div,
            code,
            effect: None,
            wrapped: false,
            skip_until: 0,
        }
    }

    /// Before instruction `j` of `body`: starts a chain or word-group effect
    /// (returning `Ok(true)` when a pure-scalar word group was summarized
    /// directly without emitting its internal instructions).
    pub(crate) fn before(
        &mut self,
        e: &mut Enc,
        (proc, env, slots, side): (&str, &mut HashMap<Value, String>, &mut Slots, &Side),
        (j, body): (usize, &[Instr]),
    ) -> Result<bool, EncodeError> {
        if j < self.skip_until {
            return Ok(true);
        }
        let Some(d) = self.div else {
            return Ok(false);
        };
        let i = &body[j];
        if self.effect.is_none() {
            let pure_scalar = side.parks.is_empty();
            // a group walk's inverse after the walk is its undoing, first
            let undo = (d.wide.as_ref())
                .and_then(|w| Some((w, w.undo_at(&self.code, j)?)))
                .and_then(|(w, k)| Some((w, k, e.known.walks.get(&k)?.clone())));
            if let Some(k) = d.at(&self.code, j) {
                let words = Words {
                    proc,
                    env,
                    flags: &e.known.flags,
                };
                self.effect = Some(d.start(k, e.s, &words, &slots.vals, (j, i))?);
            } else if let Some((w, k, ends)) = undo {
                if pure_scalar && w.is_fast(k) {
                    self.skip_until =
                        w.try_undo_fast(k, e.s, &e.known, (proc, env, slots), (j, body, &ends))?;
                    return Ok(true);
                }
                let words = Words {
                    proc,
                    env,
                    flags: &e.known.flags,
                };
                self.effect = Some(w.undo(k, e.s, &words, &slots.vals, (j, &ends))?);
            } else if let Some(w) = &d.wide
                && let Some(k) = w.at(&self.code, j)
            {
                if pure_scalar
                    && let Some(end) =
                        w.try_run_fast(k, e.s, &mut e.known, (proc, env, slots), (j, body))?
                {
                    self.skip_until = end;
                    return Ok(true);
                }
                let words = Words {
                    proc,
                    env,
                    flags: &e.known.flags,
                };
                let (x, start) = w.start(k, e.s, &words, &slots.vals, j)?;
                self.effect = Some(x);
                e.known.walks.insert(k, (start.clone(), start));
            }
        }
        e.known.wrap = self.effect.as_ref().and_then(|x| x.wrap(j));
        self.wrapped = e.known.wrap.is_some();
        Ok(false)
    }

    /// After instruction `j`, with the live words `env` and each store
    /// variable's value `slots`: whether it defined its word wrapped (an
    /// update that folds back defines none), and the chain's end (a group
    /// walk's: the words it ends with, for its undoing).
    pub(crate) fn after(
        &mut self,
        e: &mut Enc,
        j: usize,
        (env, slots): (&HashMap<Value, String>, &[Value]),
    ) {
        let made = self.wrapped && e.known.wrap.take().is_none();
        if let (Some(d), Some(x)) = (self.div, &mut self.effect)
            && x.ran(d, j, made)
        {
            if let (By::Group, Some(w)) = (x.by, &d.wide) {
                w.ended(x.k, &mut e.known.walks, (env, slots));
            }
            self.effect = None;
        }
    }
}

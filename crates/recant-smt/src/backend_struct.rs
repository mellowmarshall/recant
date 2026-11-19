//! The structural backend check (#170): a compiled program's straight-line
//! code checked against the rule instances the backend recorded
//! (`Compiled::steps`), with no solver. The proof term is given; the check
//! only reads it.
//!
//! For every code of the program (`main` and every procedure and inverse
//! it reaches) and every block of its R-MIR:
//!
//! - **Coverage.** Every update and swap of the body has exactly one step,
//!   and so has every piece of condition code: the tail's (a conditional
//!   jump, or a jump to a conditional entry) and the head's (a conditional
//!   entry, or the landing of a conditional jump). No step is left over.
//! - **Place.** The body's steps are laid end to end from the block's
//!   body label (a call is its code: three words, or a long call's,
//!   [`crate::backend_link`]), each at its own asm label,
//!   and the tail's step starts where the body ends.
//! - **Instances.** Each instance cites a rule of the table
//!   (`recant_backend::rules::RULES`), with operands that fit its roles;
//!   its temporaries are distinct from its other operands and hold 0;
//!   no operand is r30 or r31; and the program words at its place are
//!   exactly the instance's words. The instance (for `exch`, with the
//!   address it uses as its `k`) rests on the lemma of its canonical
//!   registers, which the solver proves once ([`crate::backend_rules::lemma`]):
//!   its words, with their registers renamed, must be the instance's
//!   ([`crate::backend_rename`]); a general rule's lemma is one for every
//!   immediate ([`crate::backend_consts`]). The check returns that set.
//! - **Composition.** The instances' meanings, run in order on terms
//!   ([`crate::backend_terms`]) from the machine of the step's start (each
//!   variable's own word in its home, r30 and r31 opaque, every other
//!   register and data word 0, the condition register as the step needs),
//!   end with the R-MIR statement's result in the homes (a condition code:
//!   the condition, or its negation, in the condition register, or that
//!   register 0 again) and every other register and data word as at the
//!   start. A spill move's address must be a constant frame word. The
//!   rest of the data memory is as at the start because each lemma says so
//!   of its code ([`crate::backend_rules`]).
//!
//! Control flow (the branches and come-froms, the calls, the entry and exit
//! code and the stack) is checked after it, against the flow template
//! instances ([`crate::backend_flow`]); each placed pair rests on the lemma
//! of its canonical placement ([`crate::backend_place`]).

use crate::backend_flow::{BlockFacts, Facts, Placed};
use crate::backend_rules::words;
use crate::backend_terms::{T, expr, scale, update};
use crate::pisa_decode::decode;
use recant_backend::regs::Home;
use recant_backend::rules::{Inst, Meaning, rule};
use recant_backend::{At, Compiled, Step, Target};
use recant_mir::ir::{Dir, Expr, Fork, Instr, Link, Module, Proc, UpdateOp, Value};
use recant_mir::wf::Checked;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What a passed check covered.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// The steps checked.
    pub steps: usize,
    /// The rule instances checked.
    pub insts: usize,
    /// The canonical instances whose lemmas the check relies on (an
    /// `exch` with its address as `k`; [`crate::backend_rename`]).
    pub lemmas: BTreeSet<Inst>,
    /// Each statement's code, by the program index it starts at.
    pub spans: BTreeMap<u32, Span>,
    /// The flow template instances checked.
    pub flows: usize,
    /// The placed pairs (and long calls) of the program, whose paths the
    /// simulation runs as their lemmas say ([`crate::sim_jumps::jumps`]).
    pub flow_placed: BTreeSet<Placed>,
    /// Their canonical instances, whose lemmas the check relies on
    /// ([`crate::backend_rules::flow_lemma`], [`crate::backend_place`]).
    pub flow_lemmas: BTreeSet<Placed>,
    /// What the straight-line check found of each block, which the flow
    /// check composes ([`crate::backend_flow::check`]).
    pub facts: Facts,
    /// The codes checked.
    pub targets: Vec<Target>,
    /// The canonical memory and flag instances (their `k` the program's
    /// `msize`), whose lemmas the check relies on
    /// ([`crate::backend_rules_mem::lemma`]).
    pub memory: BTreeSet<Inst>,
    /// In a module with memory or park flags, the canonical word
    /// instances, whose lemmas with park flags the check relies on
    /// ([`crate::backend_rules::parked_lemma`]; empty in a module of words
    /// alone).
    pub parked: BTreeSet<Inst>,
}

/// The spill cache carried between adjacent statements in a straight-line
/// block stretch (#632): which spilled variable (if any) sits in each pool
/// register `first_temp + p` (with its frame word holding 0), and the frame
/// address currently held in `r29` (0 when cleared).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cache {
    /// For each pool slot `p < POOL`: `Some(var_idx)` if spilled variable
    /// `var_idx` currently resides in pool register `first_temp + p`.
    pub held: [Option<usize>; recant_backend::regs::POOL as usize],
    /// The frame address currently in `r29` (0 when cleared).
    pub at: u32,
}

impl Cache {
    /// Whether no spilled variables are cached and `r29` is 0.
    pub fn is_empty(&self) -> bool {
        self.at == 0 && self.held.iter().all(Option::is_none)
    }

    /// The pool register holding spilled variable `var`, if cached.
    pub fn reg_of(&self, var: usize, first_temp: u32) -> Option<u32> {
        self.held
            .iter()
            .position(|h| *h == Some(var))
            .map(|p| first_temp + p as u32)
    }

    /// Where variable `var` currently resides: its cached pool register if
    /// held, else `homes[var]`.
    pub fn place(&self, homes: &[Home], var: usize, first_temp: u32) -> Home {
        match self.reg_of(var, first_temp) {
            Some(r) => Home::Reg(recant_emu::isa::Reg::from_bits(r)),
            None => homes[var],
        }
    }
}

/// The code of one statement, checked: from its first word, with BR 0,
/// every register and data word matching `in_cache` (and r30, r31 and the
/// stack preserved), it reaches `end` with `effect` done on the homes and
/// the spill cache transformed to `out_cache` (given the lemmas); in a module
/// with memory or park flags, or stops as `stops` says.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    /// The index after its last word.
    pub end: u32,
    /// What it does.
    pub effect: Effect,
    /// Where it may stop ([`Stops`]).
    pub stops: Stops,
    /// Spill cache at the span's start (empty at every block cut point).
    pub in_cache: Cache,
    /// Spill cache at the span's end (empty at every block cut point).
    pub out_cache: Cache,
}

/// Where a statement's code may stop, in a module with memory or park
/// flags (empty in a module of words alone), as the stop discipline
/// checked it ([`park`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stops {
    /// Its operand checks, in run order: each instruction that is the
    /// first to name some variables' home registers, those registers, and
    /// the machine there. With one of them parked and none of an earlier
    /// check's, the code stops there with `TPark`, every flag and the
    /// program's memory as at its start.
    pub park: Vec<(u32, Vec<u32>, Moved)>,
    /// Its memory or flag instance, after every check: it stops as its
    /// lemma states, from the machine as at the code's start.
    pub inst: Option<MemInst>,
    /// Every home register the code names.
    pub named: Vec<u32>,
    /// Backward (#433): where the backward run of the code stops from its
    /// end, in run order ([`Back`]); `None` where the backward stop
    /// discipline does not take the code, so that the backward form runs
    /// its words where its guard is false.
    pub back: Option<Vec<Back>>,
}

/// A place where the backward run of a statement's code stops from its
/// end, the machine there as at the end but the temporaries
/// (`backend_struct_back`).
#[derive(Clone, Debug, PartialEq)]
pub enum Back {
    /// A word instance's backward operand check: `TPark` at this index
    /// when one of these home registers is parked (and none of an
    /// earlier one's), by the instance's backward stop lemma
    /// ([`crate::backend_rules::parked_back_lemma`]), with the home
    /// registers and home frame words that differ from the step's end at
    /// the instance's end, with their words there (over the start's, as
    /// [`Moved`]; empty where the later instances change only
    /// temporaries, #444).
    Park(u32, Vec<u32>, Moved),
    /// The memory or flag instance ([`Stops::inst`]): it stops as its
    /// lemma states backward ([`crate::backend_rules_mem`]); for a guarded
    /// access, the offsets of its last `SLTUX` and its backward trap
    /// stub's `EXCH`.
    Inst(Option<(u32, u32)>),
}

/// The registers r1..r29 and data words that differ from the code's
/// start at an instruction that may stop, with their words there (over
/// the start's: a variable's atom its word, r30's and r31's theirs).
pub type Moved = Vec<(Home, T)>;

/// A statement's memory or flag instance ([`crate::backend_rules_mem`]).
#[derive(Clone, Debug, PartialEq)]
pub struct MemInst {
    /// The index of its first word.
    pub at: u32,
    /// Its `d` register.
    pub d: u32,
    /// Its address register (an access).
    pub a: u32,
    /// For a guarded access, the offsets its lemma states: the first
    /// `SLTUX`, the forward trap stub's `EXCH`, and the access.
    pub guard: Option<(u32, u32, u32)>,
    /// The machine at its start.
    pub moved: Moved,
}

/// What a statement does to the homes, by variable position (the
/// expression reads position i as `Value(i)`).
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// `home[k] op= e`.
    Update(UpdateOp, usize, Expr),
    /// `home[a], home[b] := home[b], home[a]`.
    Swap(usize, usize),
    /// `home[k] op m[e]` (an exchange writes the old word back).
    Access(recant_mir::ir::MemOp, usize, Expr),
    /// A park, wake or burn of `home[k]`.
    Flag(recant_mir::ir::FlagOp, usize),
    /// Condition code: with `true` (a tail's), the condition register from
    /// 0 to the word of `e`; with `false` (a head's), from it to 0.
    Cond(Expr, bool),
}

/// `e` with each value read as its position in `slots`.
fn by_position(e: &Expr, slots: &[Value]) -> Option<Expr> {
    let at = |e: &Expr| by_position(e, slots).map(Box::new);
    Some(match e {
        Expr::Lit(k) => Expr::Lit(*k),
        Expr::Val(v) => Expr::Val(Value(slots.iter().position(|w| w == v)? as u32)),
        Expr::Bin(op, a, b) => Expr::Bin(*op, at(a)?, at(b)?),
        Expr::Not(a) => Expr::Not(at(a)?),
        Expr::Shift(op, a, k) => Expr::Shift(*op, at(a)?, *k),
    })
}

/// The opaque words of r30 and r31.
pub const SP: u32 = u32::MAX - 1;
/// r31's.
pub const LINK: u32 = u32::MAX;

/// A machine on terms: 32 registers and the data words that are not 0.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct State {
    regs: Vec<T>,
    mem: BTreeMap<u32, T>,
}

/// The check over a program and its steps.
struct Check<'a> {
    p: &'a Compiled,
    by: HashMap<(String, usize, At), &'a Step>,
    used: usize,
    out: Report,
    facts: Facts,
    /// Where each call's code ends, by its start ([`crate::backend_link`]).
    calls: HashMap<u32, u32>,
    /// The memory and flag instances of the step being run, in order
    /// ([`mem`]).
    touched: Vec<mem::Touch>,
    /// Each instance of the step being run: its first index and the
    /// machine at its start ([`park`]).
    trace: Vec<(u32, Inst, State)>,
    /// The machine at the end of the step just run ([`park`]).
    ended: Option<State>,
    /// Does the program use the memory or park flags
    /// (`Compiled::uses_memory`, read once: it scans every step)?
    memory: bool,
}

/// Check `p`, compiled from `c`, against its own steps.
pub fn check(c: &Checked, p: &Compiled) -> Result<Report, String> {
    check_steps(c, p, &p.steps)
}

/// Check `p`, compiled from `c`, against `steps` (the program's own, or
/// a changed copy: a near miss).
pub fn check_steps(c: &Checked, p: &Compiled, steps: &[Step]) -> Result<Report, String> {
    let m = c.module();
    if m.vars.len() != p.layout.vars() {
        return Err("the module and the program have different variables".into());
    }
    let mut by = HashMap::new();
    for s in steps {
        if by.insert((s.target.prefix(), s.block, s.at), s).is_some() {
            return Err(format!(
                "{:?} block {} {:?}: two steps",
                s.target, s.block, s.at
            ));
        }
    }
    let mut ck = Check {
        p,
        by,
        used: 0,
        out: Report::default(),
        facts: Facts::new(),
        calls: crate::backend_link::call_ends(p)?,
        touched: Vec::new(),
        trace: Vec::new(),
        ended: None,
        memory: p.uses_memory(),
    };
    let targets = targets(m, p);
    for &t in &targets {
        let code = t.code(m).ok_or_else(|| format!("{t:?}: no code"))?;
        for k in 0..code.blocks.len() {
            ck.block(t, &code, k)
                .map_err(|e| format!("{} block {k}: {e}", t.prefix()))?;
        }
    }
    if ck.used != steps.len() {
        return Err(format!(
            "{} steps, {} of them at an R-MIR statement or condition",
            steps.len(),
            ck.used
        ));
    }
    let (n, placed) = crate::backend_flow::check(m, p, &targets, &ck.facts)?;
    ck.out.flows = n;
    ck.out.flow_lemmas = crate::backend_place::lemmas(&placed, &p.program.machine.prog)?;
    ck.out.flow_placed = placed;
    ck.out.facts = ck.facts;
    ck.out.targets = targets;
    Ok(ck.out)
}

/// The codes of `p`: `main`, and every procedure whose entry it has.
fn targets(m: &Module, p: &Compiled) -> Vec<Target> {
    let mut out = vec![Target::Main];
    for i in 0..m.procs.len() {
        for d in [Dir::Forward, Dir::Backward] {
            let t = Target::Proc(i, d);
            if p.program.labels.contains_key(&t.entry()) {
                out.push(t);
            }
        }
    }
    out
}

/// The fork whose condition the head or tail code of block `k` computes or
/// clears, if it has that code.
fn fork_of(code: &Proc, k: usize, at: At) -> Option<&Fork> {
    let b = &code.blocks[k];
    let other = |l, tail: bool| {
        code.blocks.iter().find_map(|o| {
            let link = if tail { &o.tail } else { &o.head };
            match link {
                Link::Fork(f) if f.labels.contains(&l) => Some(f),
                _ => None,
            }
        })
    };
    match (at, &b.head, &b.tail) {
        (At::Head, Link::Fork(g), _) | (At::Tail, _, Link::Fork(g)) => Some(g),
        (At::Head, Link::Jump(l, _), _) => other(*l, true),
        (At::Tail, _, Link::Jump(l, _)) => other(*l, false),
        _ => None,
    }
}

impl<'a> Check<'a> {
    fn label(&self, l: &str) -> Result<u32, String> {
        self.p
            .program
            .labels
            .get(l)
            .copied()
            .ok_or_else(|| format!("no asm label {l}"))
    }

    fn step(&mut self, t: Target, k: usize, at: At) -> Result<&'a Step, String> {
        let s = self
            .by
            .get(&(t.prefix(), k, at))
            .copied()
            .ok_or_else(|| format!("no step at {at:?}"))?;
        self.used += 1;
        self.out.steps += 1;
        Ok(s)
    }

    fn block(&mut self, t: Target, code: &Proc, k: usize) -> Result<(), String> {
        let b = &code.blocks[k];
        let mut facts = BlockFacts::default();
        if let Some(f) = fork_of(code, k, At::Head) {
            let s = self.step(t, k, At::Head)?;
            let at = self.label(&t.step(k, At::Head))?;
            facts.head = Some(self.cond(s, at, f, true)?);
        }
        let mut pc = self.label(&t.body(k))?;
        let mut slots: Vec<Value> = b.head.values().to_vec();
        let mut cache = Cache::default();
        for (j, i) in b.body.iter().enumerate() {
            match i {
                Instr::Call {
                    dir, proc, results, ..
                } => {
                    if !cache.is_empty() {
                        return Err(format!("statement {j}: non-empty spill cache before call"));
                    }
                    facts.calls.push((pc, Target::Proc(*proc, *dir)));
                    pc = *self.calls.get(&pc).ok_or("no call code at the call")?;
                    slots.clone_from(results);
                    continue;
                }
                Instr::Update { .. }
                | Instr::Swap { .. }
                | Instr::Mem { .. }
                | Instr::Flag { .. } => {}
            }
            let s = self.step(t, k, At::Stmt(j))?;
            if self.label(&t.step(k, At::Stmt(j)))? != pc {
                return Err(format!(
                    "statement {j} is not where the code before it ends"
                ));
            }
            pc = self.stmt(s, pc, i, &mut slots, &mut cache)?;
        }
        if !cache.is_empty() {
            return Err("non-empty spill cache at block body end".into());
        }
        if let Some(f) = fork_of(code, k, At::Tail) {
            let s = self.step(t, k, At::Tail)?;
            if self.label(&t.step(k, At::Tail))? != pc {
                return Err("the tail's code is not where the body ends".into());
            }
            facts.tail = Some(self.cond(s, pc, f, false)?);
            pc = self.label(&t.step(k, At::Tail))? + self.len(s)?;
        }
        facts.end = pc;
        self.facts.insert((t.prefix(), k), facts);
        Ok(())
    }

    /// The machine at a step's start: variable i's own word in its home.
    fn start(&self, cond: T) -> State {
        self.start_cached(cond, &Cache::default())
    }

    /// The machine at a step's start under spill cache `cache`: each cached
    /// variable sits in its pool register with its frame word 0, and `r29`
    /// holds `cache.at`.
    pub(super) fn start_cached(&self, cond: T, cache: &Cache) -> State {
        let l = self.p.layout;
        let mut st = State {
            regs: vec![T::Const(0); 32],
            mem: BTreeMap::new(),
        };
        let first = l.first_temp();
        for i in 0..l.vars() {
            if let Some(r) = cache.reg_of(i, first) {
                st.regs[r as usize] = T::Atom(i as u32);
            } else {
                match l.home(i) {
                    Home::Reg(r) => st.regs[r.index()] = T::Atom(i as u32),
                    Home::Word(a) => _ = st.mem.insert(a, T::Atom(i as u32)),
                }
            }
        }
        st.regs[30] = T::Atom(SP);
        st.regs[31] = T::Atom(LINK);
        st.regs[l.cond().index()] = cond;
        if cache.at != 0 {
            st.regs[l.addr().index()] = T::Const(cache.at);
        }
        st
    }

    /// Discover the outgoing spill cache from `got` against the expected
    /// variable terms `want_vals`, and build the exact expected machine state.
    pub(super) fn discover_out_cache(
        &self,
        got: &State,
        want_vals: &[T],
        s_at: At,
    ) -> Result<(Cache, State), String> {
        let l = self.p.layout;
        let mut out_cache = Cache::default();
        if l.is_spilled() {
            let addr_reg = l.addr().index();
            out_cache.at = match got.regs[addr_reg] {
                T::Const(a) if a == 0 || (a > l.msize() && a <= l.msize() + l.frame()) => a,
                ref other => {
                    return Err(format!(
                        "{s_at:?}: address register r29 holds {other:?} at step end"
                    ));
                }
            };
            let first = l.first_temp() as usize;
            for p in 0..out_cache.held.len() {
                let r = first + p;
                if r >= addr_reg {
                    break;
                }
                if got.regs[r] == T::Const(0) {
                    continue;
                }
                let found = (0..l.vars()).find(|&i| {
                    matches!(l.home(i), Home::Word(a) if !got.mem.contains_key(&a))
                        && got.regs[r] == want_vals[i]
                        && !out_cache.held.contains(&Some(i))
                });
                if let Some(i) = found {
                    out_cache.held[p] = Some(i);
                }
            }
        }
        let mut want = State {
            regs: vec![T::Const(0); 32],
            mem: BTreeMap::new(),
        };
        let first = l.first_temp();
        for (i, val) in want_vals.iter().enumerate() {
            if *val == T::Const(0) {
                continue;
            }
            if let Some(r) = out_cache.reg_of(i, first) {
                want.regs[r as usize] = val.clone();
            } else {
                match l.home(i) {
                    Home::Reg(r) => want.regs[r.index()] = val.clone(),
                    Home::Word(a) => _ = want.mem.insert(a, val.clone()),
                }
            }
        }
        want.regs[30] = T::Atom(SP);
        want.regs[31] = T::Atom(LINK);
        if out_cache.at != 0 {
            want.regs[l.addr().index()] = T::Const(out_cache.at);
        }
        Ok((out_cache, want))
    }

    fn stmt(
        &mut self,
        s: &Step,
        pc: u32,
        i: &Instr,
        slots: &mut [Value],
        cache: &mut Cache,
    ) -> Result<u32, String> {
        let pos = |v: Value| slots.iter().position(|w| *w == v);
        let read = |v: Value| pos(v).map(|i| T::Atom(i as u32));
        let mut want_vals: Vec<T> = (0..self.p.layout.vars())
            .map(|i| T::Atom(i as u32))
            .collect();
        let touched: Vec<usize> = crate::rmir_block::touched(i)
            .into_iter()
            .filter_map(pos)
            .collect();
        let effect = match i {
            Instr::Update { op, dst, src, e } => {
                let k = pos(*src).ok_or("the source is not live")?;
                let v = expr(e, &read).ok_or("the expression reads a value that is not live")?;
                want_vals[k] = update(*op, &T::Atom(k as u32), &v);
                let e = by_position(e, slots).ok_or("not live")?;
                slots[k] = *dst;
                Effect::Update(*op, k, e)
            }
            Instr::Swap { dst, src } => {
                let (a, b) = (pos(src.0).ok_or("not live")?, pos(src.1).ok_or("not live")?);
                want_vals[a] = T::Atom(b as u32);
                want_vals[b] = T::Atom(a as u32);
                slots[a] = dst.0;
                slots[b] = dst.1;
                Effect::Swap(a, b)
            }
            Instr::Call { .. } => return Err("a call is not a step".into()),
            Instr::Mem { .. } | Instr::Flag { .. } => {
                return self.mem_stmt(s, pc, i, slots, cache);
            }
        };
        let in_cache = *cache;
        let (end, got) = self.run(s, pc, self.start_cached(T::Const(0), &in_cache))?;
        self.untouched()?;
        let (out_cache, want) = self.discover_out_cache(&got, &want_vals, s.at)?;
        if got != want {
            return Err(format!(
                "{:?}: the instances do not compose to the statement: {got:?}, want {want:?}",
                s.at
            ));
        }
        let stops = self.stops(&touched, in_cache)?;
        if end > pc {
            self.out.spans.insert(
                pc,
                Span {
                    end,
                    effect,
                    stops,
                    in_cache,
                    out_cache,
                },
            );
        }
        *cache = out_cache;
        Ok(end)
    }

    /// The words of step `s`.
    fn len(&self, s: &Step) -> Result<u32, String> {
        let mut n = 0;
        for i in &s.insts {
            n += words(i)?.len() as u32;
        }
        Ok(n)
    }

    /// A head's code (`clear`: from the condition, or its negation, in the
    /// condition register to 0) or a tail's (from 0 to it): whether it is
    /// the negation.
    fn cond(&mut self, s: &Step, pc: u32, f: &Fork, clear: bool) -> Result<bool, String> {
        let read = |v: Value| {
            f.values
                .iter()
                .position(|w| *w == v)
                .map(|i| T::Atom(i as u32))
        };
        let x = expr(&f.cond, &read).ok_or("the condition reads a value that is not live")?;
        let nx = expr(&Expr::Not(Box::new(f.cond.clone())), &read).ok_or("not live")?;
        let e = by_position(&f.cond, &f.values).ok_or("not live")?;
        let ne = Expr::Not(Box::new(e.clone()));
        for (neg, want, e) in [(false, x, e), (true, nx, ne)] {
            let (from, to) = match clear {
                true => (want.clone(), T::Const(0)),
                false => (T::Const(0), want.clone()),
            };
            let (end, got) = self.run(s, pc, self.start(from))?;
            self.untouched()?;
            if got == self.start(to) {
                let touched: Vec<usize> = crate::rmir_block::reads(&f.cond)
                    .into_iter()
                    .filter_map(|v| f.values.iter().position(|w| *w == v))
                    .collect();
                let stops = self.stops(&touched, Cache::default())?;
                if end > pc {
                    let effect = Effect::Cond(e, !clear);
                    self.out.spans.insert(
                        pc,
                        Span {
                            end,
                            effect,
                            stops,
                            in_cache: Cache::default(),
                            out_cache: Cache::default(),
                        },
                    );
                }
                return Ok(neg);
            }
        }
        Err(format!(
            "{:?}: the instances do not compute the condition",
            s.at
        ))
    }

    /// Run the instances of `s` from `st`, the code at `pc`: the end and
    /// the machine there.
    fn run(&mut self, s: &Step, mut pc: u32, mut st: State) -> Result<(u32, State), String> {
        self.touched.clear();
        self.trace.clear();
        // the stop discipline's trace, only where it runs ([`park`])
        let traced = self.memory;
        for i in &s.insts {
            if traced {
                self.trace.push((pc, i.clone(), st.clone()));
            }
            pc = self.inst(i, pc, &mut st)?;
        }
        st.mem.retain(|_, v| *v != T::Const(0));
        self.ended = traced.then(|| st.clone());
        Ok((pc, st))
    }

    fn inst(&mut self, i: &Inst, pc: u32, st: &mut State) -> Result<u32, String> {
        let r = rule(&i.rule).ok_or_else(|| format!("rule `{}` is not in the table", i.rule))?;
        if r.roles.len() != i.regs.len() {
            return Err(format!("{}: {} operands", i.rule, i.regs.len()));
        }
        let n: Vec<usize> = i.regs.iter().map(|r| r.index()).collect();
        if n.iter().any(|r| *r >= 30) || n[0] == 0 {
            return Err(format!("{}: operands {n:?}", i.rule));
        }
        for (k, t) in n.iter().enumerate().filter(|(k, _)| r.is_temp(*k)) {
            let alone = n.iter().enumerate().all(|(j, o)| j == k || o != t);
            if !alone || st.regs[*t] != T::Const(0) {
                return Err(format!("{}: temporary {t} is shared or not 0", i.rule));
            }
            // with park flags, a temporary must be live, as its lemma
            // takes it (crate::backend_rules_park): no variable's home
            let l = self.p.layout;
            let home = (0..l.vars()).any(|j| matches!(l.home(j), Home::Reg(x) if x.index() == *t));
            if self.memory && home {
                return Err(format!(
                    "{}: temporary {t} is a variable's home, in a module with park flags",
                    i.rule
                ));
            }
        }
        // the words: exactly the instance's own (its lemma's)
        let want = words(i)?;
        for (j, w) in want.iter().enumerate() {
            let at = pc as usize + j;
            let got = self
                .p
                .program
                .machine
                .prog
                .get(at)
                .ok_or("past the program")?;
            if got != w {
                let g = decode(*got)?;
                return Err(format!(
                    "{}: the word at {at} is {g:?}, not the instance's",
                    i.rule
                ));
            }
        }
        self.out.insts += 1;
        let mut lemma = i.clone();
        // the meaning
        let d = n[0];
        match r.meaning {
            Meaning::Update(..) | Meaning::Shift(_) => {
                let (op, e) = r.meaning.update(Expr::Lit(i.k)).ok_or("no update")?;
                let read = |v: Value| n.get(v.0 as usize + 1).map(|r| st.regs[*r].clone());
                let v = expr(&e, &read).ok_or("an operand the rule does not have")?;
                st.regs[d] = update(op, &st.regs[d], &v);
            }
            Meaning::Negate => st.regs[d] = scale(&st.regs[d], u32::MAX),
            Meaning::Swap => {
                if n[1] == 0 {
                    return Err("swap: r0".into());
                }
                st.regs.swap(d, n[1]);
            }
            Meaning::Cswap => {
                if n[1] == 0 || d == n[1] || n[2] == d || n[2] == n[1] {
                    return Err("cswap: invalid operands".into());
                }
                let diff = crate::backend_terms::xor(&st.regs[d], &st.regs[n[1]]);
                let flag = crate::backend_terms::not(&crate::backend_terms::not(&st.regs[n[2]]));
                let delta = crate::backend_terms::bin(recant_mir::ir::BinOp::Mul, &flag, &diff);
                st.regs[d] = crate::backend_terms::xor(&st.regs[d], &delta);
                st.regs[n[1]] = crate::backend_terms::xor(&st.regs[n[1]], &delta);
            }
            Meaning::Mxor | Meaning::Guarded(_) | Meaning::Flag(_) => {
                return self.mem_inst(r, i, &n, st, pc + want.len() as u32);
            }
            Meaning::Exch => {
                let (frame, msize) = (self.p.layout.frame(), self.p.layout.msize());
                let a = match st.regs[n[1]] {
                    T::Const(a) if a > msize && a <= msize + frame => a,
                    ref other if crate::backend_terms::term_max(other) < msize => {
                        return self.mem_inst(r, i, &n, st, pc + want.len() as u32);
                    }
                    ref other => return Err(format!("exch: address {other:?}")),
                };
                let w = st.mem.remove(&a).unwrap_or(T::Const(0));
                st.mem.insert(a, std::mem::replace(&mut st.regs[d], w));
                // its lemma is proved at this address
                lemma.k = a;
            }
        }
        // the lemma of its canonical registers is its own
        // (crate::backend_rename): its words, renamed, are these; a
        // general rule's lemma is for every k (crate::backend_consts)
        let (canon, pi) = crate::backend_rename::canonical(&lemma);
        crate::backend_rename::renamed(&words(&canon)?, &want, &pi)
            .map_err(|e| format!("{}: {e}", i.rule))?;
        let general = crate::backend_consts::instance(r, &canon);
        let general = general.map_err(|e| format!("{}: {e}", i.rule))?;
        if self.memory {
            self.out.parked.insert(general.clone());
        }
        self.out.lemmas.insert(general);
        Ok(pc + want.len() as u32)
    }
}

#[path = "backend_struct_mem.rs"]
mod mem;

#[path = "backend_struct_park.rs"]
mod park;

#[path = "backend_struct_back.rs"]
mod back;

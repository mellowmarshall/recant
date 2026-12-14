//! `recant analyze` (issue #265, slice 1 of #52): for each procedure of a
//! program, whether it pays to run on #142's reference design and, when
//! it does not, which source lines carry its cost, from one real run's
//! measured counts. This doc is the one statement of the rules; the
//! counts and classes are `recant profile`'s ([`crate::profile`]), the
//! model, N_CMOS and the tags are crates/recant-energy's, and the JSON
//! schema is in [`crate::analyze_json`]. Every figure carries its parameter set's label
//! (`recant_energy::label`).
//!
//! **Attribution.** The analyzer watches the profile's own two runs
//! ([`crate::profile_watch`]) and gives each step, with the class the
//! profile gave it, to the procedure whose code it runs (`main` or a
//! procedure of the table, in either direction):
//! - R-MIR: the activation the interpreter shows the step in
//!   (`recant_mir::interp::Seen::proc`); a `call` is its caller's step,
//!   the callee's block ends are the callee's.
//! - PISA-T: the target whose code holds the instruction, found from the
//!   backend's asm labels ([`crate::analyze_sites`]).
//!
//! A procedure's **own** steps (exclusive) are the steps of its code; the
//! own steps of all procedures add up to the run's totals at each level.
//! Its **inclusive** steps also count every step of the procedures it
//! calls, directly or not, while they run for it; a step counts once for
//! each distinct procedure on the call stack (recursion counts it once),
//! so `main`'s inclusive steps are the run's totals. **The figure, the
//! tier and the cost sites are of the inclusive steps**: a procedure's
//! cost is what running it costs, its callees included.
//!
//! **The figure** of a procedure is recant-energy's estimate of its
//! inclusive counts at each level. N_CMOS is its inclusive forward count,
//! or for `main` the given count (`--cmos-ops`, which `--lift` needs:
//! recant-energy's doc, N_CMOS). No forward operation: no figure.
//!
//! **The tier** reads the multiplier M over every η of the parameter set
//! and both ends of each range: **Tier A** when the lowest M is above 1
//! (it pays over the parameters' whole ranges), **Tier B** when the
//! highest M is below 1 (it never pays), **depends** otherwise (it pays
//! for some η, E_cell and D in the set's ranges, not all) ([`tier`]).
//!
//! **Cost sites** (Tier B and depends): the source lines whose steps
//! carry the most of the procedure's figure. Each step has a source line:
//! R-MIR's from the lowering's map (`recant_mir::lower::SourceMap`: a
//! statement's own line, a loop's or an `if`'s control at the line of its
//! condition or assertion, a procedure's start and end at its name), and
//! PISA-T's from its R-MIR step's ([`crate::analyze_sites`]). A line's
//! cost is the same estimate of its steps against the procedure's N_CMOS,
//! so the lines' costs add up to the procedure's figure. The lines are
//! ranked by the high end of their cost at the set's lowest η, and each
//! is named by the class with the largest part ([`kind`]). **Erasure
//! sites** ([`erasure_sites`]) report every source line that executes a
//! dynamic `burn` step at R-MIR or PISA-T level. A lifted program's lines are the
//! `.ll` lines of the LLVM instructions its statements come from, each
//! with its text and, when the IR has debug info, its Rust file and
//! line (`recant_lift::position` states which statement carries which
//! line); a step of a statement built from no instruction has no line.

use crate::analyze_sites::{Lines, PcSites};
use crate::args::{EnergyOpts, RunOpts};
use crate::exit::Exit;
use crate::profile::{CLASS_COUNT, CLASSES, Class, Profile, watched_input};
use crate::profile_input::Prepared;
use crate::profile_watch::Watch;
use crate::stages::{self, fail};
use recant_ast::ast::Program;
use recant_backend::Compiled;
use recant_energy::{Estimate, Params, Reference};
use recant_mir::interp::Seen;
use recant_mir::ir::Module;
use recant_mir::lower::Form;
use std::collections::BTreeMap;

/// A procedure: an index of the module's table, or `None` for `main`.
pub type ProcId = Option<usize>;

/// Steps by class, in the order of [`CLASSES`].
pub type Counts = [u64; CLASS_COUNT];

/// One level's attribution (module doc).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attribution {
    /// Each procedure's own steps.
    pub own: BTreeMap<ProcId, Counts>,
    /// Each procedure's inclusive steps.
    pub inclusive: BTreeMap<ProcId, Counts>,
    /// Each procedure's inclusive steps by source line (0: no line).
    pub lines: BTreeMap<(ProcId, u32), Counts>,
}

impl Attribution {
    /// Give one step of class `c`, run at `line` of procedure `owner`, to
    /// `owner` and to each distinct procedure of `chain` (the call stack).
    fn add(&mut self, owner: ProcId, line: u32, c: Class, chain: &[ProcId]) {
        self.own.entry(owner).or_default()[c as usize] += 1;
        for (k, p) in chain.iter().enumerate() {
            if chain[..k].contains(p) {
                continue;
            }
            self.inclusive.entry(*p).or_default()[c as usize] += 1;
            self.lines.entry((*p, line)).or_default()[c as usize] += 1;
        }
    }
}

/// The watcher that attributes both runs' steps.
pub(crate) struct Analyzer<'a> {
    lines: Lines,
    /// Are `lines` the map of the program a lifted run runs, built by the
    /// first run of a [`crate::analyze_lifted::LiftedSession`] and kept for the next?
    mapped: bool,
    ll: &'a str,
    rmir: Attribution,
    pisa: Attribution,
    chain: Vec<ProcId>,
    sites: Option<PcSites>,
}

impl<'a> Analyzer<'a> {
    pub(crate) fn new(lines: Lines, ll: &'a str) -> Self {
        Analyzer {
            lines,
            mapped: false,
            ll,
            rmir: Attribution::default(),
            pisa: Attribution::default(),
            chain: Vec::new(),
            sites: None,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.rmir = Attribution::default();
        self.pisa = Attribution::default();
        self.chain.clear();
    }
}

impl Watch for Analyzer<'_> {
    fn rmir(&mut self, s: &Seen<'_>, c: Class) {
        self.chain.truncate(s.depth);
        self.chain.push(s.proc);
        let line = self.lines.line(s.proc, s.site);
        self.rmir.add(s.proc, line, c, &self.chain);
    }

    fn start(&mut self, m: &Module, lifted: Option<&Program>) {
        self.chain.clear();
        match lifted {
            _ if self.mapped => self.lines.check(m),
            Some(p) => self.lines = Lines::lifted(p, m, self.ll),
            None if !self.ll.is_empty() => self.lines = Lines::unmapped(m),
            None => self.lines.check(m),
        }
        self.mapped = !self.ll.is_empty();
    }

    fn compiled(&mut self, m: &Module, b: &Compiled) {
        self.sites = Some(PcSites::new(b, m, &self.lines));
    }

    fn pisa(&mut self, pc: u32, c: Class, calls: &[u32]) {
        let Some(s) = &self.sites else { return };
        let (owner, line) = s.at(pc);
        let mut chain: Vec<ProcId> = vec![None];
        chain.extend(calls.iter().map(|e| s.proc_of_entry(*e)));
        self.pisa.add(owner, line, c, &chain);
    }
}

/// A source line a site names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SrcLine {
    /// Its text, trimmed.
    pub text: String,
    /// The form it holds (its control form, when it has one).
    pub form: Option<Form>,
    /// A lifted line's Rust source position, from its debug info
    /// (`recant_lift::position`; `None` without debug info, and for
    /// native code).
    pub rust: Option<String>,
}

/// An analysis: the profile and its attribution at both levels.
#[derive(Clone, Debug)]
pub struct Analysis {
    /// The profile of the same runs.
    pub profile: Profile,
    /// The procedures' names, `main` first, then the table's order.
    pub names: Vec<(ProcId, String)>,
    /// The R-MIR attribution.
    pub rmir: Attribution,
    /// The PISA-T attribution.
    pub pisa: Attribution,
    /// Each source line a site names.
    pub texts: BTreeMap<u32, SrcLine>,
    /// The file whose lines the sites name.
    pub lines_of: String,
}

/// Finalize an [`Analysis`] after [`watched`] or [`watched_input`] fills
/// `a`, taking its attributions (the next run of `a` starts from none);
/// `debug` is of `a`'s LLVM IR.
pub(crate) fn finish_analysis(
    file: &str,
    lift: Option<&str>,
    a: &mut Analyzer<'_>,
    debug: &recant_lift::position::Debug<'_>,
    profile: Profile,
    exit: Exit,
) -> Result<(Analysis, Exit), Exit> {
    let names = a.lines.names();
    let used = a.rmir.lines.keys().chain(a.pisa.lines.keys());
    let texts = used
        .map(|(_, l)| {
            let line = SrcLine {
                text: a.lines.text(*l),
                form: a.lines.form(*l),
                rust: debug.rust_line(*l as usize).map(|r| r.to_string()),
            };
            (*l, line)
        })
        .collect();
    if a.lines.mismatch {
        return Err(fail(
            Exit::Internal,
            "the source map is not of the module the profile ran (an analyzer bug)",
        ));
    }
    let optimized = profile.opt.as_ref().is_some_and(|p| p.optimized());
    let lines_of = match lift {
        Some(f) if optimized => format!(
            "{file}: none, {f} optimized under --opt names no LLVM line (crate::profile_opt)"
        ),
        Some(f) => format!("{file}, the LLVM lines of {f}"),
        None => file.to_string(),
    };
    let an = Analysis {
        profile,
        names,
        rmir: std::mem::take(&mut a.rmir),
        pisa: std::mem::take(&mut a.pisa),
        texts,
        lines_of,
    };
    Ok((an, exit))
}

/// Analyze `file` (or its lifted function `lift`, optimized under its
/// entry contract with `opt`: `crate::profile_opt`) as `o` says.
pub fn analyze(
    file: &str,
    lift: Option<&str>,
    opt: bool,
    o: &RunOpts,
) -> Result<(Analysis, Exit), Exit> {
    analyze_io(file, lift, opt, o, (&[], &[]))
}

/// [`analyze`] with input words and `--set` start values; a native
/// program optimized with `opt` names no source line ([`Lines::unmapped`]).
pub(crate) fn analyze_io(
    file: &str,
    lift: Option<&str>,
    opt: bool,
    o: &RunOpts,
    start: (&[u32], &[crate::named_store::Set]),
) -> Result<(Analysis, Exit), Exit> {
    analyze_gated(file, lift, (opt, false), o, start)
}

#[doc = "Analyze one execution vector from already-compiled native products without re-reading or re-parsing."]
pub(crate) fn analyze_compiled(
    file: &str,
    src: &str,
    compiled: &stages::CompiledNative,
    opt: bool,
    o: &RunOpts,
) -> Result<(Analysis, Exit), Exit> {
    let store = stages::start(&compiled.module, o)?;
    let lines = if opt {
        Lines::unmapped(&compiled.module)
    } else {
        Lines::of(compiled.module.clone(), &compiled.map, src)
    };
    let prepared = Prepared {
        module: compiled.module.clone(),
        copy: None,
        store_ancillas: None,
        lifted: None,
        opt: None,
    };
    let mut a = Analyzer::new(lines, "");
    let (profile, exit) = watched_input(
        file,
        None,
        &prepared,
        (&store, &[]),
        &[],
        o,
        &mut a,
        &mut None,
    )?;
    let debug = recant_lift::position::Debug::of("");
    finish_analysis(file, None, &mut a, &debug, profile, exit)
}

/// [`analyze_io`]; with `zero_burn` (`--zero-burn`), a program that holds a
/// burn or unburn is refused before either run ([`crate::zero_burn_gate`]).
fn analyze_gated(
    file: &str,
    lift: Option<&str>,
    (opt, zero_burn): (bool, bool),
    o: &RunOpts,
    start: (&[u32], &[crate::named_store::Set]),
) -> Result<(Analysis, Exit), Exit> {
    let src = stages::read(file)?;
    let (analysis, exit, _) =
        analyze_gated_src((file, &src), lift, None, None, (opt, zero_burn), o, start)?;
    Ok((analysis, exit))
}

#[allow(clippy::too_many_arguments)]
fn analyze_gated_src(
    (file, src): (&str, &str),
    lift: Option<&str>,
    prelifted: Option<&recant_lift::Lifted>,
    manifest: Option<Option<recant_syntax::manifest::Manifest>>,
    (opt, zero_burn): (bool, bool),
    o: &RunOpts,
    (input_words, sets): (&[u32], &[crate::named_store::Set]),
) -> Result<(Analysis, Exit, crate::analyze_deny::Denied), Exit> {
    let (prepared, store, lines, denied, ll) = match lift {
        Some(func) => {
            let (prepared, store) = crate::profile_input::input_src(
                file,
                src,
                Some(func),
                prelifted,
                manifest,
                o,
                (opt.into(), None),
                sets,
            )?;
            (
                prepared,
                store,
                Lines::empty(),
                crate::analyze_deny::Denied::default(),
                src,
            )
        }
        None => {
            let compiled = stages::compile_native_with_manifest(
                file,
                std::path::Path::new(file),
                src,
                opt,
                !sets.is_empty(),
                manifest,
            )?;
            let named = crate::named_store::resolve_prepared(
                file,
                src,
                &compiled.module,
                sets,
                o,
                &compiled.arrays,
                compiled.layout.as_ref(),
                &|p| compiled.imports.read(p),
            )?;
            let store = stages::start(&compiled.module, &named)?;
            let lines = if opt {
                Lines::unmapped(&compiled.module)
            } else {
                Lines::of(compiled.module.clone(), &compiled.map, src)
            };
            let prepared = Prepared {
                module: compiled.module,
                copy: None,
                store_ancillas: None,
                lifted: None,
                opt: None,
            };
            (prepared, store, lines, compiled.denied, "")
        }
    };
    if zero_burn {
        let place = lift.map_or_else(|| file.to_owned(), |f| format!("{file}: {f}"));
        crate::zero_burn_gate::refuse(&place, &prepared.module)?;
    }
    let mut a = Analyzer::new(lines, ll);
    let (profile, exit) = watched_input(
        file,
        lift,
        &prepared,
        (&store, input_words),
        &[],
        o,
        &mut a,
        &mut None,
    )?;
    let debug = recant_lift::position::Debug::of(ll);
    let (analysis, exit) = finish_analysis(file, lift, &mut a, &debug, profile, exit)?;
    Ok((analysis, exit, denied))
}

/// A procedure's tier (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    /// The lowest multiplier is above 1.
    A,
    /// The highest multiplier is below 1.
    B,
    /// Neither.
    Depends,
}

impl Tier {
    /// The tier's name in the outputs.
    pub fn name(self) -> &'static str {
        match self {
            Tier::A => "A",
            Tier::B => "B",
            Tier::Depends => "depends",
        }
    }
}

/// The tier of figure `e` and its lowest and highest multiplier; `None`
/// when a multiplier is not defined (a figure that can be 0).
pub fn tier(e: &Estimate) -> Option<(Tier, f64, f64)> {
    let ms: Option<Vec<_>> = e.at.iter().map(|a| a.ratio.inverse()).collect();
    let ms = ms?;
    let lo = ms.iter().map(|m| m.lo).fold(f64::INFINITY, f64::min);
    let hi = ms.iter().map(|m| m.hi).fold(f64::NEG_INFINITY, f64::max);
    let t = match (lo > 1.0, hi < 1.0) {
        (true, _) => Tier::A,
        (_, true) => Tier::B,
        _ => Tier::Depends,
    };
    Some((t, lo, hi))
}

/// recant-energy's estimate of `cs` against `n_cmos` (`None`: their own
/// forward count).
pub fn estimate(
    p: &Params,
    cs: &Counts,
    n_cmos: Option<(u64, Reference)>,
) -> Result<Estimate, String> {
    let counts: Vec<(&str, u64)> = CLASSES.iter().map(|(c, n)| (*n, cs[*c as usize])).collect();
    recant_energy::estimate(p, &counts, CLASSES[Class::Forward as usize].1, n_cmos)
}

/// One cost site: a source line, its steps and its cost.
#[derive(Clone, Debug)]
pub struct CostSite {
    /// The line (0: no line).
    pub line: u32,
    /// Its steps by class.
    pub counts: Counts,
    /// Its cost: the estimate against the procedure's N_CMOS.
    pub cost: Estimate,
    /// What carries it ([`kind`]).
    pub kind: &'static str,
}

/// The name of a site's cost: its class with the largest part at the
/// lowest η's high end, a control part named by the line's form (`loop
/// control` at a loop's line, `if control`, `call overhead` at a call or
/// a procedure's name).
pub fn kind(cost: &Estimate, form: Option<Form>) -> &'static str {
    let parts = &cost.at[0].by_class;
    let top = (0..parts.len()).fold(0, |b, k| if parts[k].hi > parts[b].hi { k } else { b });
    match (CLASSES[top].0, form) {
        (Class::Forward, _) => "data",
        (Class::Uncompute, _) => "uncompute",
        (Class::Burn, _) => "erasure",
        (Class::Park, _) => "park",
        (Class::Memory, _) => "spill moves",
        (Class::Control, Some(Form::Loop)) => "loop control",
        (Class::Control, Some(Form::If)) => "if control",
        (Class::Control, Some(Form::Call | Form::Proc)) => "call overhead",
        (Class::Control, _) => "control",
        (Class::Io, _) => "i/o horizon",
    }
}

/// The cost sites of procedure `p` at level `at` against `n_cmos`, the
/// most costly first.
pub fn sites(
    at: &Attribution,
    texts: &BTreeMap<u32, SrcLine>,
    p: ProcId,
    ps: &Params,
    n_cmos: (u64, Reference),
) -> Result<Vec<CostSite>, String> {
    let mut out = Vec::new();
    for ((q, line), cs) in at.lines.range((p, 0)..=(p, u32::MAX)) {
        debug_assert_eq!(*q, p);
        let cost = estimate(ps, cs, Some(n_cmos))?;
        let kind = kind(&cost, texts.get(line).and_then(|l| l.form));
        out.push(CostSite {
            line: *line,
            counts: *cs,
            cost,
            kind,
        });
    }
    out.sort_by(|a, b| b.cost.at[0].ratio.hi.total_cmp(&a.cost.at[0].ratio.hi));
    Ok(out)
}

/// A source line where `burn`/`unburn` (R-MIR) or `BURN` (PISA-T) ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ErasureSite {
    /// The source line (0: no line).
    pub line: u32,
    /// Burn steps at R-MIR on this line.
    pub rmir: u64,
    /// Burn steps at PISA-T on this line.
    pub pisa: u64,
}

/// Every source line where an erasure (`Class::Burn`) ran, across `main`
/// and all callees, sorted by highest step count first (line number on a tie).
pub fn erasure_sites(a: &Analysis) -> Vec<ErasureSite> {
    erasure_sites_of(a, None)
}

/// [`erasure_sites`] of procedure `p`'s inclusive steps: its own burns and
/// those of the procedures it calls (`main`'s are the run's).
pub fn erasure_sites_of(a: &Analysis, p: ProcId) -> Vec<ErasureSite> {
    let mut by_line: BTreeMap<u32, (u64, u64)> = BTreeMap::new();
    for ((_, line), cs) in a.rmir.lines.range((p, 0)..=(p, u32::MAX)) {
        let b = cs[Class::Burn as usize];
        if b > 0 {
            by_line.entry(*line).or_default().0 += b;
        }
    }
    for ((_, line), cs) in a.pisa.lines.range((p, 0)..=(p, u32::MAX)) {
        let b = cs[Class::Burn as usize];
        if b > 0 {
            by_line.entry(*line).or_default().1 += b;
        }
    }
    let mut out: Vec<ErasureSite> = by_line
        .into_iter()
        .map(|(line, (rmir, pisa))| ErasureSite { line, rmir, pisa })
        .collect();
    out.sort_by(|x, y| {
        y.pisa
            .max(y.rmir)
            .cmp(&x.pisa.max(x.rmir))
            .then_with(|| x.line.cmp(&y.line))
    });
    out
}

/// `recant analyze`: print the analysis as a table, or as JSON. With
/// `deny` (`--deny-thermodynamic-loss`), or with a native program that puts
/// a procedure under `#[deny(thermodynamic_loss)]`, also the gate
/// ([`crate::analyze_deny`]): a Tier B procedure it governs is refused
/// (exit 1) when the run itself ended cleanly. With `zero_burn`, a program
/// that burns or unburns prints nothing (exit 1).
pub fn command(
    file: &str,
    lift: Option<&str>,
    opt: bool,
    start: (&RunOpts, &[u32], &[crate::named_store::Set]),
    json: bool,
    e: &EnergyOpts,
    gates: (bool, bool),
) -> Result<Exit, Exit> {
    let parsed_energy = crate::profile_energy::params(e)?;
    let src = stages::read(file)?;
    command_prepared(
        (file, &src),
        lift,
        None,
        None,
        opt,
        start,
        json,
        (e, &parsed_energy),
        gates,
    )
}

#[doc = "Run `recant analyze` on in-memory source `src` named `file` without opening `file`."]
pub fn command_src(
    (file, src): (&str, &str),
    lift: Option<&str>,
    opt: bool,
    start: (&RunOpts, &[u32], &[crate::named_store::Set]),
    json: bool,
    e: &EnergyOpts,
    gates: (bool, bool),
) -> Result<Exit, Exit> {
    let parsed_energy = crate::profile_energy::params(e)?;
    command_prepared(
        (file, src),
        lift,
        None,
        None,
        opt,
        start,
        json,
        (e, &parsed_energy),
        gates,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn command_prepared(
    (file, src): (&str, &str),
    lift: Option<&str>,
    prelifted: Option<&recant_lift::Lifted>,
    manifest: Option<Option<recant_syntax::manifest::Manifest>>,
    opt: bool,
    (o, input, sets): (&RunOpts, &[u32], &[crate::named_store::Set]),
    json: bool,
    (e, (ps, pfile)): (&EnergyOpts, &(Params, String)),
    (deny, zero_burn): (bool, bool),
) -> Result<Exit, Exit> {
    use crate::analyze_deny::{self as gate, Governed};
    let (a, exit, denied) = analyze_gated_src(
        (file, src),
        lift,
        prelifted,
        manifest,
        (opt, zero_burn),
        o,
        (input, sets),
    )?;
    let g = Governed {
        flag: deny,
        attribute: denied.names.into_iter().map(|n| n.text).collect(),
        origins: denied.origins,
    };
    let v = (g.flag || !g.attribute.is_empty()).then(|| gate::judge(&a, ps, e, g));
    let text = match (json, &v) {
        (true, v) => {
            let d = v.as_ref().map_or("null".to_string(), |v| v.json(&a));
            crate::analyze_json::json_with(&a, ps, pfile, e, &d)
        }
        (false, None) => crate::analyze_json::table(&a, ps, pfile, e),
        (false, Some(v)) => crate::analyze_json::table(&a, ps, pfile, e) + &v.human(&a),
    };
    stages::say(&text)?;
    match v {
        Some(v) if exit == Exit::Ok && !v.ok() => Ok(Exit::Diagnostics),
        _ => Ok(exit),
    }
}

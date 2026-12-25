//! Where `recant analyze`'s steps run ([`crate::analyze`] states the
//! rules): the source line of each R-MIR step, from the lowering's map
//! (`recant_mir::lower::SourceMap`), and the procedure and line of each
//! PISA-T instruction, from the backend's asm labels.
//!
//! **A PISA-T instruction's R-MIR step** is named by the last label at or
//! before it in the target's code (`recant_backend::Target`): a
//! statement's piece (`Target::step`) is its statement, a head or tail
//! piece, a block's body start or a come-from (`Target::link` `t`) is
//! the block's head, a branch (`link` `s`) the block's tail, the n-th call
//! site (`Target::site`) the n-th call of the target's code in the
//! backend's emission order (`flow::order::emission_order`), and the
//! entry, exit, `main`'s start (program index 0) and its halt the
//! procedure's start or end. Where two
//! labels name one instruction, the narrower wins (a statement over a
//! block's body start). A call's linkage (an instruction the profile
//! counts as linkage, `profile_pisa::linkage`) sits around the call site
//! or the procedure's entry and exit, not in the statement before it: it
//! goes to the nearest of those labels in its target's code, the later
//! one on a tie. Inverted code (`pI_inv`) is the procedure's code run
//! backward, so its block, statement, head and tail map back to the code
//! as written (`recant_mir::invert::proc`).

use crate::analyze::ProcId;
use crate::profile_pisa::linkage;
use recant_ast::ast::Program;
use recant_ast::span::Span;
use recant_backend::flow::order::emission_order;
use recant_backend::{At, Compiled, Target};
use recant_emu::encoding::decode;
use recant_mir::interp::Site;
use recant_mir::ir::{Dir, Instr, Link, Module};
use recant_mir::lower::{Form, SourceMap, lower_contracted, lower_mapped};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The source lines of a module's sites.
#[derive(Clone, Debug, Default)]
pub struct Lines {
    module: Option<Module>,
    line: HashMap<(ProcId, Site), u32>,
    text: Vec<String>,
    form: BTreeMap<u32, Form>,
    /// The module the profile ran is not the one the map is of.
    pub mismatch: bool,
}

impl Lines {
    /// No map yet (a lifted program's comes with its run).
    pub fn empty() -> Lines {
        Lines::default()
    }

    /// The map of the native program `src`.
    pub fn native(src: &str) -> Result<Lines, String> {
        let p = recant_syntax::contracts::parse(src).map_err(|_| "does not parse".to_string())?;
        let (m, map) = lower_contracted(&p).map_err(|_| "does not check".to_string())?;
        Ok(Lines::of(m, &map, src))
    }

    /// The map of the native program read from `file` (resolving relative `import`s).
    pub fn native_file(file: &str, src: &str) -> Result<Lines, String> {
        let p = recant_syntax::contracts::parse_file(std::path::Path::new(file), src)
            .map_err(|_| "does not parse".to_string())?;
        let (m, map) = lower_contracted(&p).map_err(|_| "does not check".to_string())?;
        Ok(Lines::of(m, &map, src))
    }

    /// The map of a lifted program `p`, whose statements carry the spans
    /// of their LLVM lines in `ll`, the IR it was lifted from
    /// (`recant_lift::position`); it must lower to `m`, the module the
    /// profile runs.
    pub fn lifted(p: &Program, m: &Module, ll: &str) -> Lines {
        match lower_mapped(p) {
            Ok((lm, map)) if lm == *m => Lines::of(lm, &map, ll),
            _ => Lines {
                mismatch: true,
                ..Lines::default()
            },
        }
    }

    /// The procedures of `m` with no line for any step: a lifted program
    /// optimized under `--opt` (`crate::profile_opt`), whose statements
    /// come from no one LLVM instruction.
    pub fn unmapped(m: &Module) -> Lines {
        Lines {
            module: Some(m.clone()),
            ..Lines::default()
        }
    }

    pub(crate) fn of(m: Module, map: &SourceMap, src: &str) -> Lines {
        let index = recant_ast::span::Lines::new(src);
        let mut l = Lines {
            text: src.lines().map(|t| t.trim().to_string()).collect(),
            ..Lines::default()
        };
        let procs = std::iter::once((None, &map.main))
            .chain(map.procs.iter().enumerate().map(|(i, b)| (Some(i), b)));
        for (p, blocks) in procs {
            for (b, bs) in blocks.iter().enumerate() {
                let sites = [(Site::Head(b), bs.head), (Site::Tail(b), bs.tail)];
                let body = bs
                    .body
                    .iter()
                    .enumerate()
                    .map(|(k, s)| (Site::Instr(b, k), *s));
                for (site, src) in sites.into_iter().chain(body) {
                    // the empty span at 0 names no line: a lifted
                    // statement built from no instruction
                    // (`recant_lift::position`); a parsed one has tokens
                    if src.span == Span::default() {
                        continue;
                    }
                    let n = index.pos(src.span.start).line;
                    l.line.insert((p, site), n);
                    let f = l.form.entry(n).or_insert(src.form);
                    if rank(src.form) > rank(*f) {
                        *f = src.form;
                    }
                }
            }
        }
        l.module = Some(m);
        l
    }

    /// Check that the profile runs the module of the map.
    pub fn check(&mut self, m: &Module) {
        self.mismatch |= self.module.as_ref() != Some(m);
    }

    /// The line of `site` of procedure `p` (0: none).
    pub fn line(&self, p: ProcId, site: Site) -> u32 {
        self.line.get(&(p, site)).copied().unwrap_or(0)
    }

    /// The text of line `n`, trimmed.
    pub fn text(&self, n: u32) -> String {
        let k = (n as usize).wrapping_sub(1);
        self.text.get(k).cloned().unwrap_or_default()
    }

    /// The form of line `n` (the control form, when one is on it).
    pub fn form(&self, n: u32) -> Option<Form> {
        self.form.get(&n).copied()
    }

    /// The procedures' names: `main` first, then the table's order.
    pub fn names(&self) -> Vec<(ProcId, String)> {
        let Some(m) = &self.module else {
            return Vec::new();
        };
        let procs = m
            .procs
            .iter()
            .enumerate()
            .map(|(i, p)| (Some(i), p.name.clone()));
        std::iter::once((None, m.main.name.clone()))
            .chain(procs)
            .collect()
    }
}

/// Which form names a line with several: a control form over a call
/// over a statement.
fn rank(f: Form) -> u8 {
    match f {
        Form::Stmt => 0,
        Form::Proc => 1,
        Form::Call => 2,
        Form::If => 3,
        Form::Loop => 4,
    }
}

/// The procedure and line of each PISA-T instruction (module doc).
pub struct PcSites {
    at: Vec<(ProcId, u32)>,
    entries: Vec<u32>,
}

/// How narrow a label is, for two labels on one instruction.
const BODY: u8 = 0;
const LINK: u8 = 1;
const CALL: u8 = 2;
const STEP: u8 = 3;

impl PcSites {
    /// The sites of `b`, compiled from `m`, with the lines of `lines`.
    pub fn new(b: &Compiled, m: &Module, lines: &Lines) -> PcSites {
        let labels = &b.program.labels;
        let nonempty: HashSet<(Target, usize, At)> = b
            .steps
            .iter()
            .filter(|s| !s.insts.is_empty())
            .map(|s| (s.target, s.block, s.at))
            .collect();
        let targets = std::iter::once(Target::Main).chain(
            (0..m.procs.len())
                .flat_map(|i| [Dir::Forward, Dir::Backward].map(|d| Target::Proc(i, d))),
        );
        let prog = &b.program.machine.prog;
        // (address, narrowness, target, site, is a linkage anchor)
        let mut marks: Vec<(u32, u8, Target, Site, bool)> = Vec::new();
        let mut entries = vec![u32::MAX; prog.len()];
        for t in targets {
            let Some(code) = t.code(m) else { continue };
            if t != Target::Main && !labels.contains_key(&t.entry()) {
                continue;
            }
            if t == Target::Main {
                // main is never called: it starts at program index 0
                marks.push((0, BODY, t, Site::Head(0), true));
            }
            let n = code.blocks.len();
            let back = |s: Site| written(t, s, n, &code);
            let mut mark = |name: String, rank: u8, s: Site, anchor: bool| {
                if let Some(a) = labels.get(&name) {
                    marks.push((*a, rank, t, back(s), anchor));
                }
            };
            let last = n.saturating_sub(1);
            mark(t.entry(), CALL, Site::Head(0), true);
            mark(t.exit(), CALL, Site::Tail(last), true);
            // the backend numbers a target's call sites in emission order
            let mut calls = 0;
            for k in emission_order(&code, b.layout.stops()) {
                let blk = &code.blocks[k];
                mark(t.body(k), BODY, Site::Head(k), false);
                if nonempty.contains(&(t, k, At::Head)) {
                    mark(t.step(k, At::Head), STEP, Site::Head(k), false);
                }
                if nonempty.contains(&(t, k, At::Tail)) {
                    mark(t.step(k, At::Tail), STEP, Site::Tail(k), false);
                }
                for (j, i) in blk.body.iter().enumerate() {
                    if matches!(i, Instr::Call { .. }) {
                        mark(t.site(calls), CALL, Site::Instr(k, j), true);
                        calls += 1;
                    } else if nonempty.contains(&(t, k, At::Stmt(j))) {
                        mark(t.step(k, At::Stmt(j)), STEP, Site::Instr(k, j), false);
                    }
                }
                for l in link_labels(&blk.tail) {
                    mark(t.link('s', l), LINK, Site::Tail(k), false);
                }
                for l in link_labels(&blk.head) {
                    mark(t.link('t', l), LINK, Site::Head(k), false);
                }
            }
            if let (Some(&a), Some(i)) = (labels.get(&t.entry()), proc_of(t)) {
                let idx = a as usize;
                if idx >= entries.len() {
                    entries.resize(idx + 1, u32::MAX);
                }
                entries[idx] = i as u32;
            }
        }
        marks.sort_by_key(|m| (m.0, m.1));
        // each target's linkage anchors, by address
        let mut anchors: HashMap<(ProcId, bool), Vec<(u32, Site)>> = HashMap::new();
        for m in marks.iter().filter(|m| m.4) {
            anchors.entry(key(m.2)).or_default().push((m.0, m.3));
        }
        let at = (0..prog.len() as u32)
            .map(|pc| {
                let k = marks.partition_point(|m| m.0 <= pc);
                let Some(&(_, _, t, mut site, _)) = k.checked_sub(1).and_then(|k| marks.get(k))
                else {
                    return (None, 0);
                };
                let anchor = anchors.get(&key(t)).and_then(|a| nearest(a, pc));
                if let Some(s) = anchor.filter(|_| linkage(decode(prog[pc as usize]))) {
                    site = s;
                }
                (proc_of(t), lines.line(proc_of(t), site))
            })
            .collect();
        PcSites { at, entries }
    }

    /// The procedure and line of the instruction at `pc`.
    pub fn at(&self, pc: u32) -> (ProcId, u32) {
        self.at.get(pc as usize).copied().unwrap_or((None, 0))
    }

    /// The procedure whose target starts at `entry`.
    pub fn proc_of_entry(&self, entry: u32) -> ProcId {
        self.entries
            .get(entry as usize)
            .copied()
            .filter(|&v| v != u32::MAX)
            .map(|v| v as usize)
    }
}

/// A target as a map key: its procedure, and whether it is inverted.
fn key(t: Target) -> (ProcId, bool) {
    (proc_of(t), matches!(t, Target::Proc(_, Dir::Backward)))
}

/// The site of the anchor nearest `pc` in `a` (sorted by address), the
/// later one on a tie.
fn nearest(a: &[(u32, Site)], pc: u32) -> Option<Site> {
    let k = a.partition_point(|x| x.0 <= pc);
    let before = k.checked_sub(1).and_then(|k| a.get(k));
    match (before, a.get(k)) {
        (Some(b), Some(n)) if n.0 - pc <= pc - b.0 => Some(n.1),
        (Some(b), _) => Some(b.1),
        (None, n) => n.map(|n| n.1),
    }
}

/// The procedure of a target.
fn proc_of(t: Target) -> ProcId {
    match t {
        Target::Main => None,
        Target::Proc(i, _) => Some(i),
    }
}

/// The R-MIR labels a link names.
fn link_labels(l: &Link) -> Vec<recant_mir::ir::Label> {
    match l {
        Link::Ends(_) => Vec::new(),
        Link::Jump(l, _) => vec![*l],
        Link::Fork(f) => f.labels.to_vec(),
    }
}

/// Site `s` of target `t`'s code (`n` blocks) in the code as written.
fn written(t: Target, s: Site, n: usize, code: &recant_mir::ir::Proc) -> Site {
    if !matches!(t, Target::Proc(_, Dir::Backward)) {
        return s;
    }
    let len = |b: usize| code.blocks.get(b).map_or(0, |x| x.body.len());
    match s {
        Site::Instr(b, k) => Site::Instr(n - 1 - b, len(b) - 1 - k),
        Site::Head(b) => Site::Tail(n - 1 - b),
        Site::Tail(b) => Site::Head(n - 1 - b),
    }
}

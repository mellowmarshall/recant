//! Reversible stack profiling. A call site executes twice, once to send
//! the link and once to receive it. Both executions belong to the caller.
//! The matching entry and exit swaps belong to the callee. In reverse,
//! the site sends to the exit and receives from the entry. The backend
//! implements uncall with a separate, statically inverted `pN_inv` body.
//!
//! A run starts with an empty call stack. For assembled programs prefer
//! [`profile_stack_program`] and [`profile_stack_program_round_trip`].

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::asm::Program;
use crate::code::{Code, Entry};
use crate::isa::{Instr, Reg};
use crate::machine::{Dir, Machine, Res, Trap};
use crate::profile::{OpcodeClass, ProcSpan, ProfileConfig};
use crate::step::{bstep_by, fstep_by};
use crate::trace::step_pc;

/// Maximum retained call depth, excluding the root.
pub const MAX_STACK_DEPTH: usize = 256;
/// Maximum report size including the root and any overflow bucket.
pub const MAX_STACK_PATHS: usize = 4096;

/// A root-to-frame path. Shared names keep recursive paths compact.
pub type StackPath = Vec<Arc<str>>;

/// Dynamic counts at one path. The arrays follow [`OpcodeClass::ALL`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StackCounts {
    /// Instructions executed directly in this frame.
    pub self_steps: u64,
    /// Instructions executed in this frame and all descendants.
    pub inclusive_steps: u64,
    /// Opcode counts for this frame alone.
    pub self_opcodes: [u64; 10],
    /// Opcode counts including all descendants.
    pub inclusive_opcodes: [u64; 10],
    /// Number of dynamic invocations represented by this row.
    pub calls: u64,
    /// True only for the synthetic overflow bucket.
    pub truncated: bool,
}

impl StackCounts {
    fn record(&mut self, class: OpcodeClass) {
        self.self_steps += 1;
        self.self_opcodes[class as usize] += 1;
        self.inclusive_steps += 1;
        self.inclusive_opcodes[class as usize] += 1;
    }

    fn include(&mut self, child: &Self) {
        self.inclusive_steps += child.inclusive_steps;
        for (dst, count) in self
            .inclusive_opcodes
            .iter_mut()
            .zip(child.inclusive_opcodes)
        {
            *dst += count;
        }
    }

    fn merge(&mut self, other: &Self) {
        self.include(other);
        self.calls += other.calls;
        self.self_steps += other.self_steps;
        for (dst, count) in self.self_opcodes.iter_mut().zip(other.self_opcodes) {
            *dst += count;
        }
    }
}

/// Preserve even a caller-supplied frame named `<truncated>`.
pub(crate) fn add_bucket(
    rows: &mut BTreeMap<StackPath, StackCounts>,
    mut parent: StackPath,
    mut counts: StackCounts,
) {
    counts.truncated = true;
    parent.push(Arc::from("<truncated>"));
    let mut suffix = 0;
    while rows.contains_key(&parent) {
        suffix += 1;
        *parent.last_mut().unwrap() = Arc::from(format!("<truncated>#{suffix}"));
    }
    rows.insert(parent, counts);
}

/// One deterministic execution profile, including partial and trapping runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackProfile {
    /// Execution direction.
    pub dir: Dir,
    /// Completed instructions only.
    pub total_steps: u64,
    /// Metered attempts, including the stopping attempt.
    pub attempted_steps: u64,
    /// Stop reason, absent at the step limit.
    pub stop_trap: Option<Trap>,
    /// Largest retained call depth.
    pub max_stack_depth: usize,
    /// Active call depth at the stop, capped at [`MAX_STACK_DEPTH`].
    pub final_stack_depth: usize,
    /// Dynamic calls collapsed by the depth and path limits.
    pub truncated_paths: u64,
    /// Lexicographically ordered paths. The root is first. The synthetic
    /// `<truncated>` row groups omitted self work across all parents.
    /// Retained parents still include their entire subtree.
    pub paths: BTreeMap<StackPath, StackCounts>,
}

impl StackProfile {
    /// Counts for the root frame, present even for zero completed steps.
    pub fn root(&self) -> &StackCounts {
        self.paths.first_key_value().expect("root frame").1
    }
}

/// A stack profile and the exact result of executing the machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackRun {
    /// Final machine and stop condition.
    pub result: Res,
    /// Stack attribution for completed steps.
    pub report: StackProfile,
}

/// Verification of a run followed by a run in the opposite direction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackSymmetry {
    /// Initial direction, which may itself be backward.
    pub forward: StackProfile,
    /// Opposite direction from the first endpoint.
    pub backward: StackProfile,
    /// All machine fields restored after normalizing direction.
    pub state_restored: bool,
    /// Both runs completed the same number of instructions.
    pub steps_symmetric: bool,
    /// Every path, call count and self and inclusive histogram matched.
    pub paths_symmetric: bool,
    /// Clean stops, empty stacks, matching counts and full restoration.
    pub symmetric: bool,
}

/// The compiler names boundaries pN_entry / pN_exit. The handwritten
/// examples also use f / fexit. Explicit spans take precedence.
pub(crate) fn program_config(program: &Program, config: &ProfileConfig) -> ProfileConfig {
    if !config.proc_spans.is_empty() {
        return config.clone();
    }
    let labels = &program.labels;
    let mut cfg = config
        .clone()
        .with_labels(labels, program.machine.prog.len());
    for span in &mut cfg.proc_spans {
        if let Some(exit) = labels.get(&format!("{}_exit", span.name)) {
            span.end_pc = exit.saturating_add(1);
        }
    }
    for (label, &exit) in labels {
        if let Some(name) = label
            .strip_suffix("_exit")
            .or_else(|| label.strip_suffix("exit"))
            && let Some(&entry) = labels.get(name)
            && entry < exit
        {
            cfg.proc_spans
                .push(ProcSpan::new(name, entry, exit.saturating_add(1)));
        }
    }
    cfg
}

struct Procedures {
    names: BTreeMap<u32, (u32, Arc<str>)>,
}

impl Procedures {
    fn root(&self) -> Arc<str> {
        self.names
            .get(&0)
            .map_or_else(|| Arc::from("main"), |(_, n)| n.clone())
    }

    fn new(spans: &[ProcSpan]) -> Self {
        let mut names = BTreeMap::new();
        for span in spans.iter().filter(|s| s.start_pc < s.end_pc) {
            names
                .entry(span.start_pc)
                .or_insert_with(|| (span.end_pc, Arc::from(span.name.as_str())));
        }
        Self { names }
    }

    /// An unlabeled backend site is bracketed by link adjustments, even
    /// for long calls. Use its PC as a direction-independent fallback.
    /// A span may include padding after its exit. The return sequence
    /// ends with NEG link, SWAPBR link even with that padding.
    fn callee(&self, code: &[Entry], site: u32, target: u32, link: Reg) -> Option<Arc<str>> {
        let instr = |pc: u32| code.get(pc as usize).map(|e| e.instr);
        if instr(target) != Some(Instr::Swapbr { d: link }) {
            return None;
        }
        let adjustment = |pc| matches!(instr(pc), Some(Instr::Addi { d, .. }) if d == link);
        let call = adjustment(site.wrapping_sub(1)) && adjustment(site.wrapping_add(1));
        let exit = matches!(instr(target.wrapping_sub(1)), Some(Instr::Neg { d }) if d == link);
        if let Some((&start, (end, name))) = self.names.range(..=target).next_back()
            && start != 0
            && target < *end
            && (call || exit || target == start || target == end - 1)
        {
            return Some(name.clone());
        }
        call.then(|| Arc::from(format!("site@{site}")))
    }
}

/// Only active frames carry return sites. Fold a child into its parent
/// once on return, keeping ordinary instruction accounting constant time.
struct Stack {
    path: StackPath,
    frames: Vec<(u32, StackCounts)>,
    rows: BTreeMap<StackPath, StackCounts>,
    overflow_depth: u64,
    omitted: StackCounts,
    peak: usize,
}

impl Stack {
    fn new(root: Arc<str>) -> Self {
        Self {
            path: vec![root],
            frames: vec![(
                0,
                StackCounts {
                    calls: 1,
                    ..Default::default()
                },
            )],
            rows: BTreeMap::new(),
            overflow_depth: 0,
            omitted: StackCounts::default(),
            peak: 0,
        }
    }

    fn current(&mut self) -> &mut StackCounts {
        &mut self.frames.last_mut().expect("active root").1
    }

    fn record(&mut self, instr: Instr) {
        let class = OpcodeClass::of(instr);
        if self.overflow_depth == 0 {
            self.current().record(class);
        } else {
            self.omitted.record(class);
            let parent = self.current();
            parent.inclusive_steps += 1;
            parent.inclusive_opcodes[class as usize] += 1;
        }
    }

    fn transfer(&mut self, names: &Procedures, code: &[Entry], site: u32, target: u32, link: Reg) {
        if self.overflow_depth == 0
            && self.frames.len() > 1
            && self.frames.last().unwrap().0 == target
        {
            self.pop();
        } else if let Some(name) = names.callee(code, site, target, link) {
            if self.frames.len() > MAX_STACK_DEPTH {
                self.overflow_depth += 1;
                self.omitted.calls += 1;
            } else {
                self.path.push(name);
                self.frames.push((
                    site,
                    StackCounts {
                        calls: 1,
                        ..Default::default()
                    },
                ));
                self.peak = self.peak.max(self.frames.len() - 1);
            }
        } else if self.overflow_depth > 0 {
            self.overflow_depth -= 1;
        }
    }

    fn pop(&mut self) {
        let (_, counts) = self.frames.pop().unwrap();
        if !self.frames.is_empty() {
            self.current().include(&counts);
        }
        if let Some(row) = self.rows.get_mut(&self.path) {
            row.merge(&counts);
        } else {
            self.rows.insert(self.path.clone(), counts);
        }
        self.path.pop();
        self.bound_paths();
    }

    /// Keep the lexicographically smallest paths, so visiting siblings
    /// in reverse order preserves exactly the same prefix-closed tree.
    fn bound_paths(&mut self) {
        while self.rows.len() + usize::from(self.omitted.calls > 0) > MAX_STACK_PATHS {
            let (_, mut row) = self.rows.pop_last().unwrap();
            row.inclusive_steps = row.self_steps;
            row.inclusive_opcodes = row.self_opcodes;
            self.omitted.merge(&row);
        }
    }

    fn finish(mut self, dir: Dir, attempted_steps: u64, stop_trap: Option<Trap>) -> StackProfile {
        let final_stack_depth = self.frames.len() - 1;
        let root = self.path[0].clone();
        while !self.frames.is_empty() {
            self.pop();
        }
        let truncated_paths = self.omitted.calls;
        if truncated_paths > 0 {
            add_bucket(&mut self.rows, vec![root], self.omitted);
        }
        StackProfile {
            dir,
            total_steps: attempted_steps - u64::from(stop_trap.is_some()),
            attempted_steps,
            stop_trap,
            max_stack_depth: self.peak,
            final_stack_depth,
            truncated_paths,
            paths: self.rows,
        }
    }
}

/// Profile a machine with [`ProfileConfig::proc_spans`] and a step limit.
/// A stale code table is ignored. Each attempted step is charged once.
pub fn profile_stack_run(
    mut machine: Machine,
    code: Option<&Code>,
    config: &ProfileConfig,
) -> StackRun {
    let owned;
    let code = match code {
        Some(c) if c.is_of_prog(&machine.prog) => c,
        _ => {
            owned = Code::from_prog(&machine.prog);
            &owned
        }
    };
    let entries = code.entries();
    let names = Procedures::new(&config.proc_spans);
    let mut stack = Stack::new(names.root());
    let mut attempts = 0;
    let mut trap = None;
    for _ in 0..config.step_limit {
        let at = step_pc(&machine);
        let br = machine.br;
        attempts += 1;
        let step = match machine.dir {
            Dir::Forward => fstep_by(&mut machine, code),
            Dir::Backward => bstep_by(&mut machine, code),
        };
        if let Err(t) = step {
            trap = Some(t);
            break;
        }
        let instr = entries[at as usize].instr;
        stack.record(instr);
        if let Instr::Swapbr { d } = instr
            && br == 0
            && machine.br != 0
        {
            stack.transfer(&names, entries, at, step_pc(&machine), d);
        }
    }
    recant_meter::charge(recant_meter::Unit::Emu, attempts);
    let report = stack.finish(machine.dir, attempts, trap);
    let result = match trap {
        Some(t) => Res::Stop(t, machine),
        None => Res::Run(machine),
    };
    StackRun { result, report }
}

/// Profile a program with its assembled procedure names.
pub fn profile_stack_program(program: &Program, config: &ProfileConfig) -> StackRun {
    profile_stack_run(
        program.machine.clone(),
        Some(program.code()),
        &program_config(program, config),
    )
}

fn reverse(result: Res) -> Machine {
    let (Res::Run(mut m) | Res::Stop(_, mut m)) = result;
    m.dir = m.dir.flip();
    m
}

/// Run in both directions and compare the complete state and stack reports.
pub fn profile_stack_round_trip(
    initial: Machine,
    code: Option<&Code>,
    config: &ProfileConfig,
) -> StackSymmetry {
    let first = profile_stack_run(initial.clone(), code, config);
    let second = profile_stack_run(reverse(first.result), code, config);
    let state_restored = reverse(second.result) == initial;
    let (forward, backward) = (first.report, second.report);
    let steps_symmetric = forward.total_steps == backward.total_steps;
    let paths_symmetric = forward.paths == backward.paths
        && forward.max_stack_depth == backward.max_stack_depth
        && forward.truncated_paths == backward.truncated_paths;
    let stops = match initial.dir {
        Dir::Forward => (Some(Trap::THalt), Some(Trap::TPc)),
        Dir::Backward => (Some(Trap::TPc), Some(Trap::THalt)),
    };
    let symmetric = steps_symmetric
        && paths_symmetric
        && state_restored
        && forward.final_stack_depth == 0
        && backward.final_stack_depth == 0
        && (forward.stop_trap, backward.stop_trap) == stops;
    StackSymmetry {
        forward,
        backward,
        state_restored,
        steps_symmetric,
        paths_symmetric,
        symmetric,
    }
}

/// Verify a program in both directions using its assembled procedure names.
pub fn profile_stack_program_round_trip(
    program: &Program,
    config: &ProfileConfig,
) -> StackSymmetry {
    profile_stack_round_trip(
        program.machine.clone(),
        Some(program.code()),
        &program_config(program, config),
    )
}

//! Step-by-step forward and backward PISA-T execution trace capture for
//! `recant-viz --trace FILE.rc`.
//!
//! Compiles any `.rc` source through the real pipeline (`recant-syntax` ->
//! `recant-mir` -> `recant-backend` -> `recant-emu`), executes forward from
//! the requested start store (or the file's first `// run:` line, else all
//! zeros), then executes backward from the forward end store, recording
//! register values, 4-state charge flags (`Charge`), `PC`, `BR`, direction,
//! non-zero data memory, and any stop or `burn` horizon (`THorizon`).

use std::collections::BTreeSet;
use std::path::Path;

use recant_backend::compile_mem;
use recant_backend::exec::Outcome;
use recant_backend::regs::Home;
use recant_emu::disasm::word_text;
use recant_emu::machine::{Dir, Machine};
use recant_emu::trace::step_pc;
use recant_syntax::runs::{runs, word};

use crate::charge_run::{Charge, LIMIT};

/// Default maximum recorded frames per direction (forward and backward).
pub const DEFAULT_MAX_STEPS: usize = 2_000;

/// Options for capturing a `.rc` execution trace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceOptions {
    /// Explicit start store (`vars`, optionally followed by data-memory words).
    /// When `None`, uses the file's first `// run:` line, or all zeros.
    pub store: Option<Vec<u32>>,
    /// Maximum frames stored per execution direction (at least 2).
    pub max_steps: usize,
}

impl Default for TraceOptions {
    fn default() -> TraceOptions {
        TraceOptions {
            store: None,
            max_steps: DEFAULT_MAX_STEPS,
        }
    }
}

/// Direction of a traced step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceDir {
    /// Forward execution (`DIR = 0`).
    Forward,
    /// Backward execution (`DIR = 1`).
    Backward,
}

impl TraceDir {
    /// Stable lowercase key for JSON and CSS classes.
    pub fn key(self) -> &'static str {
        match self {
            TraceDir::Forward => "forward",
            TraceDir::Backward => "backward",
        }
    }
}

/// Summary outcome of one execution direction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TraceOutcome {
    /// Clean termination (`THalt` at main exit forward, `TPc` at 0 backward).
    Done,
    /// Assertion trap (`SAssert` on `CBNZ`/`BNZ`).
    Assert,
    /// Hardware or semantic trap (for example `THorizon`, `TNull`, `TPark`).
    Trap(String),
    /// Hit emulator step limit [`LIMIT`].
    Limit,
    /// Finished with nonzero scratch/park/BR state.
    Unclean,
    /// Backward end violated the entry contract.
    Contract,
}

impl TraceOutcome {
    /// Human-readable short label.
    pub fn label(&self) -> String {
        match self {
            TraceOutcome::Done => "Done".to_string(),
            TraceOutcome::Assert => "Assert".to_string(),
            TraceOutcome::Trap(t) => format!("Trap({t})"),
            TraceOutcome::Limit => "Limit".to_string(),
            TraceOutcome::Unclean => "Unclean".to_string(),
            TraceOutcome::Contract => "Contract".to_string(),
        }
    }

    /// True when the run ended cleanly.
    pub fn is_ok(&self) -> bool {
        matches!(self, TraceOutcome::Done)
    }
}

/// One captured machine state before executing a PISA-T step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceFrame {
    /// 0-based step number within its direction.
    pub dir_step: usize,
    /// Direction of execution.
    pub dir: TraceDir,
    /// Raw machine `PC`.
    pub pc: u32,
    /// Instruction index executed by this step (`step_pc`), or `None` when
    /// at the backward entry boundary (`pc == 0, br == 0`).
    pub exec_pc: Option<u32>,
    /// Branch register (`BR`) as signed 32-bit offset.
    pub br: i32,
    /// `(reg_index, word, charge)` for every register in `active_regs`.
    pub regs: Vec<(usize, u32, Charge)>,
    /// Non-zero data-memory words `(addr, word)`, sorted by address.
    pub mem: Vec<(usize, u32)>,
    /// Optional annotation (start, turnaround, truncation, stop reason).
    pub note: String,
}

/// Complete traced forward-and-backward run of a compiled `.rc` program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceProgram {
    /// Display name (file name or key).
    pub label: String,
    /// Original `.rc` source text.
    pub source: String,
    /// Disassembled PISA-T instructions, indexed by PC.
    pub disasm: Vec<String>,
    /// R-MIR store variable names, in store order.
    pub vars: Vec<String>,
    /// Variable name homed in each register (`None` for scratch/unused regs).
    pub homes: Vec<Option<String>>,
    /// Sorted register indices rendered in the debugger register grid.
    pub active_regs: Vec<usize>,
    /// Initial store passed to forward execution.
    pub start_store: Vec<u32>,
    /// Store reached at the end of forward execution, if it completed cleanly.
    pub end_store: Option<Vec<u32>>,
    /// Store reached at the end of backward execution, if it completed cleanly.
    pub back_store: Option<Vec<u32>>,
    /// Outcome of forward execution.
    pub forward_outcome: TraceOutcome,
    /// Outcome of backward execution (`None` when forward did not finish cleanly).
    pub backward_outcome: Option<TraceOutcome>,
    /// Total forward emulator steps taken (even when truncated).
    pub forward_total: usize,
    /// Total backward emulator steps taken (even when truncated).
    pub backward_total: usize,
    /// True when forward frames were capped by `max_steps`.
    pub truncated_forward: bool,
    /// True when backward frames were capped by `max_steps`.
    pub truncated_backward: bool,
    /// Frame cap per direction used to build `frames`.
    pub max_steps: usize,
    /// Global index in `frames` of the last forward frame (`HALT` turnaround,
    /// immediately before the backward run starts).
    pub turnaround_frame: usize,
    /// Captured frames across forward then backward execution.
    pub frames: Vec<TraceFrame>,
}

/// Parse a comma-separated `--store` argument (`"1, 7, 0xff"`).
pub fn parse_store(raw: &str) -> Result<Vec<u32>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    trimmed
        .split(',')
        .map(|part| word(part).map_err(|e| format!("bad store word {part:?}: {e}")))
        .collect()
}

/// Read `path` from disk and capture its forward/backward trace.
pub fn trace_file(path: &Path, options: &TraceOptions) -> Result<TraceProgram, String> {
    let source = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let label = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "program.rc".to_string());
    trace_with_path(Some(path), &label, &source, options)
}

/// Compile `source` and capture its forward and backward PISA-T execution trace.
pub fn trace_source(
    label: &str,
    source: &str,
    options: &TraceOptions,
) -> Result<TraceProgram, String> {
    trace_with_path(None, label, source, options)
}

fn trace_with_path(
    path: Option<&Path>,
    label: &str,
    source: &str,
    options: &TraceOptions,
) -> Result<TraceProgram, String> {
    let at = |e: String| format!("{label}: {e}");
    let parsed = match path {
        Some(p) => recant_syntax::parse_file(p, source),
        None => recant_syntax::parse(source),
    };
    let ast = parsed.map_err(|d| at(format!("{d:?}")))?;
    let module = recant_mir::lower::lower(&ast).map_err(|d| at(format!("{d:?}")))?;
    let checked = recant_mir::wf::check(&module).map_err(|d| at(format!("{d:?}")))?;

    let start_store = match &options.store {
        Some(ws) => {
            if ws.len() < module.vars.len() {
                return Err(at(format!(
                    "--store has {} words, but the program declares {} store variables",
                    ws.len(),
                    module.vars.len()
                )));
            }
            ws.clone()
        }
        None => match runs(source).map_err(at)?.into_iter().next() {
            Some(line) => {
                if line.start.len() < module.vars.len() {
                    return Err(at("first // run: line is shorter than the store".into()));
                }
                line.start
            }
            None => vec![0; module.vars.len()],
        },
    };

    let msize = start_store.len() - module.vars.len();
    let compiled = compile_mem(&checked, msize as u32).map_err(|e| at(e.to_string()))?;
    let disasm: Vec<String> = compiled
        .program
        .machine
        .prog
        .iter()
        .map(|&w| word_text(w))
        .collect();
    let reg_count = compiled.program.machine.regs.len();
    let mut homes = vec![None; reg_count];
    let mut active_set = BTreeSet::new();
    for (i, name) in module.vars.iter().enumerate() {
        if let Home::Reg(r) = compiled.layout.home(i) {
            homes[r.index()] = Some(name.clone());
            active_set.insert(r.index());
        }
    }

    let cap = options.max_steps.max(2);
    let m_fwd = compiled
        .try_load(&start_store, Dir::Forward)
        .map_err(|e| at(e.to_string()))?;
    let fwd = capture_dir(&compiled, m_fwd, TraceDir::Forward, cap, disasm.len())?;

    let (end_store, bwd_opt) = match &fwd.outcome {
        TraceOutcome::Done => {
            let end = fwd.store.clone().unwrap_or_default();
            let m_bwd = compiled.load(&end, Dir::Backward);
            let bwd = capture_dir(&compiled, m_bwd, TraceDir::Backward, cap, disasm.len())?;
            (Some(end), Some(bwd))
        }
        _ => (None, None),
    };

    for f in fwd
        .frames
        .iter()
        .chain(bwd_opt.iter().flat_map(|b| b.frames.iter()))
    {
        for (r, &(_, c)) in f.all_regs.iter().enumerate() {
            if c != Charge::Zero {
                active_set.insert(r);
            }
        }
    }
    if active_set.is_empty() && reg_count > 1 {
        active_set.insert(1);
    }
    let active_regs: Vec<usize> = active_set.into_iter().collect();

    let mut frames =
        Vec::with_capacity(fwd.frames.len() + bwd_opt.as_ref().map_or(0, |b| b.frames.len()));
    let fwd_len = fwd.frames.len();
    for (idx, mut rf) in fwd.frames.into_iter().enumerate() {
        let mut note = std::mem::take(&mut rf.note);
        if idx == 0 && note.is_empty() {
            note = "Start (forward)".to_string();
        }
        if idx + 1 == fwd_len {
            let end_note = match &fwd.outcome {
                TraceOutcome::Done => "HALT (forward end / turnaround)".to_string(),
                other => format!("Forward stop: {}", other.label()),
            };
            note = join_note(note, &end_note, idx == 0);
        }
        frames.push(project_frame(rf, &active_regs, note));
    }

    let turnaround_frame = frames.len().saturating_sub(1);
    let mut backward_outcome = None;
    let mut back_store = None;
    let mut backward_total = 0;
    let mut truncated_backward = false;

    if let Some(bwd) = bwd_opt {
        backward_total = bwd.total;
        truncated_backward = bwd.truncated;
        back_store = bwd.store;
        let bwd_len = bwd.frames.len();
        let bwd_out = bwd.outcome;
        for (idx, mut rf) in bwd.frames.into_iter().enumerate() {
            let mut note = std::mem::take(&mut rf.note);
            if idx == 0 && note.is_empty() {
                note = "Start backward from HALT".to_string();
            }
            if idx + 1 == bwd_len {
                let end_note = match &bwd_out {
                    TraceOutcome::Done => {
                        if back_store.as_deref() == Some(start_store.as_slice()) {
                            "Restored exact start store".to_string()
                        } else {
                            "Backward done".to_string()
                        }
                    }
                    other => format!("Backward stop: {}", other.label()),
                };
                note = join_note(note, &end_note, idx == 0);
            }
            frames.push(project_frame(rf, &active_regs, note));
        }
        backward_outcome = Some(bwd_out);
    }

    Ok(TraceProgram {
        label: label.to_string(),
        source: source.to_string(),
        disasm,
        vars: module.vars,
        homes,
        active_regs,
        start_store,
        end_store,
        back_store,
        forward_outcome: fwd.outcome,
        backward_outcome,
        forward_total: fwd.total,
        backward_total,
        truncated_forward: fwd.truncated,
        truncated_backward,
        max_steps: cap,
        turnaround_frame,
        frames,
    })
}

struct RawFrame {
    dir_step: usize,
    dir: TraceDir,
    pc: u32,
    exec_pc: Option<u32>,
    br: i32,
    all_regs: Vec<(u32, Charge)>,
    mem: Vec<(usize, u32)>,
    note: String,
}

struct DirCapture {
    frames: Vec<RawFrame>,
    total: usize,
    truncated: bool,
    outcome: TraceOutcome,
    store: Option<Vec<u32>>,
}

fn snapshot(
    m: &Machine,
    dir_step: usize,
    dir: TraceDir,
    prog_len: usize,
    note: String,
) -> Result<RawFrame, String> {
    let mut all_regs = Vec::with_capacity(m.regs.len());
    for (r, &w) in m.regs.iter().enumerate() {
        let charge = Charge::of(m, r)?;
        all_regs.push((w, charge));
    }
    let epc = step_pc(m);
    let exec_pc = ((epc as usize) < prog_len).then_some(epc);
    let mem: Vec<(usize, u32)> = m
        .mem
        .iter()
        .enumerate()
        .filter(|(_, w)| **w != 0)
        .map(|(a, w)| (a, *w))
        .collect();
    Ok(RawFrame {
        dir_step,
        dir,
        pc: m.pc,
        exec_pc,
        br: m.br as i32,
        all_regs,
        mem,
        note,
    })
}

#[derive(Default)]
struct OverflowBuf {
    step: usize,
    pc: u32,
    exec_pc: Option<u32>,
    br: i32,
    regs: Vec<u32>,
    park: Vec<u32>,
    mem: Vec<u32>,
    has_value: bool,
}

impl OverflowBuf {
    fn record(&mut self, m: &Machine, step: usize, prog_len: usize) {
        self.step = step;
        self.pc = m.pc;
        let epc = step_pc(m);
        self.exec_pc = ((epc as usize) < prog_len).then_some(epc);
        self.br = m.br as i32;
        self.regs.clear();
        self.regs.extend_from_slice(&m.regs);
        self.park.clear();
        self.park.extend_from_slice(&m.park);
        self.mem.clear();
        self.mem.extend_from_slice(&m.mem);
        self.has_value = true;
    }

    fn into_frame(self, dir: TraceDir, note: String) -> Result<RawFrame, String> {
        let mut all_regs = Vec::with_capacity(self.regs.len());
        for (r, &w) in self.regs.iter().enumerate() {
            let pf = self.park.get(r).copied().unwrap_or(0);
            let charge = match pf {
                recant_emu::machine::LIVE if r == 0 || w == 0 => Charge::Zero,
                recant_emu::machine::LIVE => Charge::Live,
                recant_emu::machine::PEAK => Charge::Peak,
                recant_emu::machine::NULL_ZERO => Charge::NullZero,
                f => return Err(format!("r{r}: park flag {f} is no state")),
            };
            all_regs.push((w, charge));
        }
        let mem = self
            .mem
            .into_iter()
            .enumerate()
            .filter(|(_, w)| *w != 0)
            .collect();
        Ok(RawFrame {
            dir_step: self.step,
            dir,
            pc: self.pc,
            exec_pc: self.exec_pc,
            br: self.br,
            all_regs,
            mem,
            note,
        })
    }
}

fn capture_dir(
    compiled: &recant_backend::Compiled,
    initial: Machine,
    dir: TraceDir,
    cap: usize,
    prog_len: usize,
) -> Result<DirCapture, String> {
    let mut frames = Vec::with_capacity(cap.min(256));
    let mut overflow = OverflowBuf::default();
    let mut total = 0usize;
    let mut bad = None;
    let head_keep = cap.saturating_sub(1);

    let out = compiled.run_seen(initial, LIMIT, |m| {
        if bad.is_some() {
            return;
        }
        let step_no = total;
        total += 1;
        if frames.len() < head_keep {
            match snapshot(m, step_no, dir, prog_len, String::new()) {
                Ok(rf) => frames.push(rf),
                Err(e) => bad = Some(e),
            }
        } else {
            overflow.record(m, step_no, prog_len);
        }
    });
    if let Some(e) = bad {
        return Err(e);
    }

    let truncated = total > cap;
    if overflow.has_value {
        let note = if truncated {
            format!("Truncated: kept first {head_keep} of {total} steps + final")
        } else {
            String::new()
        };
        frames.push(overflow.into_frame(dir, note)?);
    }

    let (outcome, store) = match out {
        Outcome::Done(s) => (TraceOutcome::Done, Some(s)),
        Outcome::Assert(_) => (TraceOutcome::Assert, None),
        Outcome::Trap(t, _) => (TraceOutcome::Trap(t.to_string()), None),
        Outcome::Limit => (TraceOutcome::Limit, None),
        Outcome::Unclean(_) => (TraceOutcome::Unclean, None),
        Outcome::Contract(_) => (TraceOutcome::Contract, None),
    };

    Ok(DirCapture {
        frames,
        total,
        truncated,
        outcome,
        store,
    })
}

fn join_note(existing: String, suffix: &str, replace_start: bool) -> String {
    if existing.is_empty() || replace_start {
        suffix.to_string()
    } else {
        format!("{existing} · {suffix}")
    }
}

fn project_frame(rf: RawFrame, active_regs: &[usize], note: String) -> TraceFrame {
    let regs = active_regs
        .iter()
        .filter_map(|&r| rf.all_regs.get(r).map(|&(w, c)| (r, w, c)))
        .collect();
    TraceFrame {
        dir_step: rf.dir_step,
        dir: rf.dir,
        pc: rf.pc,
        exec_pc: rf.exec_pc,
        br: rf.br,
        regs,
        mem: rf.mem,
        note,
    }
}

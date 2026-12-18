//! Intra-block data-dependence DAG and Invariant-9 pairing predicates for the
//! Pass 3 reversible R-MIR scheduler (`crate::sched`, issues #879, #920, #27,
//! #36).
//!
//! Within a basic block (bounded by `If`/`Loop` control links), every SSA
//! `Value` maps to its store variable slot (`crate::ancilla::slots`). Edges
//! preserve RAW, WAR, and WAW on store slots, total ordering among
//! `Instr::Mem` accesses and `Instr::Call`s, and full barriers at
//! `Instr::Flag` and at call sites without an exact callee footprint
//! ([`crate::sched::calls`], issue #909). An exact call reads its callee's
//! transitive `touch` slots and writes its transitive `writes` slots. Because
//! every in-place R-MIR instruction satisfies `writes ⊆ reads` and its inverse
//! touches the exact same slots, every topological sort of this DAG preserves
//! exact forward AND backward bijection semantics on every slot word. SSA
//! linearity (`wf::check`) holds for the sorted body as is when no
//! instruction crosses an exact call; when one does, the call still consumes
//! the crossing instruction's slot at the value level, so the sorted body is
//! well formed only after [`crate::sched::calls::rethread`] renames each use
//! to the live value of its slot.
//!
//! **Assertion guards** (issue #920). A superblock of
//! [`crate::sched::guards`] holds one guard node per assertion-only diamond:
//! it reads the slots of its exit assertion, writes nothing, and can stop
//! (`SAssert`), so it stays totally ordered with every other guard, memory
//! access, and call ([`HazardKind::GuardOrder`]), and RAW/WAR keep every
//! writer of an asserted slot on its own side.

use crate::ancilla;
use crate::sched::calls::Footprints;
use recant_mir::ir::{BinOp, Block, Expr, Instr, Link, Module, Proc, UpdateOp, Value};
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;

/// Functional sub-island class of an R-MIR instruction, used to spread heavy
/// active capacitance across cycles (UNCALIBRATED `[I]` relative weights: no
/// `#23` gate criterion covers them; matching `recant-core-model::uop::Class`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Island {
    /// Multiply / MAC (`*`): heaviest active capacitance.
    Mul,
    /// Data memory access (`EXCH`, `MXOR`): 5-ramp bank port.
    Mem,
    /// Adder / subtractor / compare (`+=`, `-=`, `+`, `-`, `<`, `==`).
    Add,
    /// Shifter / rotator (`rotl=`, `rotr=`, `<<`, `>>`).
    Shift,
    /// Bitwise logic (`^=`, `^`, `&`, `|`).
    Logic,
    /// Register swap (`<=>`).
    Move,
    /// Procedure call or assertion guard (a control transfer), or
    /// park/wake/burn flag barrier.
    Barrier,
}

impl Island {
    /// Relative active-capacitance scheduling weight (`[I]`, UNCALIBRATED).
    pub const fn weight(self) -> u32 {
        match self {
            Island::Mul => 64,
            Island::Mem => 16,
            Island::Add => 8,
            Island::Shift => 4,
            Island::Logic => 2,
            Island::Move => 1,
            Island::Barrier => 0,
        }
    }

    /// True for heavy functional sub-islands that benefit from temporal
    /// spreading across adjacent cycles and dual-issue lanes.
    pub const fn is_heavy(self) -> bool {
        matches!(
            self,
            Island::Mul | Island::Mem | Island::Add | Island::Shift
        )
    }

    /// Higher-weight island of `self` and `other`.
    const fn heavier(self, other: Island) -> Island {
        if self.weight() >= other.weight() {
            self
        } else {
            other
        }
    }

    /// Classify an R-MIR instruction into its dominant functional sub-island.
    pub fn of_instr(i: &Instr) -> Island {
        match i {
            Instr::Update { op, e, .. } => {
                let op_island = match op {
                    UpdateOp::Add | UpdateOp::Sub => Island::Add,
                    UpdateOp::Rotl | UpdateOp::Rotr => Island::Shift,
                    UpdateOp::Xor => Island::Logic,
                };
                op_island.heavier(expr_island(e))
            }
            Instr::Mem { .. } => Island::Mem,
            Instr::Swap { .. } => Island::Move,
            Instr::Flag { .. } | Instr::Call { .. } => Island::Barrier,
        }
    }
}

fn expr_island(e: &Expr) -> Island {
    match e {
        Expr::Lit(_) | Expr::Val(_) => Island::Logic,
        Expr::Not(a) => Island::Add.heavier(expr_island(a)),
        Expr::Shift(_, a, _) => Island::Shift.heavier(expr_island(a)),
        Expr::Bin(op, a, b) => {
            let own = match op {
                BinOp::Mul => Island::Mul,
                BinOp::Add | BinOp::Sub | BinOp::Lt | BinOp::Eq => Island::Add,
                BinOp::Xor | BinOp::And | BinOp::Or => Island::Logic,
                BinOp::Shl | BinOp::Shr | BinOp::Sar => Island::Shift,
                _ => Island::Barrier,
            };
            own.heavier(expr_island(a)).heavier(expr_island(b))
        }
        Expr::Wide(..) => Island::Barrier,
    }
}

/// Does a `^=` expression lower without backend scratch temporaries?
fn direct_xor_operand(e: &Expr) -> bool {
    match e {
        Expr::Val(_) | Expr::Lit(_) => true,
        Expr::Shift(_, a, _) => matches!(a.as_ref(), Expr::Val(_)),
        Expr::Bin(BinOp::And | BinOp::Or | BinOp::Lt, a, b) => {
            matches!(a.as_ref(), Expr::Val(_)) && matches!(b.as_ref(), Expr::Val(_))
        }
        Expr::Bin(BinOp::Xor, a, b) => direct_xor_operand(a) && direct_xor_operand(b),
        _ => false,
    }
}

/// Does a `+=` / `-=` expression lower without backend scratch temporaries?
fn direct_add_operand(e: &Expr) -> bool {
    match e {
        Expr::Val(_) => true,
        Expr::Lit(k) => {
            let s = *k as i32;
            (-32_767..=32_767).contains(&s)
        }
        Expr::Bin(BinOp::Mul, a, b) => {
            matches!(a.as_ref(), Expr::Val(_)) && matches!(b.as_ref(), Expr::Val(_))
        }
        Expr::Bin(BinOp::Add | BinOp::Sub, a, b) => direct_add_operand(a) && direct_add_operand(b),
        _ => false,
    }
}

/// Conservative estimate of whether backend instruction selection uses a
/// scratch temporary register for `i` (which could serialize adjacent bundles).
pub fn likely_uses_temp(i: &Instr) -> bool {
    match i {
        Instr::Update { op, e, .. } => match op {
            UpdateOp::Xor => !direct_xor_operand(e),
            UpdateOp::Add | UpdateOp::Sub => !direct_add_operand(e),
            UpdateOp::Rotl | UpdateOp::Rotr => !matches!(e, Expr::Lit(_)),
        },
        Instr::Mem { addr, .. } => !matches!(addr, Expr::Val(_)),
        Instr::Swap { .. } | Instr::Flag { .. } | Instr::Call { .. } => false,
    }
}

/// Register-file operands that the issuing PISA op of `i` reads in ID
/// (`recant-core-model::tank` charges one `READ_SE` pulse per operand on the
/// mid-cycle phase of every issue group): 3 for the three-operand forms
/// (`MAC`, `ANDX`, `ORX`, `SLTUX`), 1 for an immediate form, a flag op, or a
/// call's `SWAPBR r31`, and 2 for a two-operand op (or the last op of a
/// temporary's code), swap, or memory access (UNCALIBRATED model of
/// `recant-backend` selection, like [`likely_uses_temp`]).
pub fn issue_reads(i: &Instr) -> u32 {
    match i {
        Instr::Update {
            e: Expr::Lit(_), ..
        } if !likely_uses_temp(i) => 1,
        Instr::Update { op, e, .. } if !likely_uses_temp(i) => match (op, e) {
            (UpdateOp::Xor, Expr::Bin(BinOp::And | BinOp::Or | BinOp::Lt, ..))
            | (UpdateOp::Add | UpdateOp::Sub, Expr::Bin(BinOp::Mul, ..)) => 3,
            _ => 2,
        },
        Instr::Flag { .. } | Instr::Call { .. } => 1,
        Instr::Update { .. } | Instr::Swap { .. } | Instr::Mem { .. } => 2,
    }
}

/// The code a block falls into after its last instruction, for the greedy
/// pairing walk (UNCALIBRATED model of `recant-backend` procedure exits).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Exit {
    /// Another block, `main`'s `HALT`, or unknown code: nothing pairs.
    #[default]
    Opaque,
    /// A calling procedure's return: `EXCH r31, [r30]` restores its link
    /// (a data-memory access on reserved registers, two operand reads).
    Restore,
    /// A leaf procedure's return: the `ADDI r31` exit fix-up (one read).
    Return,
}

impl Exit {
    /// The exit of a block of procedure `p` of `m` whose tail is `tail`.
    pub fn of(m: &Module, p: &Proc, tail: &Link) -> Exit {
        if std::ptr::eq(p, &m.main) || !matches!(tail, Link::Ends(_)) {
            return Exit::Opaque;
        }
        let call = |i: &Instr| matches!(i, Instr::Call { .. });
        if p.blocks.iter().any(|b| b.body.iter().any(call)) {
            Exit::Restore
        } else {
            Exit::Return
        }
    }
}

/// Kind of dependence edge between two instructions (`earlier < later`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HazardKind {
    /// Read-after-write on a store slot (`earlier` writes, `later` reads).
    Raw,
    /// Write-after-read on a store slot (`earlier` reads, `later` writes).
    War,
    /// Write-after-write on a store slot (both write the same slot).
    Waw,
    /// Total ordering between data-memory accesses (`Instr::Mem`).
    MemOrder,
    /// Total ordering between an exact-footprint `Instr::Call` and another
    /// call or data-memory access (either may stop the run).
    CallOrder,
    /// Total ordering between an assertion guard and another guard, call,
    /// or data-memory access (each may stop the run).
    GuardOrder,
    /// Park/wake/burn flag barrier (`Instr::Flag`).
    FlagBarrier,
    /// Procedure call barrier (`Instr::Call` without an exact footprint).
    CallBarrier,
}

/// A dependence violation detected by [`Dag::verify_order`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HazardError {
    /// Original index of the predecessor instruction.
    pub earlier: usize,
    /// Original index of the successor instruction.
    pub later: usize,
    /// Kind of dependence violated (or `None` for a non-permutation).
    pub kind: Option<HazardKind>,
    /// Human-readable reason.
    pub detail: String,
}

impl fmt::Display for HazardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.detail)
    }
}

/// One node in a block's intra-block dependence DAG.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// Original index in `block.body`.
    pub idx: usize,
    /// Sorted, deduplicated store slots read (includes `writes` for in-place ops).
    pub reads: Vec<usize>,
    /// Sorted, deduplicated store slots written.
    pub writes: Vec<usize>,
    /// Dominant functional sub-island.
    pub island: Island,
    /// True for `Instr::Mem`.
    pub is_mem: bool,
    /// True for `Instr::Flag`.
    pub is_flag: bool,
    /// True for `Instr::Call`.
    pub is_call: bool,
    /// True for an `Instr::Call` scheduled by its exact callee footprint
    /// ([`Footprints::site`]); false for barrier calls and non-calls.
    pub call_exact: bool,
    /// True for an assertion-only diamond's exit assertion
    /// ([`crate::sched::guards`]): reads only, may stop with `SAssert`.
    pub is_guard: bool,
    /// True when the guard's `if 1` entry emits a leading `XORI r7, 1`.
    pub guard_lead: bool,
    /// True when the guard's exit assertion emits trailing clear code.
    pub guard_trail: bool,
    /// True if backend selection is likely to use a scratch temporary.
    pub uses_temp: bool,
    /// Register-file operands its issuing op reads in ID ([`issue_reads`]).
    pub rf_reads: u32,
    /// Immediate predecessors in the DAG (sorted, deduplicated).
    pub preds: Vec<usize>,
    /// Immediate successors in the DAG (sorted, deduplicated).
    pub succs: Vec<usize>,
    /// Longest-path height (in edges) from this node to a sink.
    pub height: usize,
}

impl Node {
    /// True for `Instr::Flag` or an `Instr::Call` without an exact footprint.
    pub fn is_barrier(&self) -> bool {
        self.is_flag || (self.is_call && !self.call_exact)
    }

    /// True for nodes that may stop the run or touch data memory and so stay
    /// totally ordered among themselves (`Instr::Mem`, `Instr::Call`, and
    /// assertion guards).
    pub fn is_ordered_effect(&self) -> bool {
        self.is_mem || self.is_call || self.is_guard
    }

    /// The node of instruction `ins` at index `idx` of a block (or
    /// superblock) whose value-to-slot map is `slot` with `vars` store
    /// variables, using `calls` for exact callee footprints.
    pub fn of_instr(
        idx: usize,
        ins: &Instr,
        slot: &HashMap<Value, usize>,
        calls: &Footprints,
        vars: usize,
    ) -> Node {
        let mut reads = Vec::new();
        let mut writes = Vec::new();
        let mut call_exact = false;
        let inplace = |v: &Value, reads: &mut Vec<usize>, writes: &mut Vec<usize>| {
            if let Some(&s) = slot.get(v) {
                writes.push(s);
                reads.push(s);
            }
        };
        let read_expr = |e: &Expr, reads: &mut Vec<usize>| {
            e.each_value(&mut |v| {
                if let Some(&s) = slot.get(&v) {
                    reads.push(s);
                }
            })
        };
        match ins {
            Instr::Update { src, e, .. } => {
                inplace(src, &mut reads, &mut writes);
                read_expr(e, &mut reads);
            }
            Instr::Swap { src, .. } => {
                inplace(&src.0, &mut reads, &mut writes);
                inplace(&src.1, &mut reads, &mut writes);
            }
            Instr::Mem { src, addr, .. } => {
                inplace(src, &mut reads, &mut writes);
                read_expr(addr, &mut reads);
            }
            Instr::Flag { src, .. } => inplace(src, &mut reads, &mut writes),
            Instr::Call { .. } => {
                if let Some(fp) = calls.site(ins, slot, vars) {
                    call_exact = true;
                    reads.extend(&fp.reads);
                    writes.extend(&fp.writes);
                } else {
                    reads.extend(0..vars);
                    writes.extend(0..vars);
                }
            }
        }
        reads.sort_unstable();
        reads.dedup();
        writes.sort_unstable();
        writes.dedup();
        Node {
            idx,
            reads,
            writes,
            island: Island::of_instr(ins),
            is_mem: matches!(ins, Instr::Mem { .. }),
            is_flag: matches!(ins, Instr::Flag { .. }),
            is_call: matches!(ins, Instr::Call { .. }),
            call_exact,
            is_guard: false,
            guard_lead: false,
            guard_trail: false,
            uses_temp: likely_uses_temp(ins),
            rf_reads: issue_reads(ins),
            preds: Vec::new(),
            succs: Vec::new(),
            height: 0,
        }
    }
}

/// Sorted slice intersection test in `O(|a| + |b|)`.
fn overlaps(a: &[usize], b: &[usize]) -> bool {
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Equal => return true,
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
        }
    }
    false
}

/// Exact intra-block dependence DAG for one basic block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dag {
    /// Number of store variables (`block.head.values().len()`).
    pub vars: usize,
    /// One node per instruction in `block.body`, indexed by original position.
    pub nodes: Vec<Node>,
    /// The code after the last instruction ([`Exit::Opaque`] unless set).
    pub exit: Exit,
}

impl Dag {
    /// Build the exact dependence DAG for `block`, using `calls` for exact
    /// callee footprints ([`Footprints::opaque`] keeps every call a barrier).
    ///
    /// **Precondition:** `block` must come from a well-formed module
    /// (`recant_mir::wf::check`), matching [`ancilla::slots`], and `calls`
    /// must be [`Footprints::of`] that module (or opaque).
    pub fn build(block: &Block, calls: &Footprints) -> Dag {
        let vars = block.head.values().len();
        let slot = ancilla::slots(block);
        let nodes = block
            .body
            .iter()
            .enumerate()
            .map(|(idx, ins)| Node::of_instr(idx, ins, &slot, calls, vars))
            .collect();
        Dag::from_nodes(vars, nodes)
    }

    /// Connect the dependence edges and heights of `nodes` (each with empty
    /// `preds`, `succs`, and `height`, indexed by position) over `vars`
    /// store slots.
    pub fn from_nodes(vars: usize, nodes: Vec<Node>) -> Dag {
        let mut dag = Dag {
            vars,
            nodes,
            exit: Exit::Opaque,
        };
        dag.connect_edges();
        dag.compute_heights();
        dag
    }

    fn add_edge(&mut self, from: usize, to: usize) {
        if from >= to {
            return;
        }
        if !self.nodes[from].succs.contains(&to) {
            self.nodes[from].succs.push(to);
            self.nodes[to].preds.push(from);
        }
    }

    fn connect_edges(&mut self) {
        let n = self.nodes.len();
        let mut last_write: Vec<Option<usize>> = vec![None; self.vars];
        let mut reads_since: Vec<Vec<usize>> = vec![Vec::new(); self.vars];
        let mut last_effect: Option<usize> = None;
        let mut last_barrier: Option<usize> = None;
        let mut seg_start: usize = 0;

        for i in 0..n {
            if self.nodes[i].is_barrier() {
                for k in seg_start..i {
                    self.add_edge(k, i);
                }
                if let Some(prev) = last_barrier {
                    self.add_edge(prev, i);
                }
                last_write.fill(None);
                for rs in &mut reads_since {
                    rs.clear();
                }
                last_effect = None;
                last_barrier = Some(i);
                seg_start = i + 1;
                continue;
            }

            if let Some(prev) = last_barrier {
                self.add_edge(prev, i);
            }

            let reads = self.nodes[i].reads.clone();
            let writes = self.nodes[i].writes.clone();

            // RAW: prior write of any read slot must precede `i`.
            for &s in &reads {
                if let Some(w) = last_write[s] {
                    self.add_edge(w, i);
                }
            }
            // WAW + WAR: prior write and all prior reads of any written slot must precede `i`.
            for &s in &writes {
                if let Some(w) = last_write[s] {
                    self.add_edge(w, i);
                }
                let prior_reads = std::mem::take(&mut reads_since[s]);
                for r in prior_reads {
                    self.add_edge(r, i);
                }
            }
            // Record read-only slots for future WAR edges.
            for &s in &reads {
                if !writes.contains(&s) {
                    reads_since[s].push(i);
                }
            }
            for &s in &writes {
                last_write[s] = Some(i);
            }
            // Effect ordering: serialize all `Instr::Mem` accesses and calls.
            if self.nodes[i].is_ordered_effect() {
                if let Some(m) = last_effect {
                    self.add_edge(m, i);
                }
                last_effect = Some(i);
            }
        }

        for node in &mut self.nodes {
            node.preds.sort_unstable();
            node.succs.sort_unstable();
        }
    }

    fn compute_heights(&mut self) {
        for i in (0..self.nodes.len()).rev() {
            let h = self.nodes[i]
                .succs
                .iter()
                .map(|&s| self.nodes[s].height + 1)
                .max()
                .unwrap_or(0);
            self.nodes[i].height = h;
        }
    }

    /// Direct hazard kind between `earlier` and `later` (`earlier < later`), if any.
    pub fn hazard_between(&self, earlier: usize, later: usize) -> Option<HazardKind> {
        let (a, b) = (&self.nodes[earlier], &self.nodes[later]);
        if (a.is_call && !a.call_exact) || (b.is_call && !b.call_exact) {
            return Some(HazardKind::CallBarrier);
        }
        if a.is_flag || b.is_flag {
            return Some(HazardKind::FlagBarrier);
        }
        if overlaps(&a.writes, &b.writes) {
            return Some(HazardKind::Waw);
        }
        if overlaps(&a.writes, &b.reads) {
            return Some(HazardKind::Raw);
        }
        if overlaps(&a.reads, &b.writes) {
            return Some(HazardKind::War);
        }
        if a.is_mem && b.is_mem {
            return Some(HazardKind::MemOrder);
        }
        if (a.is_guard || b.is_guard) && a.is_ordered_effect() && b.is_ordered_effect() {
            return Some(HazardKind::GuardOrder);
        }
        if a.is_ordered_effect() && b.is_ordered_effect() {
            return Some(HazardKind::CallOrder);
        }
        None
    }

    /// Invariant-9 bidirectional disjointness and structural pairing rule,
    /// matching `recant-core-model/src/bundle.rs`:
    /// `W_A ∩ (R_B ∪ W_B) = ∅ ∧ W_B ∩ (R_A ∪ W_A) = ∅`, neither is a barrier,
    /// a call, or a guard (a control transfer), and at most one is a
    /// data-memory access.
    pub fn can_pair(&self, a: usize, b: usize) -> bool {
        if a == b {
            return false;
        }
        let (na, nb) = (&self.nodes[a], &self.nodes[b]);
        if na.is_barrier()
            || nb.is_barrier()
            || na.is_call
            || nb.is_call
            || na.is_guard
            || nb.is_guard
            || (na.is_mem && nb.is_mem)
        {
            return false;
        }
        !overlaps(&na.writes, &nb.reads)
            && !overlaps(&na.writes, &nb.writes)
            && !overlaps(&nb.writes, &na.reads)
            && !overlaps(&nb.writes, &na.writes)
    }

    /// [`Self::can_pair`] plus no shared backend temporary-register collision
    /// (`!(a.uses_temp && b.uses_temp)`).
    pub fn clean_pair(&self, a: usize, b: usize) -> bool {
        self.can_pair(a, b) && !(self.nodes[a].uses_temp && self.nodes[b].uses_temp)
    }

    /// Contiguous barrier-free instruction index ranges within the block.
    pub fn segments(&self) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let mut start = 0usize;
        for (i, node) in self.nodes.iter().enumerate() {
            if node.is_barrier() {
                if start < i {
                    out.push(start..i);
                }
                start = i + 1;
            }
        }
        if start < self.nodes.len() {
            out.push(start..self.nodes.len());
        }
        out
    }

    /// Verify that `order` is a valid topological ordering of the DAG (preserving
    /// every RAW, WAR, WAW, memory, call-order, guard-order, flag, and
    /// call-barrier edge).
    pub fn verify_order(&self, order: &[usize]) -> Result<(), HazardError> {
        let n = self.nodes.len();
        if order.len() != n {
            return Err(HazardError {
                earlier: 0,
                later: 0,
                kind: None,
                detail: format!("schedule length {} != block length {n}", order.len()),
            });
        }
        let mut pos = vec![usize::MAX; n];
        for (p, &idx) in order.iter().enumerate() {
            if idx >= n || pos[idx] != usize::MAX {
                return Err(HazardError {
                    earlier: idx,
                    later: idx,
                    kind: None,
                    detail: format!("schedule is not a permutation of 0..{n} (bad index {idx})"),
                });
            }
            pos[idx] = p;
        }
        for u in 0..n {
            for &v in &self.nodes[u].succs {
                if pos[u] >= pos[v] {
                    let kind = self.hazard_between(u, v);
                    return Err(HazardError {
                        earlier: u,
                        later: v,
                        kind,
                        detail: format!(
                            "dependence {kind:?} violated: instr {u} scheduled at {} after instr {v} at {}",
                            pos[u], pos[v]
                        ),
                    });
                }
            }
        }
        Ok(())
    }
}

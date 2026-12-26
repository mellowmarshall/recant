//! Per-call frames for the open slots of recursive procedures
//! (spec/lang/README.md, Slots): a `call` or `uncall` on a call-graph cycle
//! with its caller, made inside the caller's open scopes, moves each open
//! word to the hidden frame stack before the call (`w <=> fs[sp]; sp += 1`)
//! and back after it (`sp -= 1; w <=> fs[sp]`, in reverse order). The
//! sequence is its own mirror, so `uncall` and backward runs need no rule.

use crate::arrays::{ArrayAccessKind, ArrayInfo, ArrayLayout};
use crate::params::{RawProc, RawStmt};
use crate::scoped::{Locals, desugar};
use crate::types::ScalarType;
use crate::wide_places::CORE_LANES;
use recant_ast::ast::{BinOp, Expr, ExprKind, MemOp, Name, StmtKind, UpdateOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

/// The words of the hidden frame stack.
pub(crate) const FRAME_WORDS: u32 = 64;

impl Locals {
    /// The store words of the open scopes, outermost first: locals, `for`
    /// indices, `let` temporaries, wide lanes and local records' scalar
    /// fields. Local arrays are not moved (README, Known limit).
    pub(crate) fn frame_words(&self) -> Vec<String> {
        let mut out = Vec::new();
        for o in &self.open {
            match &o.record {
                None if o.ty.is_wide() => {
                    out.extend(CORE_LANES.map(|lane| format!("{}{lane}", o.slot)));
                }
                None => out.push(o.slot.clone()),
                Some(root) => {
                    if let Some(ty) = self.struct_params.get(root) {
                        let fields = self.structs.leaf_scalars(ty).into_iter();
                        out.extend(fields.map(|rel| format!("{root}.{rel}")));
                    }
                }
            }
        }
        out
    }
}

/// The hidden frame stack: the array `fs` and its pointer word `sp`.
pub(crate) struct FrameStack {
    array: Name,
    sp: Name,
}

impl FrameStack {
    fn exchange(&self, word: &str, span: Span) -> RawStmt {
        RawStmt::ArrayAccess {
            kind: ArrayAccessKind::Mem {
                op: MemOp::Exch,
                x: Name {
                    text: word.to_string(),
                    span,
                },
                lane: 0,
            },
            array: Name {
                text: self.array.text.clone(),
                span,
            },
            index: Expr {
                kind: ExprKind::Var(Name {
                    text: self.sp.text.clone(),
                    span,
                }),
                span,
            },
            inverted: false,
            span,
        }
    }

    fn step(&self, op: UpdateOp, span: Span) -> RawStmt {
        let one = Expr {
            kind: ExprKind::Lit(1),
            span,
        };
        let sp = Name {
            text: self.sp.text.clone(),
            span,
        };
        desugar::update(op, &sp, one, span)
    }

    fn room(&self, n: usize, span: Span) -> RawStmt {
        let free = u32::try_from(n)
            .ok()
            .and_then(|n| (FRAME_WORDS + 1).checked_sub(n));
        let kind = match free {
            Some(free) => ExprKind::Bin(
                BinOp::Lt,
                Box::new(Expr {
                    kind: ExprKind::Var(self.sp.clone()),
                    span,
                }),
                Box::new(Expr {
                    kind: ExprKind::Lit(free),
                    span,
                }),
            ),
            None => ExprKind::Lit(0),
        };
        desugar::assert(Expr { kind, span }, span)
    }

    /// `w <=> fs[sp]; sp += 1` for each word, in order.
    pub(crate) fn push(&self, words: &[String], span: Span) -> Vec<RawStmt> {
        let each = words
            .iter()
            .flat_map(|w| [self.exchange(w, span), self.step(UpdateOp::Add, span)]);
        each.collect()
    }

    /// `sp -= 1; w <=> fs[sp]` for each word, in reverse order.
    pub(crate) fn pop(&self, words: &[String], span: Span) -> Vec<RawStmt> {
        let each = words
            .iter()
            .rev()
            .flat_map(|w| [self.step(UpdateOp::Sub, span), self.exchange(w, span)]);
        each.collect()
    }
}

/// Frame every call that is on a cycle with its caller and has open words.
/// When one does, allocate the stack: the array after the other arrays and
/// the pointer after the other slots. A program with raw `m[e]` cannot have
/// the array (`R-WF-015`), so such a call is refused there.
pub(crate) fn rewrite(
    procs: &mut [RawProc],
    vars: &[Name],
    slots: &mut Vec<Name>,
    layout: &mut ArrayLayout,
    contract_memory: bool,
    errors: &mut Vec<Diagnostic>,
) {
    let cycles = Cycles::new(procs);
    let mut sites = Vec::new();
    for (i, p) in procs.iter().enumerate() {
        cycles.sites(i, &p.body, &mut sites);
    }
    let Some(&first) = sites.first() else {
        return;
    };
    if contract_memory || procs.iter().any(|p| raw_memory(&p.body)) {
        errors.push(Diagnostic::new(
            Code::RawMemoryMix,
            first,
            "this recursive call is made inside open locals, so it needs the hidden frame stack, an array; raw memory access `m[...]` in this program cannot be mixed with arrays",
        ));
        return;
    }
    let mut taken: HashSet<&str> = vars
        .iter()
        .chain(slots.iter())
        .map(|n| n.text.as_str())
        .collect();
    taken.extend(layout.arrays.keys().map(String::as_str));
    let stack = FrameStack {
        array: fresh(&taken, "_frames", first),
        sp: fresh(&taken, "_frame_sp", first),
    };
    let base = (layout.arrays.values())
        .map(|a| {
            a.base
                .saturating_add(a.len.saturating_mul(a.elem_ty.words()))
        })
        .max()
        .unwrap_or(0);
    if base.checked_add(FRAME_WORDS).is_none() {
        errors.push(Diagnostic::new(
            Code::ArraySize,
            first,
            "the hidden frame stack does not fit in the data memory after the arrays",
        ));
        return;
    }
    let info = ArrayInfo {
        base,
        len: FRAME_WORDS,
        elem_ty: ScalarType::Word,
    };
    layout.arrays.insert(stack.array.text.clone(), info);
    slots.push(stack.sp.clone());
    for (i, p) in procs.iter_mut().enumerate() {
        let body = std::mem::take(&mut p.body);
        p.body = cycles.frame(i, body, &stack);
    }
}

fn fresh(taken: &HashSet<&str>, stem: &str, span: Span) -> Name {
    let mut text = stem.to_string();
    let mut k = 0usize;
    while taken.contains(text.as_str()) {
        k += 1;
        text = format!("{stem}_{k}");
    }
    Name { text, span }
}

/// Whether `body` has a raw `m[e]` statement.
fn raw_memory(body: &[RawStmt]) -> bool {
    body.iter().any(|s| match s {
        RawStmt::Core(c) => matches!(c.kind, StmtKind::Mem { .. }),
        RawStmt::If { t, f, .. } => raw_memory(t) || raw_memory(f),
        RawStmt::Loop { b, r, .. } => raw_memory(b) || raw_memory(r),
        RawStmt::Call { .. } | RawStmt::ArrayAccess { .. } | RawStmt::PendingWith(_) => false,
    })
}

/// Which procedures each procedure reaches along `call` and `uncall`.
pub(crate) struct Cycles {
    by_name: HashMap<String, usize>,
    reach: Vec<HashSet<usize>>,
}

impl Cycles {
    pub(crate) fn new(procs: &[RawProc]) -> Self {
        let mut by_name = HashMap::new();
        for (i, p) in procs.iter().enumerate() {
            by_name.entry(p.name.text.clone()).or_insert(i);
        }
        let edges: Vec<Vec<usize>> = (procs.iter())
            .map(|p| {
                let mut out = Vec::new();
                callees(&p.body, &by_name, &mut out);
                out
            })
            .collect();
        let reach = (0..procs.len())
            .map(|start| {
                let mut seen = HashSet::new();
                let mut stack = edges[start].clone();
                while let Some(u) = stack.pop() {
                    if seen.insert(u) {
                        stack.extend(&edges[u]);
                    }
                }
                seen
            })
            .collect();
        Cycles { by_name, reach }
    }

    /// Whether procedure `i` reaches itself.
    pub(crate) fn recursive(&self, i: usize) -> bool {
        self.reach[i].contains(&i)
    }

    /// Whether a call from `caller` to `callee` with `frame` open is framed.
    pub(crate) fn on_cycle(&self, caller: usize, callee: &Name) -> bool {
        (self.by_name.get(&callee.text)).is_some_and(|&j| self.reach[j].contains(&caller))
    }

    fn framed(&self, caller: usize, callee: &Name, frame: &[String]) -> bool {
        !frame.is_empty() && self.on_cycle(caller, callee)
    }

    fn sites(&self, caller: usize, body: &[RawStmt], out: &mut Vec<Span>) {
        for s in body {
            match s {
                RawStmt::Call {
                    proc, frame, span, ..
                } if self.framed(caller, proc, frame) => out.push(*span),
                RawStmt::If { t, f, .. } => {
                    self.sites(caller, t, out);
                    self.sites(caller, f, out);
                }
                RawStmt::Loop { b, r, .. } => {
                    self.sites(caller, b, out);
                    self.sites(caller, r, out);
                }
                _ => {}
            }
        }
    }

    fn frame(&self, caller: usize, body: Vec<RawStmt>, stack: &FrameStack) -> Vec<RawStmt> {
        let mut out = Vec::with_capacity(body.len());
        for s in body {
            match s {
                RawStmt::Call {
                    ref proc,
                    ref frame,
                    span,
                    ..
                } if self.framed(caller, proc, frame) => {
                    let pop = stack.pop(frame, span);
                    let after = stack.room(frame.len(), span);
                    out.push(stack.room(frame.len(), span));
                    out.extend(stack.push(frame, span));
                    out.push(s);
                    out.extend(pop);
                    out.push(after);
                }
                RawStmt::If {
                    for_bounds,
                    c,
                    t,
                    f,
                    d,
                    fi_span,
                    span,
                } => out.push(RawStmt::If {
                    for_bounds,
                    c,
                    t: self.frame(caller, t, stack),
                    f: self.frame(caller, f, stack),
                    d,
                    fi_span,
                    span,
                }),
                RawStmt::Loop {
                    a,
                    b,
                    r,
                    c,
                    spec,
                    counted,
                    span,
                } => out.push(RawStmt::Loop {
                    a,
                    b: self.frame(caller, b, stack),
                    r: self.frame(caller, r, stack),
                    c,
                    spec,
                    counted,
                    span,
                }),
                other => out.push(other),
            }
        }
        out
    }
}

fn callees(body: &[RawStmt], by_name: &HashMap<String, usize>, out: &mut Vec<usize>) {
    for s in body {
        match s {
            RawStmt::Call { proc, .. } => out.extend(by_name.get(&proc.text)),
            RawStmt::If { t, f, .. } => {
                callees(t, by_name, out);
                callees(f, by_name, out);
            }
            RawStmt::Loop { b, r, .. } => {
                callees(b, by_name, out);
                callees(r, by_name, out);
            }
            _ => {}
        }
    }
}

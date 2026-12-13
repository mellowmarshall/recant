//! Recursion through procedures with parameters (spec/lang/README.md,
//! Parameters on a cycle): a procedure on a call-graph cycle whose parameters are scalars
//! or records of scalars is specialized once, over hidden home words, one
//! for each word of each parameter. A call swaps each argument word into
//! its home before the call and back after it, so the callee changes the
//! caller's argument, as by-reference passing does. While the call runs,
//! the home's old value waits in the argument word, which the callee does
//! not reach (L2) or which moves to the frame stack ([`crate::frames`]).
//! The swaps are their own mirror, so `uncall` and backward runs need no
//! rule. A slice parameter has two home words on every procedure, on a
//! cycle or not ([`crate::slice_calls`]).

use crate::arrays::{ArrayLayout, Param, ParamKind, SliceInfo};
use crate::frames::Cycles;
use crate::params::{Arg, RawProc, RawStmt, VarKind};
use crate::slice_calls::{SliceCall, Temps};
use crate::specialize::ExpandedProcs;
use crate::structs::StructLayout;
use recant_ast::ast::{Name, Stmt, StmtKind};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

/// Why `param` cannot have a home: a fixed-length array, or a record with
/// an array field.
pub(crate) fn unhomed(param: &Param, structs: &StructLayout) -> Option<String> {
    let name = &param.name.text;
    match &param.kind {
        ParamKind::Scalar(_) | ParamKind::Slice(_) => None,
        ParamKind::Array { .. } => Some(format!(
            "its array parameter `{name}` has a fixed length; declare it a slice `array {name}[]`"
        )),
        ParamKind::Struct { type_name, .. } => {
            let paths = structs.leaf_paths(type_name).len();
            (paths != structs.leaf_scalars(type_name).len()).then(|| {
                format!(
                    "its record parameter `{name}` has an array field; pass the field as a slice"
                )
            })
        }
    }
}

/// The procedures that take homes: on a cycle, with parameters, each of
/// which can have a home.
pub(crate) fn homed(procs: &[RawProc], structs: &StructLayout) -> Vec<bool> {
    let cycles = Cycles::new(procs);
    (procs.iter().enumerate())
        .map(|(i, p)| {
            !p.params.is_empty()
                && cycles.recursive(i)
                && p.params.iter().all(|q| unhomed(q, structs).is_none())
        })
        .collect()
}

/// A call of a homed procedure moves each argument, so a shared argument
/// cannot overlap another shared argument or a word the callee reads
/// (`R-CHG-010`); the other overlaps L2 refuses for every call.
pub(crate) fn check_moved(
    args: &[Arg],
    callee: &RawProc,
    reads: &HashSet<String>,
    writes: &HashSet<String>,
    structs: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) {
    let proc = &callee.name.text;
    let mut shared = HashSet::new();
    for (arg, param) in args.iter().zip(&callee.params) {
        if !param.borrow.shared() {
            continue;
        }
        let footprint = structs.arg_footprint(arg);
        let what = if footprint.iter().any(|k| shared.contains(k)) {
            "overlaps an earlier shared argument"
        } else if (footprint.iter()).any(|k| reads.contains(k) && !writes.contains(k)) {
            "aliases a word that the callee reads"
        } else {
            shared.extend(footprint);
            continue;
        };
        errors.push(Diagnostic::new(
            Code::BorrowConflict,
            arg.name.span,
            format!(
                "argument `{}` {what}: `{proc}` is recursive, so each argument moves into it (L2 aliasing)",
                arg.source
            ),
        ));
    }
}

/// The home of one parameter: its root name, the record type of a record
/// parameter, and each parameter word with its home word; or the home
/// words of a slice.
struct Home {
    root: String,
    record: Option<String>,
    words: Vec<(String, String)>,
    slice: Option<SliceInfo>,
}

fn sliced(p: &RawProc) -> bool {
    (p.params.iter()).any(|q| matches!(q.kind, ParamKind::Slice(_)))
}

/// Give each homed procedure its home words (slots after the others; a
/// record parameter's home is a record instance, as a declared record is),
/// and each slice parameter its two, and route each call of one through
/// them. Returns the homed procedures' names.
pub(crate) fn rewrite(
    procs: &mut [RawProc],
    homed: &[bool],
    vars: &[Name],
    slots: &mut Vec<Name>,
    layout: &mut ArrayLayout,
    structs: &mut StructLayout,
    errors: &mut Vec<Diagnostic>,
) -> HashSet<String> {
    if !homed.contains(&true) && !procs.iter().any(sliced) {
        return HashSet::new();
    }
    let mut taken: HashSet<String> = (vars.iter().chain(slots.iter()))
        .map(|n| n.text.clone())
        .chain(layout.arrays.keys().cloned())
        .chain(structs.instances.keys().cloned())
        .collect();
    let mut homes = Vec::with_capacity(procs.len());
    let mut by_name = HashMap::new();
    for (i, p) in procs.iter().enumerate() {
        by_name.entry(p.name.text.clone()).or_insert(i);
        let mut at = Alloc {
            proc: &p.name,
            structs,
            layout,
            temps: Temps {
                slots,
                taken: &mut taken,
            },
            errors,
        };
        let mine: Vec<Option<Home>> = (p.params.iter())
            .map(|q| (homed[i] || matches!(q.kind, ParamKind::Slice(_))).then(|| at.home(q)))
            .collect();
        homes.push(mine);
    }
    let mut routes = Routes {
        by_name,
        homes,
        params: procs.iter().map(|p| p.params.clone()).collect(),
        structs,
        temps: Temps {
            slots,
            taken: &mut taken,
        },
    };
    for (i, p) in procs.iter_mut().enumerate() {
        let own: HashMap<String, String> = (routes.homes[i].iter().flatten())
            .flat_map(|h| h.words.iter().cloned())
            .collect();
        let body = std::mem::take(&mut p.body);
        p.body = routes.body(body, &own, errors);
    }
    (procs.iter().zip(homed))
        .filter(|(_, h)| **h)
        .map(|(p, _)| p.name.text.clone())
        .collect()
}

struct Alloc<'a> {
    proc: &'a Name,
    structs: &'a mut StructLayout,
    layout: &'a mut ArrayLayout,
    temps: Temps<'a>,
    errors: &'a mut Vec<Diagnostic>,
}

impl Alloc<'_> {
    fn home(&mut self, q: &Param) -> Home {
        let span = self.proc.span;
        let stem = format!("_{}_{}", self.proc.text, q.name.text.replace(".$", "__"));
        let mut root = stem.clone();
        let mut k = 0usize;
        while self.temps.taken.contains(&root) {
            k += 1;
            root = format!("{stem}_{k}");
        }
        self.temps.taken.insert(root.clone());
        let mut home = Home {
            words: Vec::new(),
            root: root.clone(),
            record: None,
            slice: None,
        };
        let type_name = match &q.kind {
            ParamKind::Struct { type_name, .. } => type_name,
            ParamKind::Slice(_) => {
                let base = self.temps.fresh(&format!("{root}__base"), span);
                let len = self.temps.fresh(&format!("{root}__len"), span);
                let info = SliceInfo { base, len };
                self.layout.slices.insert(root, info.clone());
                home.slice = Some(info);
                return home;
            }
            _ => {
                self.temps.slots.push(Name {
                    text: root.clone(),
                    span,
                });
                home.words.push((q.name.text.clone(), root));
                return home;
            }
        };
        let inst = crate::structs_instance::instantiate_struct(
            type_name,
            &root,
            span,
            self.structs,
            self.temps.slots,
            &mut HashMap::new(),
            self.temps.taken,
            &mut 0,
            self.errors,
        );
        let words = (self.structs.leaf_scalars(type_name).into_iter())
            .filter_map(|rel| {
                let home = inst.scalars.get(&rel)?.clone();
                Some((format!("{}.{rel}", q.name.text), home))
            })
            .collect();
        self.structs.instances.insert(root.clone(), inst);
        home.record = Some(type_name.clone());
        home.words = words;
        home
    }
}

struct Routes<'a> {
    by_name: HashMap<String, usize>,
    homes: Vec<Vec<Option<Home>>>,
    params: Vec<Vec<Param>>,
    structs: &'a StructLayout,
    temps: Temps<'a>,
}

impl Routes<'_> {
    fn body(
        &mut self,
        body: Vec<RawStmt>,
        own: &HashMap<String, String>,
        errors: &mut Vec<Diagnostic>,
    ) -> Vec<RawStmt> {
        let mut out = Vec::with_capacity(body.len());
        for s in body {
            match s {
                RawStmt::Call {
                    uncall,
                    proc,
                    args,
                    frame,
                    span,
                } => match self.by_name.get(&proc.text) {
                    Some(&j) if self.homes[j].iter().any(Option::is_some) => {
                        let call = Call { args, frame, span };
                        out.extend(self.call(uncall, proc, call, j, own, errors));
                    }
                    _ => out.push(RawStmt::Call {
                        uncall,
                        proc,
                        args,
                        frame,
                        span,
                    }),
                },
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
                    t: self.body(t, own, errors),
                    f: self.body(f, own, errors),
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
                    b: self.body(b, own, errors),
                    r: self.body(r, own, errors),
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

    /// `a <=> h` for each argument word and its home, the call with the
    /// homes as its arguments, and the same swaps in reverse order, inside
    /// the slice sequence of [`SliceCall`]. An argument word that is the
    /// caller's own home is where it is now.
    fn call(
        &mut self,
        uncall: bool,
        proc: Name,
        call: Call,
        j: usize,
        own: &HashMap<String, String>,
        errors: &mut Vec<Diagnostic>,
    ) -> Vec<RawStmt> {
        let Call {
            mut args,
            mut frame,
            span,
        } = call;
        let homes = &self.homes[j];
        let mut slices = SliceCall::default();
        for ((arg, q), home) in args.iter().zip(&self.params[j]).zip(homes) {
            if let Some(Home {
                root,
                slice: Some(info),
                ..
            }) = home
            {
                slices.arg(arg, q, (root, info), &mut self.temps);
            }
        }
        let (pre, post) = slices.around(span);
        frame.extend(slices.frame);
        let mut pairs = Vec::new();
        for (arg, home) in args.iter_mut().zip(homes) {
            let Some(home) = home else {
                continue;
            };
            if home.slice.is_some() {
                arg.name.text = home.root.clone();
                continue;
            }
            let words = arg_words(arg, home.record.as_deref(), self.structs);
            let Some(words) = words.filter(|w| w.len() == home.words.len()) else {
                errors.push(Diagnostic::new(
                    Code::ParamRecursion,
                    arg.name.span,
                    format!(
                        "argument `{}` cannot move into recursive `{}`",
                        arg.source, proc.text
                    ),
                ));
                continue;
            };
            for (w, (_, h)) in words.into_iter().zip(&home.words) {
                pairs.push((own.get(&w).cloned().unwrap_or(w), h.clone()));
            }
            if arg.indexed.is_some() && !frame.contains(&arg.name.text) {
                frame.push(arg.name.text.clone());
            }
            arg.name.text = home.root.clone();
        }
        let swaps = route(&pairs);
        let swap = |(x, y): &(String, String)| {
            let name = |text: &String| Name {
                text: text.clone(),
                span,
            };
            RawStmt::Core(Stmt {
                kind: StmtKind::Swap(name(x), name(y)),
                span,
            })
        };
        let mut out = pre;
        out.extend(swaps.iter().map(swap));
        out.push(RawStmt::Call {
            uncall,
            proc,
            args,
            frame,
            span,
        });
        out.extend(swaps.iter().rev().map(swap));
        out.extend(post);
        out
    }
}

struct Call {
    args: Vec<Arg>,
    frame: Vec<String>,
    span: Span,
}

/// The store words of `arg`, in the order of its parameter's words: the
/// word itself, or the scalar leaves of a record (`record`).
fn arg_words(arg: &Arg, record: Option<&str>, structs: &StructLayout) -> Option<Vec<String>> {
    let Some(ty) = record else {
        return Some(vec![arg.name.text.clone()]);
    };
    let leaves = structs.leaf_scalars(ty);
    let name = &arg.name.text;
    match &arg.kind {
        VarKind::GlobalStruct(_) => {
            let inst = structs.instances.get(name)?;
            leaves
                .iter()
                .map(|rel| inst.scalars.get(rel).cloned())
                .collect()
        }
        VarKind::StructParam(_) => match structs.instances.get(name) {
            Some(inst) if *name != arg.source => leaves
                .iter()
                .map(|rel| inst.scalars.get(rel).cloned())
                .collect(),
            _ => Some(leaves.iter().map(|rel| format!("{name}.{rel}")).collect()),
        },
        _ => None,
    }
}

/// The swaps that put the value of each `(word, home)` pair's word in its
/// home, in order. A value an earlier swap moved is taken from where it
/// went; a home already filled is never swapped again (the words of one
/// call are distinct, L2).
fn route(pairs: &[(String, String)]) -> Vec<(String, String)> {
    let mut at: HashMap<String, String> = HashMap::new();
    let mut holds: HashMap<String, String> = HashMap::new();
    let mut out = Vec::new();
    for (word, home) in pairs {
        let from = at.get(word).cloned().unwrap_or_else(|| word.clone());
        if from == *home {
            continue;
        }
        let moved = holds.get(&from).cloned().unwrap_or_else(|| from.clone());
        let back = holds.get(home).cloned().unwrap_or_else(|| home.clone());
        at.insert(back.clone(), from.clone());
        holds.insert(from.clone(), back);
        at.insert(moved.clone(), home.clone());
        holds.insert(home.clone(), moved);
        out.push((from, home.clone()));
    }
    out
}

/// A procedure that reaches a homed one swaps words in and out of its
/// homes, so its shared borrows are not read-only in R-MIR: drop them.
pub(crate) fn release(expanded: &mut ExpandedProcs, homed: &HashSet<String>) {
    if homed.is_empty() {
        return;
    }
    let calls: HashMap<&str, Vec<&str>> = (expanded.procs.iter())
        .map(|p| {
            let mut out = Vec::new();
            callees(&p.body, &mut out);
            (p.name.text.as_str(), out)
        })
        .collect();
    let is_homed =
        |name: &str| homed.contains(expanded.origins.get(name).map_or(name, String::as_str));
    let reaches = |start: &str| {
        let (mut seen, mut stack) = (HashSet::new(), vec![start]);
        while let Some(u) = stack.pop() {
            if is_homed(u) {
                return true;
            }
            if seen.insert(u) {
                stack.extend(calls.get(u).into_iter().flatten());
            }
        }
        false
    };
    let drop: Vec<String> = (expanded.borrows.keys())
        .filter(|name| reaches(name))
        .cloned()
        .collect();
    for name in drop {
        expanded.borrows.remove(&name);
    }
}

fn callees<'a>(body: &'a [Stmt], out: &mut Vec<&'a str>) {
    for s in body {
        match &s.kind {
            StmtKind::Call(p) | StmtKind::Uncall(p) => out.push(&p.text),
            StmtKind::If { t, f, .. } => {
                callees(t, out);
                callees(f, out);
            }
            StmtKind::Loop { b, r, .. } => {
                callees(b, out);
                callees(r, out);
            }
            _ => {}
        }
    }
}

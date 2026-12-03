//! The templates of parameterized procedures' contracts (#33 slices 2 and
//! 3, issues #946 and #957; [`crate::contracts`]), and the slots a subject
//! presumes zero at entry.
//!
//! - **Template.** A fresh store word for each scalar parameter and each
//!   field of a struct parameter, and a stand-in struct for each struct
//!   parameter, whose fields are those words (so a struct passed on to a
//!   callee maps field by field), and a fresh region of data memory for
//!   each array parameter, past every declared array and every earlier
//!   region, so no two arrays share a word. The body is specialized from that map by
//!   the compiler's own per-call-site specializer
//!   ([`Specializer::rewrite_body`]): each call with arguments becomes a
//!   call of a specialized callee, emitted into the subject program, and a
//!   `call` and an `uncall` with the same arguments name the same one. The
//!   proof runs each callee's body; a callee's contract is never assumed.
//! - **Names.** Template words, stand-in structs, arrays and specialized
//!   procedures take names that no store word, struct, array, `const` or
//!   procedure of the program has, nor each other.
//! - **Aliasing.** L2 refuses a call that passes a word the callee reads,
//!   directly or through the procedures it calls
//!   (`CallGraph::reachable_globals`), and a call that passes one word or
//!   array twice; so every call site is a renaming of the template. Array
//!   statements, the template's and its callees', are lowered as the
//!   compiler lowers them, bounds checks included, and proved against a
//!   free data memory of a stated size; a program with an array has no raw
//!   `m[e]` (`R-WF-015`), so no statement reads past the regions.

use crate::arrays::{ArrayInfo, ArrayLayout, ParamKind};
use crate::ast::StmtKind as K;
use crate::ast::{Expr, ExprKind, Name, Procedure, Program, Stmt};
use crate::check::MAIN;
use crate::contracts::{Contract, Region, Template};
use crate::loop_spec::{Loops, raw_loops};
use crate::params::RawProc;
use crate::span::Span;
use crate::specialize::Specializer;
use crate::structs::{FieldKind, StructInstance, StructLayout};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// A checked program as its reading gives it, for building templates.
pub(crate) struct Expanded<'a> {
    /// The procedures before specialization.
    pub(crate) raw: &'a [RawProc],
    /// The store words: declared, then slots.
    pub(crate) vars: &'a [Name],
    /// The core procedures.
    pub(crate) procs: &'a [Procedure],
    pub(crate) layout: &'a ArrayLayout,
    pub(crate) structs: &'a StructLayout,
}

/// Set the template of each contract in `list` (`None` for a procedure
/// without parameters), or why it has none.
pub(crate) fn build(list: &mut [Contract], x: &Expanded) {
    let mut by_name: HashMap<&str, usize> = HashMap::new();
    for (i, p) in x.raw.iter().enumerate() {
        by_name.entry(p.name.text.as_str()).or_insert(i);
    }
    for c in list {
        c.template = template(&c.proc.text, x, &by_name);
    }
}

/// The regions of `layout`, in data-memory order.
pub(crate) fn regions(layout: &ArrayLayout) -> Vec<Region> {
    let mut out: Vec<Region> = (layout.arrays.iter())
        .map(|(name, i)| Region {
            name: name.clone(),
            base: i.base,
            len: i.len.saturating_mul(i.elem_ty.words()),
        })
        .collect();
    out.sort_by_key(|r| r.base);
    out
}

/// `stem`, or `stem_k` for the least `k` that `taken` has not; taken.
fn fresh(taken: &mut HashSet<String>, stem: &str) -> String {
    let (mut text, mut k) = (stem.to_string(), 0);
    while taken.contains(&text) {
        k += 1;
        text = format!("{stem}_{k}");
    }
    taken.insert(text.clone());
    text
}

/// Every name of the program a template's names must avoid.
fn taken(x: &Expanded) -> HashSet<String> {
    let s = x.structs;
    (x.vars.iter().map(|v| &v.text))
        .chain(x.procs.iter().map(|p| &p.name.text))
        .chain(x.raw.iter().map(|p| &p.name.text))
        .chain(
            s.instances
                .keys()
                .chain(s.types.keys())
                .chain(s.consts.keys()),
        )
        .chain(x.layout.arrays.keys())
        .cloned()
        .chain([MAIN.to_string()])
        .collect()
}

fn template<'a>(
    proc: &str,
    x: &Expanded<'a>,
    by_name: &'a HashMap<&'a str, usize>,
) -> Result<Option<Template>, String> {
    let p = (by_name.get(proc).and_then(|&i| x.raw.get(i)))
        .ok_or_else(|| format!("no procedure `{proc}`"))?;
    if p.params.is_empty() {
        return Ok(None);
    }
    let mut taken = taken(x);
    let mut structs = x.structs.clone();
    let mut layout = x.layout.clone();
    let mut next = (layout.arrays.values())
        .map(|i| {
            i.base
                .saturating_add(i.len.saturating_mul(i.elem_ty.words()))
        })
        .max()
        .unwrap_or(0);
    let mut env = HashMap::new();
    let (mut words, mut arrays) = (Vec::new(), Vec::new());
    for q in &p.params {
        let at = q.name.span;
        match &q.kind {
            ParamKind::Scalar(_) => {
                let text = fresh(&mut taken, &q.name.text.replace(".$", "__"));
                env.insert(q.name.text.clone(), text.clone());
                words.push(Name { text, span: at });
            }
            ParamKind::Struct { type_name, .. } => {
                if !structs.types.contains_key(type_name) {
                    return Err(format!("no struct type `{type_name}`"));
                }
                let mut ctx = TplCtx {
                    proc,
                    at,
                    taken: &mut taken,
                    structs: &mut structs,
                    layout: &mut layout,
                    next: &mut next,
                    env: &mut env,
                    words: &mut words,
                    arrays: &mut arrays,
                };
                ctx.alloc_struct(type_name, &q.name.text, &q.name.text)?;
            }
            &ParamKind::Array { len, elem_ty, .. } => {
                let name = fresh(&mut taken, &q.name.text);
                let base = next;
                let end = len
                    .checked_mul(elem_ty.words())
                    .and_then(|len| base.checked_add(len));
                next = end.ok_or_else(|| {
                    format!("`{proc}`: its arrays do not fit a 32-bit data memory")
                })?;
                env.insert(q.name.text.clone(), name.clone());
                layout
                    .arrays
                    .insert(name.clone(), ArrayInfo { base, len, elem_ty });
                arrays.push(Region {
                    name,
                    base,
                    len: next - base,
                });
            }
        }
    }
    let mut sp = Specializer {
        procs: x.raw,
        by_name,
        layout: &layout,
        structs: &structs,
        taken,
        cache: HashMap::new(),
        specs: Vec::new(),
        loops: Loops::new(),
        borrows: Default::default(),
    };
    let mut errors = Vec::new();
    let body = sp.rewrite_body(&p.body, &env, &mut errors);
    let body = body.filter(|_| errors.is_empty()).ok_or_else(|| {
        let why: Vec<&str> = errors.iter().map(|d| d.message.as_str()).collect();
        format!(
            "`{proc}`: the template does not specialize: {}",
            why.join("; ")
        )
    })?;
    // the body's loops, as `main` (crate::loop_spec)
    let mut loops = sp.loops;
    loops.insert(MAIN.to_string(), raw_loops(&p.body, &env));
    Ok(Some(Template {
        words,
        env,
        arrays,
        body,
        procs: sp.specs,
        loops,
    }))
}

struct TplCtx<'a> {
    proc: &'a str,
    at: Span,
    taken: &'a mut HashSet<String>,
    structs: &'a mut StructLayout,
    layout: &'a mut ArrayLayout,
    next: &'a mut u32,
    env: &'a mut HashMap<String, String>,
    words: &'a mut Vec<Name>,
    arrays: &'a mut Vec<Region>,
}

impl TplCtx<'_> {
    fn alloc_struct(
        &mut self,
        type_name: &str,
        param_path: &str,
        stem: &str,
    ) -> Result<(String, StructInstance), String> {
        let fields = self
            .structs
            .types
            .get(type_name)
            .map(|d| d.fields.clone())
            .ok_or_else(|| format!("no struct type `{type_name}`"))?;
        let stand_in = fresh(self.taken, stem);
        let mut scalars = HashMap::new();
        let mut arrays = HashMap::new();
        let mut sub_structs = HashMap::new();
        let mut ordered_slots = Vec::new();
        let mut ordered_arrays = Vec::new();

        for f in &fields {
            let rel_path = format!("{param_path}.{}", f.name);
            let field_stem = format!("{stem}__{}", f.name);
            match &f.kind {
                FieldKind::Scalar(ty) if ty.is_wide() => {
                    for (lane, suffix) in crate::wide_places::PARAM_LANES
                        .into_iter()
                        .zip(crate::wide_places::CORE_LANES)
                    {
                        let w = fresh(self.taken, &format!("{field_stem}{suffix}"));
                        self.env.insert(format!("{rel_path}{lane}"), w.clone());
                        self.words.push(Name {
                            text: w.clone(),
                            span: self.at,
                        });
                        scalars.insert(format!("{}{lane}", f.name), w.clone());
                        ordered_slots.push(w);
                    }
                }
                FieldKind::Scalar(_) => {
                    let w = fresh(self.taken, &field_stem);
                    self.env.insert(rel_path, w.clone());
                    self.words.push(Name {
                        text: w.clone(),
                        span: self.at,
                    });
                    scalars.insert(f.name.clone(), w.clone());
                    ordered_slots.push(w);
                }
                FieldKind::Array { len, elem_ty } => {
                    let name = fresh(self.taken, &field_stem);
                    let base = *self.next;
                    *self.next = len
                        .checked_mul(elem_ty.words())
                        .and_then(|len| base.checked_add(len))
                        .ok_or_else(|| {
                            format!(
                                "`{}`: its arrays do not fit a 32-bit data memory",
                                self.proc
                            )
                        })?;
                    self.env.insert(rel_path, name.clone());
                    self.layout.arrays.insert(
                        name.clone(),
                        ArrayInfo {
                            base,
                            len: *len,
                            elem_ty: *elem_ty,
                        },
                    );
                    self.arrays.push(Region {
                        name: name.clone(),
                        base,
                        len: *self.next - base,
                    });
                    arrays.insert(f.name.clone(), (name.clone(), *len, *elem_ty));
                    ordered_arrays.push(name);
                }
                FieldKind::Struct { type_name: sub_ty } => {
                    let (sub_key, child) = self.alloc_struct(sub_ty, &rel_path, &field_stem)?;
                    for (rel, slot) in &child.scalars {
                        scalars.insert(format!("{}.{rel}", f.name), slot.clone());
                    }
                    for (rel, info) in &child.arrays {
                        arrays.insert(format!("{}.{rel}", f.name), info.clone());
                    }
                    sub_structs.insert(f.name.clone(), sub_key.clone());
                    for (rel, k) in &child.sub_structs {
                        sub_structs.insert(format!("{}.{rel}", f.name), k.clone());
                    }
                    ordered_slots.extend(child.ordered_slots.iter().cloned());
                    ordered_arrays.extend(child.ordered_arrays.iter().cloned());
                }
                FieldKind::Invalid => {}
            }
        }
        self.env.insert(param_path.to_string(), stand_in.clone());
        let inst = StructInstance {
            type_name: type_name.to_string(),
            scalars,
            arrays,
            sub_structs,
            ordered_slots,
            ordered_arrays,
        };
        self.structs
            .instances
            .insert(stand_in.clone(), inst.clone());
        Ok((stand_in, inst))
    }
}

/// The slots (store indexes `slots`) of `program` that are zero when its
/// `main`, the subject, starts: exactly those of `main` and the
/// procedures it reaches, since a local's slot is zero outside its scope
/// and no scope of theirs is open at the subject's entry, less those of a
/// procedure that reaches `owner` (the subject procedure of a contract
/// without parameters, whose recursive call may enter it inside a scope).
/// A parameterized procedure is never recursive (`R-WF-013`): its owner
/// is `None`.
pub(crate) fn entry_zero(
    program: &Program,
    slots: Range<usize>,
    owner: Option<&str>,
) -> Vec<usize> {
    let by: HashMap<&str, &Procedure> = (program.procs.iter())
        .map(|p| (p.name.text.as_str(), p))
        .collect();
    let main = by.get(MAIN).map_or(&[][..], |p| &p.body[..]);
    let (used, _) = closure(&by, main);
    let mut open: HashSet<&str> = HashSet::new();
    if let Some(q) = owner {
        for p in program.procs.iter().filter(|p| p.name.text != MAIN) {
            if closure(&by, &p.body).1.contains(q) {
                names(&p.body, &mut open, &mut Vec::new());
            }
        }
    }
    slots
        .filter(|&i| {
            let w = program.vars[i].text.as_str();
            used.contains(w) && !open.contains(w)
        })
        .collect()
}

/// The store words `body` and the procedures it reaches name, and the
/// procedures it reaches.
fn closure<'a>(
    by: &HashMap<&str, &'a Procedure>,
    body: &'a [Stmt],
) -> (HashSet<&'a str>, HashSet<&'a str>) {
    let (mut words, mut calls, mut seen) = (HashSet::new(), Vec::new(), HashSet::new());
    names(body, &mut words, &mut calls);
    while let Some(c) = calls.pop() {
        if seen.insert(c)
            && let Some(p) = by.get(c)
        {
            names(&p.body, &mut words, &mut calls);
        }
    }
    (words, seen)
}

/// The store words `b` names into `words`, the procedures it calls into
/// `calls`.
fn names<'a>(b: &'a [Stmt], words: &mut HashSet<&'a str>, calls: &mut Vec<&'a str>) {
    for s in b {
        match &s.kind {
            K::Skip => {}
            K::Update { x, e, .. } | K::Mem { x, e, .. } => {
                words.insert(&x.text);
                expr_names(e, words);
            }
            K::Swap(x, y) => {
                words.insert(&x.text);
                words.insert(&y.text);
            }
            K::Park { x, .. } | K::Wake { x, .. } | K::Burn(x) | K::InExch(x) | K::OutCommit(x) => {
                words.insert(&x.text);
            }
            K::If { c, t, f, d } => {
                expr_names(c, words);
                expr_names(d, words);
                names(t, words, calls);
                names(f, words, calls);
            }
            K::Loop { a, b, r, c } => {
                expr_names(a, words);
                expr_names(c, words);
                names(b, words, calls);
                names(r, words, calls);
            }
            K::Call(p) | K::Uncall(p) => calls.push(&p.text),
        }
    }
}

fn expr_names<'a>(e: &'a Expr, words: &mut HashSet<&'a str>) {
    match &e.kind {
        ExprKind::Lit(_) => {}
        ExprKind::Var(x) => {
            words.insert(&x.text);
        }
        ExprKind::Bin(_, a, b) => {
            expr_names(a, words);
            expr_names(b, words);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => expr_names(a, words),
    }
}

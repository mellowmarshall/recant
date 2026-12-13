//! The scoped derived forms: `local x = e do b delocal x = d` and
//! `for i = lo to hi do b rof` (spec/lang/README.md, Derived forms).
//!
//! A local is a word of the store of its own (a *slot*): the slots come
//! after the declared variables (and expanded struct field words), one for
//! each `local`, `for`, `let` of a `with` ([`crate::read_with`]), and
//! indexed array update of the program, in source order. Name and place resolution methods on [`Locals`] live in
//! [`crate::resolve`].

use crate::arrays::{ArrayInfo, Param, ParamKind};
use crate::params::{Arg, RawStmt};
use crate::structs::{self, ConstWord, StructLayout};
use crate::types::ScalarType;
use recant_ast::ast::{BinOp, Expr, ExprKind, Name, Stmt, StmtKind, UpdateOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

/// A local in scope.
pub(crate) struct Open {
    pub(crate) record: Option<String>,
    /// Its name in the source.
    pub(crate) source: String,
    /// Its slot.
    pub(crate) slot: String,
    /// Whether it is a `for` index.
    pub(crate) index: bool,
    /// Static scalar type of this local or `for` index.
    pub(crate) ty: ScalarType,
}

/// The scopes of one reading.
#[derive(Default)]
pub(crate) struct Locals {
    pub(crate) param_dims: HashMap<String, Vec<u32>>,
    pub(crate) constant_indices: HashMap<String, u32>,
    pub(crate) local_arrays: Vec<(Name, u32, ScalarType)>,
    /// Declared top-level arrays and their `(length, element_type)`.
    pub(crate) arrays: HashMap<String, (u32, ScalarType)>,
    /// Declared `const` words, `struct` definitions, `struct` variables, and
    /// user-declared scalar variable names.
    pub(crate) structs: StructLayout,
    /// Scalar parameters of the procedure currently being read (`name -> type`).
    pub(crate) scalar_params: HashMap<String, ScalarType>,
    /// Array parameters of the procedure currently being read (`name -> (len, elem_ty)`).
    pub(crate) array_params: HashMap<String, (u32, ScalarType)>,
    /// Slice parameters of the procedure currently being read, also in
    /// `array_params` with length 0 ([`crate::slice_read`]).
    pub(crate) slice_params: HashSet<String>,
    /// Struct parameters of the procedure currently being read (`name -> type`).
    pub(crate) struct_params: HashMap<String, String>,
    /// Struct parameters whose type was undefined (suppresses cascades).
    pub(crate) bad_struct_params: HashSet<String>,
    /// Store names already taken (declared names, lowered fields, slots).
    pub(crate) taken: HashSet<String>,
    /// Private slots owned by imported procedures (invisible to the root file).
    foreign_slots: HashSet<String>,
    /// The slots, in source order.
    pub(crate) slots: Vec<Name>,
    /// The locals in scope, innermost last.
    pub(crate) open: Vec<Open>,
    pub(crate) arm_bindings: Vec<(String, Arg, ScalarType)>,
    pub(crate) arm_word_pairs: Vec<[Name; 2]>,
    /// The names read outside every scope that are not declared.
    pub(crate) free: Vec<Name>,
    /// Names already diagnosed here so template checks do not cascade.
    pub(crate) suppressed: HashSet<String>,
    /// The secret words (Law L8, [`crate::secret`]): declared variables,
    /// lowered struct fields, array keys and slots, by resolved name.
    pub(crate) secret: HashSet<String>,
    /// The secret words of the current procedure's parameters (`k`, `a`,
    /// `s.key`), by resolved name.
    pub(crate) secret_params: HashSet<String>,
    /// What the rules refused, in the order found.
    pub(crate) errors: Vec<Diagnostic>,
}

impl Locals {
    /// The scopes of a program with declared arrays and struct/const layout.
    pub(crate) fn new(declared_arrays: &HashMap<String, ArrayInfo>, structs: StructLayout) -> Self {
        let arrays: HashMap<String, (u32, ScalarType)> = declared_arrays
            .iter()
            .filter(|(k, _)| !structs.array_field_slots.contains(k.as_str()))
            .map(|(k, v)| (k.clone(), (v.len, v.elem_ty)))
            .collect();
        let mut taken = structs.scalar_vars.clone();
        taken.extend(arrays.keys().cloned());
        taken.extend(structs.consts.keys().cloned());
        taken.extend(structs.bad_consts.iter().cloned());
        taken.extend(structs.aliases.keys().cloned());
        taken.extend(structs.types.keys().cloned());
        taken.extend(structs.vars.iter().cloned());
        taken.extend(structs.instances.keys().cloned());
        taken.extend(structs.bad_vars.iter().cloned());
        taken.extend(structs.field_slots.iter().cloned());
        for (name, ty) in &structs.scalar_types {
            if ty.is_wide() {
                taken.extend(crate::wide_places::CORE_LANES.map(|lane| format!("{name}{lane}")));
            }
        }
        taken.extend(structs.array_field_slots.iter().cloned());
        Locals {
            arrays,
            structs,
            taken,
            ..Locals::default()
        }
    }

    /// Resolve a compile-time [`ConstWord`] against declared `const`s.
    pub(crate) fn const_word(&mut self, word: &ConstWord) -> Option<u32> {
        structs::resolve_const(word, &self.structs, &mut self.errors)
    }

    pub(crate) fn is_param(&self, name: &str) -> bool {
        self.scalar_params.contains_key(name)
            || self.array_params.contains_key(name)
            || self.struct_params.contains_key(name)
            || self.bad_struct_params.contains(name)
    }

    pub(crate) fn declared_shadow_kind(&self, name: &str) -> Option<&'static str> {
        if self.structs.scalar_vars.contains(name) {
            Some("declared variable")
        } else if self.arrays.contains_key(name) {
            Some("declared array")
        } else if self.structs.consts.contains_key(name) || self.structs.bad_consts.contains(name) {
            Some("declared const")
        } else if self.structs.aliases.contains_key(name) {
            Some("declared type alias")
        } else if self.structs.types.contains_key(name) || self.structs.bad_types.contains(name) {
            Some("declared struct type")
        } else if self
            .structs
            .types
            .contains_key(&crate::enums::type_key(name))
        {
            Some("declared enum type")
        } else if self.structs.vars.contains(name) || self.structs.bad_vars.contains(name) {
            Some("declared struct")
        } else {
            None
        }
    }

    /// Open a procedure's parameter scope: parameters must be distinct, valid
    /// in size/type, and not shadow declared top-level names.
    pub(crate) fn open_params(&mut self, params: &[Param]) {
        self.close_params();
        for p in params {
            match &p.kind {
                ParamKind::Array {
                    len: 0,
                    valid_size: true,
                    size_span,
                    ..
                } => self.refuse(
                    Code::ArraySize,
                    *size_span,
                    format!(
                        "array parameter `{}` must have length at least 1",
                        p.name.text
                    ),
                ),
                ParamKind::Struct {
                    type_name,
                    valid_type: false,
                    type_span,
                } if !self.structs.bad_types.contains(type_name) => {
                    self.refuse(
                        Code::UnknownStruct,
                        *type_span,
                        format!("unknown struct type `{type_name}`"),
                    );
                }
                _ => {}
            }
            if self.is_param(&p.name.text) {
                self.refuse(
                    Code::Duplicate,
                    p.name.span,
                    format!("parameter `{}` is declared twice", p.name.text),
                );
                continue;
            }
            if let Some(what) = self.declared_shadow_kind(&p.name.text) {
                self.refuse(
                    Code::Shadow,
                    p.name.span,
                    format!("parameter `{}` has the name of a {what}", p.name.text),
                );
            }
            match &p.kind {
                ParamKind::Scalar(ty) => {
                    self.scalar_params.insert(p.name.text.clone(), *ty);
                }
                ParamKind::Array {
                    len, elem_ty, dims, ..
                } => {
                    self.param_dims.insert(p.name.text.clone(), dims.clone());
                    self.array_params
                        .insert(p.name.text.clone(), (*len, *elem_ty));
                }
                ParamKind::Struct {
                    type_name,
                    valid_type: true,
                    ..
                } => {
                    self.struct_params
                        .insert(p.name.text.clone(), type_name.clone());
                }
                ParamKind::Struct {
                    valid_type: false, ..
                } => {
                    self.bad_struct_params.insert(p.name.text.clone());
                }
                ParamKind::Slice(ty) => self.open_slice(p, *ty),
            }
        }
        self.open_secret_params(params);
    }

    /// Close the current procedure's parameter scope.
    pub(crate) fn close_params(&mut self) {
        self.scalar_params.clear();
        self.array_params.clear();
        self.slice_params.clear();
        self.param_dims.clear();
        self.struct_params.clear();
        self.bad_struct_params.clear();
        self.secret_params.clear();
    }

    /// Allocate a fresh store slot starting at `stem`, avoiding declared names,
    /// lowered struct fields, parameters, and earlier slots.
    pub(crate) fn fresh_temp(&mut self, stem: &str, span: Span) -> Name {
        let mut slot = stem.to_string();
        let mut k = 0usize;
        while self.taken.contains(&slot) || self.is_param(&slot) {
            k += 1;
            slot = format!("{stem}_{k}");
        }
        self.taken.insert(slot.clone());
        let name = Name { text: slot, span };
        self.slots.push(name.clone());
        name
    }

    /// Open the scope of local `x` (a `for` index when `index`): its slot.
    pub(crate) fn open(&mut self, x: &Name, index: bool, ty: ScalarType) -> Name {
        let what = if index { "`for` index" } else { "local" };
        self.open_as(x, index, ty, what)
    }

    /// Open the scope of `x`, named `what` in a refusal: its slot.
    pub(crate) fn open_as(&mut self, x: &Name, index: bool, ty: ScalarType, what: &str) -> Name {
        if self.arm_bindings.iter().any(|(name, _, _)| name == &x.text) {
            self.refuse(
                Code::Shadow,
                x.span,
                format!("{what} {} shadows a match binding", x.text),
            );
        }
        if let Some(kind) = self.declared_shadow_kind(&x.text) {
            self.refuse(
                Code::Shadow,
                x.span,
                format!("{what} `{}` has the name of a {kind}", x.text),
            );
        } else if self.is_param(&x.text) {
            self.refuse(
                Code::Shadow,
                x.span,
                format!("{what} `{}` has the name of a procedure parameter", x.text),
            );
        } else if self.open.iter().any(|o| o.source == x.text) {
            self.refuse(
                Code::Shadow,
                x.span,
                format!(
                    "{what} `{}` has the name of a local of an enclosing scope",
                    x.text
                ),
            );
        }
        let name = if ty.is_wide() {
            self.fresh_wide(x)
        } else {
            self.fresh_temp(&x.text, x.span)
        };
        self.open.push(Open {
            record: None,
            source: x.text.clone(),
            slot: name.text.clone(),
            index,
            ty,
        });
        name
    }

    fn fresh_wide(&mut self, name: &Name) -> Name {
        for i in 0.. {
            let text = if i == 0 {
                name.text.clone()
            } else {
                format!("{}_{i}", name.text)
            };
            let core = Name {
                text,
                span: name.span,
            };
            let pair = crate::wide_places::core_words(&core);
            if [&core, &pair[0], &pair[1]]
                .iter()
                .all(|n| !self.taken.contains(&n.text) && !self.is_param(&n.text))
            {
                self.taken.insert(core.text.clone());
                self.reserve_taken(pair.iter().map(|name| name.text.clone()));
                self.slots.extend(pair);
                return core;
            }
        }
        unreachable!()
    }

    /// Close the innermost scope.
    pub(crate) fn close(&mut self) {
        self.open.pop();
    }

    /// How many slots are allocated so far.
    pub(crate) fn slot_count(&self) -> usize {
        self.slots.len()
    }

    /// The slots allocated since there were `from` of them.
    pub(crate) fn slots_since(&self, from: usize) -> impl Iterator<Item = &str> {
        self.slots[from..].iter().map(|s| s.text.as_str())
    }

    /// Each local in scope: its slot and its name in the source.
    pub(crate) fn open_sources(&self) -> impl Iterator<Item = (&str, &str)> {
        self.open
            .iter()
            .map(|o| (o.slot.as_str(), o.source.as_str()))
    }

    /// A `delocal` name `y` for the innermost local `x`.
    pub(crate) fn delocal(&mut self, x: &Name, y: &Name) {
        if x.text != y.text {
            self.refuse(
                Code::UnmatchedDelocal,
                y.span,
                format!("`delocal {}` closes `local {}`", y.text, x.text),
            );
        }
    }

    /// The bounds of a `for`.
    pub(crate) fn bounds(&mut self, lo: u32, hi: u32, span: Span) {
        if lo > hi {
            self.refuse(
                Code::ForBounds,
                span,
                format!("the lower bound {lo} is above the upper bound {hi}"),
            );
        }
    }

    pub(crate) fn refuse(&mut self, code: Code, span: Span, message: String) {
        self.errors.push(Diagnostic::new(code, span, message));
    }

    /// Reserve additional store names that newly allocated slots must avoid.
    pub(crate) fn reserve_taken(&mut self, names: impl IntoIterator<Item = String>) {
        self.taken.extend(names);
    }

    /// Record private slot names owned by imported procedures so root free
    /// references to them are diagnosed as undeclared before slot merging.
    pub(crate) fn reserve_foreign_slots(&mut self, names: impl IntoIterator<Item = String>) {
        self.foreign_slots.extend(names);
    }

    /// Free names read outside any local/parameter scope that are neither
    /// allocated slots nor lowered struct fields nor already suppressed.
    pub(crate) fn free_globals(&self) -> Vec<Name> {
        let slots: HashSet<&str> = self.slots.iter().map(|s| s.text.as_str()).collect();
        self.free
            .iter()
            .filter(|x| {
                !slots.contains(x.text.as_str())
                    && !self.structs.field_display.contains_key(&x.text)
                    && !self.suppressed.contains(&x.text)
            })
            .cloned()
            .collect()
    }

    /// Finish reading: return slots, struct layout, suppressed names, and
    /// every refusal in source order.
    pub(crate) fn finish(mut self) -> (Vec<Name>, StructLayout, HashSet<String>, Vec<Diagnostic>) {
        let slots: HashSet<&str> = self.slots.iter().map(|s| s.text.as_str()).collect();
        for x in &self.free {
            if slots.contains(x.text.as_str()) {
                self.errors.push(Diagnostic::new(
                    Code::Undeclared,
                    x.span,
                    format!(
                        "variable `{}` is not declared: it names a local, which only its own scope can use (R-BND)",
                        x.text
                    ),
                ));
            } else if self.foreign_slots.contains(&x.text) {
                self.errors.push(Diagnostic::new(
                    Code::Undeclared,
                    x.span,
                    format!(
                        "variable `{}` is not declared: it names a local of an imported procedure, which only its own scope can use (R-BND)",
                        x.text
                    ),
                ));
            } else if let Some(disp) = self.structs.field_display.get(&x.text) {
                self.errors.push(Diagnostic::new(
                    Code::Undeclared,
                    x.span,
                    format!(
                        "variable `{}` is not declared: it names a lowered struct field; access it via `{disp}` (R-BND)",
                        x.text
                    ),
                ));
            }
        }
        self.errors.sort_by_key(|d| d.span.start);
        (self.slots, self.structs, self.suppressed, self.errors)
    }
}

fn expr(kind: ExprKind, span: Span) -> Expr {
    Expr { kind, span }
}

fn stmt(kind: StmtKind, span: Span) -> Stmt {
    Stmt { kind, span }
}

fn var(x: &Name) -> Expr {
    expr(ExprKind::Var(x.clone()), x.span)
}

/// `x == v`.
fn equals(x: &Name, v: u32, span: Span) -> Expr {
    let lit = expr(ExprKind::Lit(v), span);
    expr(
        ExprKind::Bin(BinOp::Eq, Box::new(var(x)), Box::new(lit)),
        span,
    )
}

/// `assert e`: `if 1 then skip else skip fi e`, which stops with
/// `SAssert` unless `e` is true, forward and backward (the inverse enters
/// on `e` and must leave on the then-branch, as `1` says).
pub(crate) fn assert(e: Expr, span: Span) -> RawStmt {
    let skip = || vec![RawStmt::Core(stmt(StmtKind::Skip, span))];
    RawStmt::If {
        for_bounds: false,
        c: expr(ExprKind::Lit(1), span),
        t: skip(),
        f: skip(),
        d: Some(e),
        fi_span: span,
        span,
    }
}

/// `assert x == 0`.
pub(crate) fn zero(x: &Name, span: Span) -> RawStmt {
    assert(equals(x, 0, span), span)
}

pub(crate) fn update(op: UpdateOp, x: &Name, e: Expr, span: Span) -> RawStmt {
    let kind = StmtKind::Update {
        op,
        x: x.clone(),
        e,
    };
    RawStmt::Core(stmt(kind, span))
}

/// `local x = e do b delocal x = d` on slot `x`: `x` is zero, `x ^= e`,
/// `b`, `x ^= d`, `x` is zero.
pub(crate) fn local(x: &Name, e: Expr, b: Vec<RawStmt>, d: Expr, span: Span) -> Vec<RawStmt> {
    let mut out = vec![zero(x, span), update(UpdateOp::Xor, x, e, span)];
    out.extend(b);
    out.push(update(UpdateOp::Xor, x, d, span));
    out.push(zero(x, span));
    out
}

/// `for i = lo to hi do b rof` on slot `i`: `local i = lo do from i == lo
/// do b loop i += 1 until i == hi delocal i = hi`. `bounds` is the span of
/// `lo` to `hi`.
pub(crate) fn for_loop(
    i: &Name,
    lo: u32,
    hi: u32,
    b: Vec<RawStmt>,
    bounds: Span,
    span: Span,
) -> Vec<RawStmt> {
    let one = expr(ExprKind::Lit(1), bounds);
    let body = vec![RawStmt::Loop {
        a: equals(i, lo, bounds),
        b,
        r: vec![update(UpdateOp::Add, i, one, span)],
        c: equals(i, hi, bounds),
        spec: None,
        counted: Some((i.clone(), lo, hi)),
        span,
    }];
    let lit = |v| expr(ExprKind::Lit(v), bounds);
    local(i, lit(lo), body, lit(hi), span)
}

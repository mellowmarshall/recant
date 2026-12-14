//! Law L8, constant power (#1071): the `secret` qualifier and the static
//! information-flow check `R-SEC-001` .. `R-SEC-004`.
//!
//! A word is secret when its declaration says so: a declared variable or
//! array, a field of a struct type (every leaf word under it), a whole
//! `struct` variable or parameter (every leaf word of it), a parameter, a
//! `local` or a `let`. Everything else is public, and so is the raw data
//! memory `m`. The reader computes each expression's *taint*, the first
//! secret word it reads outside a `declassify(e)` (any operator over a secret
//! operand is secret; `declassify(e)` is public), and checks each statement as
//! it reads it:
//!
//! - `R-SEC-001` a secret decides control: an `if` condition or `fi`
//!   assertion, a `from` assertion or `until` condition, an `assert`;
//! - `R-SEC-002` a secret is an address: `m[e]`, `a[e]`, `s.a[e]`;
//! - `R-SEC-003` a secret meets an operation whose power depends on it:
//!   `burn` of a secret word (its erasure costs its Hamming weight), a
//!   rotation `rotl=`/`rotr=` or a shift `<<`, `>>`, `>>$` by a secret
//!   amount;
//! - `R-SEC-004` a secret flows into a public word: an update, a swap, an
//!   exchange with an array or with `m`, an array update, a `local` or `let`
//!   initializer or `delocal` value, or a call argument whose secrecy is not
//!   its parameter's (arguments pass by reference and both `call` and
//!   `uncall` write them, so secrecy matches exactly, leaf by leaf).
//!
//! Contracts read secrets freely (they are proved, never run). The checks
//! hold for a statement's inverse too: `inv` keeps each statement's reads and
//! writes and swaps an `if`'s or a loop's two conditions, both checked. The
//! qualifier and `declassify` are erased before lowering.

use crate::arrays::{Param, ParamKind};
use crate::engine::Cst;
use crate::params::{Arg, VarKind};
use crate::read::Reader;
use crate::resolve_path::{path_span, path_text};
use crate::scoped::Locals;
use crate::structs::{FieldKind, StructLayout, TopDecl};
use recant_ast::ast::{Expr, ExprKind, MemOp, Name, UpdateOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::HashSet;

/// The first secret word an expression reads outside a `declassify`, as
/// written, or `None` when the expression is public.
pub(crate) type Taint = Option<Name>;

impl StructLayout {
    /// The relative paths of the secret leaf fields (scalars and arrays) of
    /// struct type `ty`, in order; every leaf when `all` (a `secret struct`).
    pub(crate) fn secret_leaves(&self, ty: &str, all: bool) -> Vec<String> {
        let mut out = Vec::new();
        self.collect_secret(ty, "", all, &mut out);
        out
    }

    fn collect_secret(&self, ty: &str, prefix: &str, all: bool, out: &mut Vec<String>) {
        let Some(def) = self.types.get(ty) else {
            return;
        };
        for f in &def.fields {
            let path = match prefix {
                "" => f.name.clone(),
                _ => format!("{prefix}.{}", f.name),
            };
            let secret = all || f.secret;
            match &f.kind {
                FieldKind::Scalar(ty) if secret && ty.is_wide() => {
                    out.extend(crate::wide_places::PARAM_LANES.map(|lane| format!("{path}{lane}")));
                }
                FieldKind::Scalar(_) | FieldKind::Array { .. } if secret => out.push(path),
                FieldKind::Struct { type_name } => {
                    self.collect_secret(type_name, &path, secret, out);
                }
                _ => {}
            }
        }
    }
}

/// The secret words of the declarations `decls` on `layout`: scalar
/// variables and arrays by name, struct leaves by their lowered word or
/// array key.
pub(crate) fn globals(decls: &[TopDecl], layout: &StructLayout) -> HashSet<String> {
    let mut out = HashSet::new();
    for d in decls {
        match d {
            TopDecl::Scalar {
                name,
                ty,
                secret: true,
            } => {
                out.insert(name.text.clone());
                if ty.is_wide() {
                    out.extend(crate::wide_places::core_words(name).map(|word| word.text));
                }
            }
            TopDecl::Array {
                name, secret: true, ..
            } => {
                out.insert(name.text.clone());
            }
            TopDecl::StructVar { name, secret, .. } => {
                let Some(inst) = layout.instances.get(&name.text) else {
                    continue;
                };
                for rel in layout.secret_leaves(&inst.type_name, *secret) {
                    let word = (inst.scalars.get(&rel)).or(inst.arrays.get(&rel).map(|a| &a.0));
                    out.extend(word.cloned());
                }
            }
            _ => {}
        }
    }
    out
}

/// An `R-SEC` diagnostic at the secret word `at`.
fn refusal(code: Code, at: &Name, message: String) -> Diagnostic {
    Diagnostic::new(code, at.span, message)
}

impl Locals {
    /// Whether the resolved word, array or parameter path `x` is secret.
    pub(crate) fn is_secret(&self, x: &str) -> bool {
        self.secret.contains(x) || self.secret_params.contains(x)
    }

    pub(crate) fn is_wide_secret(&self, x: &Name) -> bool {
        self.wide_words(x)
            .iter()
            .any(|word| self.is_secret(&word.text))
    }

    /// Record a `local secret` or `let secret` slot.
    pub(crate) fn mark_secret(&mut self, slot: &Name) {
        self.secret.insert(slot.text.clone());
    }

    /// The secret words of a procedure's parameters, by resolved name.
    pub(crate) fn open_secret_params(&mut self, params: &[Param]) {
        for p in params {
            match &p.kind {
                ParamKind::Scalar(ty) if p.secret && ty.is_wide() => {
                    self.secret_params.insert(p.name.text.clone());
                    self.secret_params.extend(
                        crate::wide_places::PARAM_LANES
                            .map(|lane| format!("{}{lane}", p.name.text)),
                    );
                }
                ParamKind::Scalar(_) | ParamKind::Array { .. } | ParamKind::Slice(_)
                    if p.secret =>
                {
                    self.secret_params.insert(p.name.text.clone());
                }
                ParamKind::Struct {
                    type_name,
                    valid_type: true,
                    ..
                } => {
                    for rel in self.structs.secret_leaves(type_name, p.secret) {
                        (self.secret_params).insert(format!("{}.{rel}", p.name.text));
                    }
                }
                _ => {}
            }
        }
    }

    /// The secret leaves of a call argument: `""` for a secret word or
    /// array, the relative paths of a struct's secret leaf fields.
    pub(crate) fn arg_leaves(&self, arg: &Arg) -> Vec<String> {
        let x = &arg.name.text;
        match &arg.kind {
            VarKind::GlobalStruct(ty) => {
                let Some(inst) = self.structs.instances.get(x) else {
                    return Vec::new();
                };
                (self.structs.leaf_paths(ty).into_iter())
                    .filter(|rel| {
                        let word = (inst.scalars.get(rel)).or(inst.arrays.get(rel).map(|a| &a.0));
                        word.is_some_and(|w| self.is_secret(w))
                            || self.secret_params.contains(&format!("{x}.{rel}"))
                    })
                    .collect()
            }
            VarKind::StructParam(ty) => (self.structs.leaf_paths(ty).into_iter())
                .filter(|rel| self.secret_params.contains(&format!("{x}.{rel}")))
                .collect(),
            VarKind::Free | VarKind::Invalid => Vec::new(),
            _ => match self.is_secret(x) {
                true => vec![String::new()],
                false => Vec::new(),
            },
        }
    }

    /// The source spelling of the resolved word `x`: a struct field's path,
    /// a local's name, or `x`.
    pub(crate) fn shown(&self, x: &str) -> String {
        if let Some(path) = self.structs.field_display.get(x) {
            return path.clone();
        }
        for open in self.open.iter().rev() {
            if open.slot == x {
                return open.source.clone();
            }
            let Some(rest) = (open.record.as_deref())
                .and_then(|slot| x.strip_prefix(slot))
                .filter(|rest| rest.starts_with('.'))
            else {
                continue;
            };
            let unit = (self.struct_params.get(&open.slot))
                .is_some_and(|ty| crate::enum_operands::unit_only(&self.structs, ty));
            let rest = crate::wide_places::PARAM_LANES
                .iter()
                .find_map(|lane| rest.strip_suffix(lane))
                .unwrap_or(rest);
            return if unit {
                open.source.clone()
            } else {
                format!("{}{rest}", open.source)
            };
        }
        x.to_string()
    }

    /// `R-SEC-001`: a secret in the condition `what`.
    pub(crate) fn secret_control(&mut self, taint: &Taint, what: &str) {
        if let Some(k) = taint {
            let m = format!(
                "{what} reads secret `{}`: control flow that depends on a secret leaks it through power and timing (L8)",
                k.text
            );
            self.errors.push(refusal(Code::SecretControl, k, m));
        }
    }

    /// `R-SEC-002`: a secret in the address of `what`.
    pub(crate) fn secret_address(&mut self, taint: &Taint, what: &str) {
        if let Some(k) = taint {
            let m = format!(
                "the address of {what} reads secret `{}`: a memory access pattern that depends on a secret leaks it through power and timing (L8)",
                k.text
            );
            self.errors.push(refusal(Code::SecretAddress, k, m));
        }
    }

    /// `R-SEC-004`: the public word `x` written from the secret `k` by `how`.
    fn flow(&mut self, x: &str, k: &Name, how: &str) {
        let m = format!(
            "{how} writes public `{}` from secret `{}`: a secret may reach a public word only through `declassify(...)` (L8)",
            self.shown(x),
            k.text
        );
        self.errors.push(refusal(Code::SecretFlow, k, m));
    }

    /// `x op= e`, or `a[i] op= e` (`array`): a rotation by a secret amount
    /// (`R-SEC-003`), or a secret into a public `x` (`R-SEC-004`).
    pub(crate) fn secret_update_wide(&mut self, op: UpdateOp, x: &Name, taint: &Taint) {
        let low = self.wide_words(x)[0].clone();
        self.secret_update(op, &low, taint, false);
    }

    pub(crate) fn secret_update(&mut self, op: UpdateOp, x: &Name, taint: &Taint, array: bool) {
        let Some(k) = taint else {
            return;
        };
        if matches!(op, UpdateOp::Rotl | UpdateOp::Rotr) {
            let m = format!(
                "the amount of this rotation reads secret `{}`: a rotation by a secret amount has data-dependent power (L8); rotate by a constant",
                k.text
            );
            self.errors.push(refusal(Code::SecretOperation, k, m));
        }
        if !self.is_secret(&x.text) {
            let how = match array {
                true => "this array update",
                false => "this update",
            };
            self.flow(&x.text, k, how);
        }
    }

    /// `a << k`, `a >> k`, `a >>$ k`: a shift by a secret amount
    /// (`R-SEC-003`).
    pub(crate) fn secret_shift(&mut self, taint: &Taint) {
        if let Some(k) = taint {
            let m = format!(
                "the amount of this shift reads secret `{}`: a shift by a secret amount has data-dependent power (L8); shift by a constant or a public amount",
                k.text
            );
            self.errors.push(refusal(Code::SecretOperation, k, m));
        }
    }

    /// A `local` or `let` `x` initialized from `e` and closed with `d`.
    pub(crate) fn secret_init(&mut self, x: &Name, what: &str, taints: [&Taint; 2]) {
        for k in taints.into_iter().flatten() {
            if !self.is_secret(&x.text) {
                self.flow(&x.text, k, what);
            }
        }
    }

    /// `burn x`: the erasure of a secret costs its Hamming weight
    /// (`R-SEC-003`).
    pub(crate) fn secret_burn(&mut self, x: &Name) {
        if self.is_secret(&x.text) {
            let m = format!(
                "`burn` of secret `{}`: an erasure dissipates energy in proportion to the bits it clears, so its power reveals the secret's Hamming weight (L8); uncompute the secret instead",
                self.shown(&x.text)
            );
            self.errors
                .push(Diagnostic::new(Code::SecretOperation, x.span, m));
        }
    }

    /// `x <=> y`, `x <=> a[i]` (`array_xor` false) or `x ^= a[i]` (true),
    /// with `y` the other word or the array: a secret into a public word.
    pub(crate) fn secret_move(&mut self, x: &Name, y: &Name, array_xor: bool, span: Span) {
        let (sx, sy) = (self.is_secret(&x.text), self.is_secret(&y.text));
        let (to, from) = match (sx, sy) {
            (false, true) => (x, y),
            (true, false) if !array_xor => (y, x),
            _ => return,
        };
        let (to, from) = (self.shown(&to.text), self.shown(&from.text));
        let m = format!(
            "this statement moves secret `{from}` into public `{to}`: a secret may reach a public word only through `declassify(...)` (L8)"
        );
        self.errors.push(Diagnostic::new(Code::SecretFlow, span, m));
    }

    /// `x <=> m[e]` (`op` Exch) moves `x` into the public memory.
    pub(crate) fn secret_memory(&mut self, op: MemOp, x: &Name, span: Span) {
        if op == MemOp::Exch && self.is_secret(&x.text) {
            let m = format!(
                "this exchange moves secret `{}` into the data memory `m`, which is public (L8); keep the secret in a `secret array`",
                self.shown(&x.text)
            );
            self.errors.push(Diagnostic::new(Code::SecretFlow, span, m));
        }
    }

    pub(crate) fn secret_output(&mut self, x: &Name) {
        if self.is_secret(&x.text) {
            let name = self.shown(&x.text);
            let message = format!(
                "out_commit would emit secret {name} (L8); copy through declassify(...) into a public word first"
            );
            self.errors.push(refusal(Code::SecretFlow, x, message));
        }
    }
}

impl Reader<'_> {
    pub(crate) fn declassify_value(
        &self,
        n: &Cst,
        wide: Option<crate::types::ScalarType>,
        atoms: &impl Fn(&Cst) -> Option<crate::read_expr::Value>,
        span: Span,
    ) -> Result<crate::read_expr::Value, Diagnostic> {
        let [inner] = crate::read::kids(n, crate::grammar::Rule::Expression)[..] else {
            return Err(self.odd(n));
        };
        let mut value = self.read_value_atoms(inner, wide, atoms)?;
        value.set_span(span);
        value.taint = None;
        value.depth += 1;
        Ok(value)
    }

    /// The taint of the place `n`, read as `e`: the place as written when
    /// its word is secret.
    pub(crate) fn place_taint(&self, n: &Cst, e: &Expr, wide: bool) -> Result<Taint, Diagnostic> {
        let ExprKind::Var(x) = &e.kind else {
            return Ok(None);
        };
        let locals = self.locals.borrow();
        if !(locals.is_secret(&x.text) || wide && locals.is_wide_secret(x)) {
            return Ok(None);
        }
        let path = self.place(n)?;
        Ok(Some(Name {
            text: path_text(&path),
            span: path_span(&path),
        }))
    }
}

/// A call argument whose secrecy is not its parameter's, leaf by leaf
/// (`R-SEC-004`).
pub(crate) fn check_arg(
    param: &Param,
    arg: &Arg,
    callee: &str,
    structs: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) {
    let (want, leaves) = match &param.kind {
        ParamKind::Struct { type_name, .. } => (
            structs.secret_leaves(type_name, param.secret),
            structs.leaf_paths(type_name),
        ),
        _ => (
            match param.secret {
                true => vec![String::new()],
                false => Vec::new(),
            },
            vec![String::new()],
        ),
    };
    let Some(rel) = (leaves.iter()).find(|rel| want.contains(rel) != arg.secret.contains(rel))
    else {
        return;
    };
    let join = |base: &str| match rel.as_str() {
        "" => base.to_string(),
        _ => format!("{base}.{rel}"),
    };
    let (a, p) = (join(&arg.source), join(&param.name.text));
    let m = match want.contains(rel) {
        false => format!(
            "this call passes secret `{a}` to public parameter `{p}` of `{callee}`: arguments pass by reference, so the callee could move the secret into a public word (L8); declare the parameter `secret`"
        ),
        true => format!(
            "this call passes public `{a}` to secret parameter `{p}` of `{callee}`: arguments pass by reference, so a secret the callee writes into its parameter would reach `{a}` (L8); pass a secret word"
        ),
    };
    errors.push(Diagnostic::new(Code::SecretFlow, arg.name.span, m));
}

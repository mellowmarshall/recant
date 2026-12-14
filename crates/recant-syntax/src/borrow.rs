use crate::arrays::{ArrayAccessKind, Param};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::{Arg, RawStmt, VarKind};
use crate::structs::StructLayout;
use recant_ast::ast::{MemOp, Name, StmtKind};
use recant_ast::diag::{Code, Diagnostic};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Borrow {
    Bare,
    Shared,
    Exclusive,
}

impl Borrow {
    pub(crate) fn read(n: &Cst) -> Self {
        if n.kids.iter().any(|k| k.rule == Rule::MutableQualifier) {
            Self::Exclusive
        } else if n.kids.iter().any(|k| k.rule == Rule::And) {
            Self::Shared
        } else {
            Self::Bare
        }
    }

    pub(crate) fn shared(self) -> bool {
        self == Self::Shared
    }

    fn spelling(self) -> &'static str {
        if self.shared() { "&" } else { "&mut" }
    }
}

pub(crate) fn named_under(root: &str, name: &str) -> bool {
    name == root
        || name
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('.'))
}

pub(crate) type Borrows = HashMap<String, Vec<String>>;

pub(crate) fn writes(stmt: &RawStmt) -> [Option<&Name>; 2] {
    match stmt {
        RawStmt::Core(st) => match &st.kind {
            StmtKind::Update { x, .. }
            | StmtKind::Mem { x, .. }
            | StmtKind::Park { x, .. }
            | StmtKind::Wake { x, .. }
            | StmtKind::Burn(x)
            | StmtKind::InExch(x)
            | StmtKind::InEnd(x) => [Some(x), None],
            StmtKind::Swap(x, y) => [Some(x), Some(y)],
            _ => [None, None],
        },
        RawStmt::ArrayAccess { kind, array, .. } => match kind {
            ArrayAccessKind::Mem { op, x, .. } => [Some(x), (*op == MemOp::Exch).then_some(array)],
            ArrayAccessKind::Update { .. } => [Some(array), None],
            ArrayAccessKind::Counted { x, .. } => [Some(x), None],
        },
        _ => [None, None],
    }
}

pub(crate) fn check_writes(stmt: &RawStmt, params: &[Param], errors: &mut Vec<Diagnostic>) {
    if matches!(stmt, RawStmt::ArrayAccess { kind: ArrayAccessKind::Mem { x, .. }, .. } if x.text.starts_with("$indexed_record"))
    {
        return;
    }
    for name in writes(stmt).into_iter().flatten() {
        if is_shared(params, &name.text) {
            errors.push(Diagnostic::new(
                Code::BorrowMutation,
                name.span,
                format!(
                    "cannot write `{}` through a shared borrow",
                    display_place(&name.text)
                ),
            ));
        }
    }
}

fn display_place(name: &str) -> &str {
    crate::wide_places::PARAM_LANES
        .iter()
        .find_map(|lane| name.strip_suffix(lane))
        .unwrap_or(name)
}

pub(crate) fn is_shared(params: &[Param], name: &str) -> bool {
    params.iter().any(|p| {
        p.borrow.shared()
            && (named_under(&p.name.text, name)
                || crate::wide_places::PARAM_LANES
                    .iter()
                    .any(|lane| p.name.text.strip_suffix(lane) == Some(name)))
    })
}

pub(crate) fn check_mode(
    arg: &Arg,
    param: &Param,
    caller_params: &[Param],
    callee: &str,
    structs: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) {
    let shared = is_shared(caller_params, &arg.name.text)
        || (structs.arg_footprint(arg).iter()).any(|key| is_shared(caller_params, key));
    let message = if !param.borrow.shared() && shared {
        format!(
            "cannot pass shared borrow `{}` to exclusive parameter `{}` of `{callee}`",
            arg.source,
            display_place(&param.name.text)
        )
    } else if arg.borrow != Borrow::Bare && arg.borrow.shared() != param.borrow.shared() {
        format!(
            "parameter `{}` of `{callee}` expects `{}`, but argument `{}` uses `{}`",
            display_place(&param.name.text),
            param.borrow.spelling(),
            arg.source,
            arg.borrow.spelling(),
        )
    } else {
        return;
    };
    errors.push(Diagnostic::new(
        Code::BorrowMutation,
        arg.name.span,
        message,
    ));
}

#[derive(Clone, Copy)]
struct Access<'a> {
    source: &'a str,
    shared: bool,
    annotated: bool,
}

#[derive(Default)]
pub(crate) struct CallBorrows<'a> {
    seen: HashMap<String, Access<'a>>,
}

impl<'a> CallBorrows<'a> {
    pub(crate) fn arg(
        &mut self,
        arg: &'a Arg,
        param: &Param,
        callee: &str,
        globals: &HashSet<String>,
        structs: &StructLayout,
        errors: &mut Vec<Diagnostic>,
    ) {
        let access = Access {
            source: &arg.source,
            shared: param.borrow.shared(),
            annotated: param.borrow != Borrow::Bare || arg.borrow != Borrow::Bare,
        };
        let footprint = structs.arg_footprint(arg);
        if let Some(prev) = footprint
            .iter()
            .filter_map(|key| self.seen.get(key))
            .find(|prev| !access.shared || !prev.shared)
        {
            let msg = if prev.source == arg.source {
                format!(
                    "argument `{}` is passed more than once to `{callee}` (L2 aliasing)",
                    arg.source
                )
            } else {
                format!(
                    "argument `{}` aliases earlier argument `{}` in call to `{callee}` (L2 aliasing)",
                    arg.source, prev.source,
                )
            };
            errors.push(Diagnostic::new(
                conflict(access.annotated || prev.annotated),
                arg.name.span,
                msg,
            ));
        } else if let Some(msg) = global_alias(arg, callee, &footprint, globals, structs) {
            errors.push(Diagnostic::new(
                conflict(access.annotated),
                arg.name.span,
                msg,
            ));
        }
        for key in footprint {
            let prev = self.seen.entry(key).or_insert(access);
            if !access.shared && prev.shared {
                *prev = access;
            }
        }
    }
}

fn conflict(annotated: bool) -> Code {
    if annotated {
        Code::BorrowConflict
    } else {
        Code::AliasedArgument
    }
}

fn global_alias(
    arg: &Arg,
    callee: &str,
    footprint: &[String],
    globals: &HashSet<String>,
    structs: &StructLayout,
) -> Option<String> {
    let hit = footprint.iter().find(|key| globals.contains(*key))?;
    let name = &arg.name.text;
    let kind = match arg.kind {
        VarKind::Global(_) => format!("global variable `{name}`"),
        VarKind::GlobalArray(..) if !structs.field_display.contains_key(hit) => {
            format!("declared array `{name}`")
        }
        VarKind::GlobalArray(..) | VarKind::GlobalStruct(_) | VarKind::GlobalField(_) => {
            let disp = structs.field_display.get(hit).unwrap_or(hit);
            format!("struct field `{disp}`")
        }
        _ => return None,
    };
    Some(format!(
        "argument `{}` aliases {kind} referenced in `{callee}` (L2 aliasing)",
        arg.source,
    ))
}

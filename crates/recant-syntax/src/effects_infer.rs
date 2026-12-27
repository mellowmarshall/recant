use crate::arrays::{ArrayAccessKind, ArrayLayout, Param, ParamKind};
use crate::effects_parse::{Cap, Trap};
use crate::frames::Cycles;
use crate::params::{Arg, RawProc, RawStmt, VarKind};
use crate::structs::{FieldKind, StructLayout};
use recant_ast::ast::{BinOp, Expr, ExprKind, Stmt, StmtKind, WideOp};
use recant_ast::check::MAIN;
use recant_ast::span::Span;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub(crate) struct Origin {
    pub(crate) span: Span,
    pub(crate) via: Option<String>,
    pub(crate) uncall: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Summary {
    pub(crate) caps: [Option<Origin>; 4],
    pub(crate) traps: [Option<Origin>; 5],
}

impl Summary {
    pub(crate) fn add_cap(&mut self, cap: Cap, origin: Origin) -> bool {
        let slot = &mut self.caps[cap as usize];
        if slot.is_none() {
            *slot = Some(origin);
            return true;
        }
        false
    }

    pub(crate) fn add_trap(&mut self, trap: Trap, origin: Origin) -> bool {
        let slot = &mut self.traps[trap as usize];
        if slot.is_none() {
            *slot = Some(origin);
            return true;
        }
        false
    }

    pub(crate) fn has_horizon_cap(&self) -> bool {
        self.caps[Cap::Burn as usize].is_some() || self.caps[Cap::Horizon as usize].is_some()
    }
}

pub(crate) struct CollectCtx<'a> {
    pub(crate) caller: usize,
    pub(crate) procs: &'a [RawProc],
    pub(crate) params: &'a [Param],
    pub(crate) layout: &'a ArrayLayout,
    pub(crate) structs: &'a StructLayout,
    pub(crate) by_name: &'a HashMap<&'a str, usize>,
    pub(crate) cycles: &'a Cycles,
    pub(crate) sum: &'a mut Summary,
    pub(crate) edges: &'a mut Vec<(usize, bool, Span)>,
}

impl CollectCtx<'_> {
    fn cap(&mut self, cap: Cap, span: Span) {
        self.sum.add_cap(
            cap,
            Origin {
                span,
                via: None,
                uncall: false,
            },
        );
    }

    fn trap(&mut self, trap: Trap, span: Span) {
        self.sum.add_trap(
            trap,
            Origin {
                span,
                via: None,
                uncall: false,
            },
        );
    }

    pub(crate) fn body(&mut self, body: &[RawStmt]) {
        for stmt in body {
            match stmt {
                RawStmt::PendingWith(_) => unreachable!("with already resolved"),
                RawStmt::Core(st) => self.core(st),
                RawStmt::If { c, t, f, d, .. } => {
                    self.expr(c);
                    if let Some(d) = d {
                        self.expr(d);
                    }
                    self.body(t);
                    self.body(f);
                }
                RawStmt::Loop { a, b, r, c, .. } => {
                    self.expr(a);
                    self.expr(c);
                    self.body(b);
                    self.body(r);
                }
                RawStmt::Call {
                    uncall,
                    proc,
                    args,
                    frame,
                    span,
                } => {
                    self.call_args(args, *span);
                    let dst = (proc.text != MAIN)
                        .then(|| self.by_name.get(proc.text.as_str()).copied())
                        .flatten();
                    let extra_frame = args.iter().any(|a| a.indexed.is_some())
                        || dst.is_some_and(|j| {
                            self.procs[j]
                                .params
                                .iter()
                                .any(|p| matches!(p.kind, ParamKind::Slice(_)))
                        });
                    if self.cycles.on_cycle(self.caller, proc) && (!frame.is_empty() || extra_frame)
                    {
                        self.cap(Cap::Memory, *span);
                    }
                    if let Some(dst) = dst {
                        self.edges.push((dst, *uncall, *span));
                    }
                }
                RawStmt::ArrayAccess {
                    kind,
                    array,
                    index,
                    span,
                    ..
                } => {
                    if !crate::spatial_lower::channel_storage(&array.text) {
                        self.cap(Cap::Memory, *span);
                    }
                    self.expr(index);
                    if let ArrayAccessKind::Update { rhs, .. } = kind {
                        self.expr(rhs);
                    }
                    if !self.in_bounds(kind, &array.text, index) {
                        self.trap(Trap::Bounds, *span);
                    }
                }
            }
        }
    }

    fn core(&mut self, st: &Stmt) {
        match &st.kind {
            StmtKind::Skip | StmtKind::Swap(..) => {}
            StmtKind::Update { e, .. } => self.expr(e),
            StmtKind::Mem { e, .. } => {
                self.cap(Cap::Memory, st.span);
                self.trap(Trap::Bounds, st.span);
                self.expr(e);
            }
            StmtKind::Park { .. } | StmtKind::Wake { .. } => self.cap(Cap::Park, st.span),
            StmtKind::Burn(_) => self.cap(Cap::Burn, st.span),
            StmtKind::InExch(_) => {
                self.cap(Cap::Horizon, st.span);
                self.trap(Trap::Horizon, st.span);
            }
            StmtKind::InEnd(_) | StmtKind::OutCommit(_) => self.cap(Cap::Horizon, st.span),
            StmtKind::If { c, t, f, d } => {
                self.expr(c);
                self.expr(d);
                for s in t.iter().chain(f) {
                    self.core(s);
                }
            }
            StmtKind::Loop { a, b, r, c } => {
                self.expr(a);
                self.expr(c);
                for s in b.iter().chain(r) {
                    self.core(s);
                }
            }
            StmtKind::Call(p) | StmtKind::Uncall(p) => {
                if p.text != MAIN
                    && let Some(&dst) = self.by_name.get(p.text.as_str())
                {
                    let uncall = matches!(st.kind, StmtKind::Uncall(_));
                    self.edges.push((dst, uncall, st.span));
                }
            }
        }
    }

    fn call_args(&mut self, args: &[Arg], span: Span) {
        for (idx, arg) in args.iter().enumerate() {
            let Some(range) = arg.range.as_deref() else {
                continue;
            };
            self.expr(&range[0]);
            self.expr(&range[1]);
            let static_ok = match arg.kind {
                VarKind::GlobalArray(len, _) | VarKind::ArrayParam(len, _) => {
                    matches!(
                        (&range[0].kind, &range[1].kind),
                        (ExprKind::Lit(lo), ExprKind::Lit(hi)) if *lo <= *hi && *hi <= len
                    )
                }
                _ => false,
            };
            let dynamic_peer = args.iter().enumerate().any(|(other_idx, other)| {
                other_idx != idx
                    && other.name.text == arg.name.text
                    && other.range.as_deref().is_some_and(|r| {
                        !matches!(
                            (&r[0].kind, &r[1].kind),
                            (ExprKind::Lit(_), ExprKind::Lit(_))
                        )
                    })
            });
            if !static_ok || dynamic_peer {
                self.trap(Trap::Bounds, span);
            }
        }
    }

    fn in_bounds(&self, kind: &ArrayAccessKind, array: &str, index: &Expr) -> bool {
        if matches!(kind, ArrayAccessKind::Counted { .. }) {
            return true;
        }
        let ExprKind::Lit(k) = index.kind else {
            return false;
        };
        let known_len = self.known_array_len(array);
        known_len.is_some_and(|len| k < len)
    }

    fn known_array_len(&self, array: &str) -> Option<u32> {
        if let Some(info) = self.layout.arrays.get(array) {
            return Some(info.len);
        }
        for param in self.params {
            if param.name.text == array {
                return match param.kind {
                    ParamKind::Array { len, .. } => Some(len),
                    _ => None,
                };
            }
            if let ParamKind::Struct { type_name, .. } = &param.kind
                && let Some(rel) = array
                    .strip_prefix(param.name.text.as_str())
                    .and_then(|rest| rest.strip_prefix('.'))
            {
                return struct_array_len(self.structs, type_name, rel);
            }
        }
        None
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Lit(_) | ExprKind::Var(_) => {}
            ExprKind::Not(a) | ExprKind::Shift(_, a, _) => self.expr(a),
            ExprKind::Bin(op, a, b) => {
                self.expr(a);
                self.expr(b);
                let div_safe = match op {
                    BinOp::Div | BinOp::Rem => matches!(b.kind, ExprKind::Lit(d) if d != 0),
                    BinOp::SDiv | BinOp::SRem => {
                        matches!(b.kind, ExprKind::Lit(d) if d != 0 && d != u32::MAX)
                    }
                    _ => true,
                };
                if !div_safe {
                    self.trap(Trap::DivZero, e.span);
                }
            }
            ExprKind::Wide(lane, args) => {
                for a in args.iter() {
                    self.expr(a);
                }
                let div_safe = match lane.op {
                    WideOp::Div | WideOp::Rem => matches!(
                        (&args[2].kind, &args[3].kind),
                        (ExprKind::Lit(lo), ExprKind::Lit(hi)) if *lo != 0 || *hi != 0
                    ),
                    WideOp::SDiv | WideOp::SRem => matches!(
                        (&args[2].kind, &args[3].kind),
                        (ExprKind::Lit(lo), ExprKind::Lit(hi))
                            if (*lo != 0 || *hi != 0) && !(*lo == u32::MAX && *hi == u32::MAX)
                    ),
                    WideOp::MulHi | WideOp::SMulHi => true,
                };
                if !div_safe {
                    self.trap(Trap::DivZero, e.span);
                }
            }
        }
    }
}

fn struct_array_len(structs: &StructLayout, type_name: &str, rel: &str) -> Option<u32> {
    let def = structs.types.get(type_name)?;
    let (head, tail) = match rel.split_once('.') {
        Some((h, t)) => (h, Some(t)),
        None => (rel, None),
    };
    let field = def.fields.iter().find(|f| f.name == head)?;
    match (&field.kind, tail) {
        (FieldKind::Array { len, .. }, None) => Some(*len),
        (FieldKind::Struct { type_name }, Some(rest)) => struct_array_len(structs, type_name, rest),
        _ => None,
    }
}

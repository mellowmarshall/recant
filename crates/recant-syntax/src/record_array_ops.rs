use crate::arrays::ArrayAccessKind;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::{RawStmt, VarKind};
use crate::read::{Reader, kids};
use crate::read_expr::Value;
use crate::types::{ExprType, ScalarType};
use recant_ast::ast::{Expr, MemOp, Name};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

impl Reader<'_> {
    pub(crate) fn array_path(&self, n: &Cst) -> Result<Vec<Name>, Diagnostic> {
        let [p] = kids(n, Rule::Place)[..] else {
            return Err(self.odd(n));
        };
        let mut path = self.place(p)?;
        let fields = kids(n, Rule::Identifier);
        if !fields.is_empty() {
            let arg = self.locals.borrow_mut().arg_place(path.clone());
            if !matches!(arg.kind, VarKind::Invalid)
                && !matches!(&arg.kind, VarKind::GlobalStruct(ty) | VarKind::StructParam(ty) if crate::record_arrays::parts(ty).is_some())
            {
                return Err(Diagnostic::new(
                    Code::ArrayKind,
                    self.span(n),
                    "indexed fields require an array of records",
                ));
            }
            path.extend(
                fields
                    .into_iter()
                    .map(|f| self.name(f))
                    .collect::<Result<Vec<_>, _>>()?,
            );
        }
        Ok(path)
    }

    pub(crate) fn array_index(&self, n: &Cst) -> Result<Expr, Diagnostic> {
        let path = self.array_path(n)?;
        let arg = self.locals.borrow_mut().arg_place(path);
        let dims = if arg.dims.is_empty() {
            vec![u32::MAX]
        } else {
            arg.dims
        };
        self.axis_index(n, &dims)
    }

    pub(crate) fn array_element(
        &self,
        n: &Cst,
    ) -> Result<(Name, Option<ScalarType>, Expr), Diagnostic> {
        self.element_at(n, self.array_path(n)?)
    }

    fn element_at(
        &self,
        n: &Cst,
        path: Vec<Name>,
    ) -> Result<(Name, Option<ScalarType>, Expr), Diagnostic> {
        let (array, ty) = self.locals.borrow_mut().array_place(path);
        let dims = self.locals.borrow().shape(&array.text, u32::MAX);
        Ok((array, ty, self.axis_index(n, &dims)?))
    }

    pub(crate) fn record_exchange(
        &self,
        target: &Cst,
        el: &Cst,
        op: MemOp,
        span: Span,
    ) -> Result<Option<Vec<RawStmt>>, Diagnostic> {
        if !kids(el, Rule::Identifier).is_empty() || self.is_byte_index(el) {
            return Ok(None);
        }
        let [place] = kids(el, Rule::Place)[..] else {
            return Err(self.odd(el));
        };
        let path = self.place(place)?;
        if self.locals.borrow().struct_type_of(&path[0].text).is_none() {
            return Ok(None);
        }
        let array = self.locals.borrow_mut().arg_place(path);
        let (VarKind::GlobalStruct(array_ty) | VarKind::StructParam(array_ty)) = &array.kind else {
            return Ok(None);
        };
        let Some((record, _)) = crate::record_arrays::parts(array_ty) else {
            return Ok(None);
        };
        let record = record.to_owned();
        if op != MemOp::Exch {
            return Err(Diagnostic::new(
                Code::StructKind,
                span,
                "whole-record XOR is not supported; exchange the element or update a scalar field",
            ));
        }
        let target = self.locals.borrow_mut().arg_place(self.place(target)?);
        if !matches!(&target.kind, VarKind::GlobalStruct(ty) | VarKind::StructParam(ty) if ty == &record)
        {
            return Err(Diagnostic::new(
                Code::TypeMismatch,
                span,
                format!("record element exchange requires exactly {record}"),
            ));
        }
        let index = self.array_index(el)?;
        let mut locals = self.locals.borrow_mut();
        let leaves = locals.structs.leaf_scalars(&record);
        let mut out = Vec::new();
        for rel in leaves {
            let x = match &target.kind {
                VarKind::GlobalStruct(_) => {
                    locals.structs.instances[&target.name.text].scalars[&rel].clone()
                }
                _ => format!("{}.{rel}", target.name.text),
            };
            if let Some(at) = crate::arrays::expr_occurs(&x, &index) {
                return Err(Diagnostic::new(
                    Code::SelfUpdate,
                    at,
                    "record array address reads a leaf of the exchanged record",
                ));
            }
            let (rel, lane) = if let Some(rel) = rel.strip_suffix(".$lo") {
                (rel, 0)
            } else if let Some(rel) = rel.strip_suffix(".$hi") {
                (rel, 1)
            } else {
                (rel.as_str(), 0)
            };
            let array_name = match &array.kind {
                VarKind::GlobalStruct(_) => locals.structs.instances[&array.name.text].arrays[rel]
                    .0
                    .clone(),
                _ => format!("{}.{rel}", array.name.text),
            };
            let x = Name { text: x, span };
            let array = Name {
                text: array_name,
                span,
            };
            locals.secret_move(&x, &array, false, span);
            out.push(RawStmt::ArrayAccess {
                kind: ArrayAccessKind::Mem { op, x, lane },
                array,
                index: index.clone(),
                inverted: false,
                span,
            });
        }
        Ok(Some(out))
    }

    pub(crate) fn record_array_value(&self, el: &Cst) -> Result<Value, Diagnostic> {
        let field = !kids(el, Rule::Identifier).is_empty();
        self.record_array_leaf(el, self.array_path(el)?, field)
    }

    pub(crate) fn record_array_leaf(
        &self,
        el: &Cst,
        path: Vec<Name>,
        field: bool,
    ) -> Result<Value, Diagnostic> {
        let span = self.span(el);
        let before = self.locals.borrow().errors.len();
        let (array, ty, index) = self.element_at(el, path)?;
        let mut locals = self.locals.borrow_mut();
        let Some(ty) = ty else {
            if locals.errors.len() > before {
                return Err(locals.errors.remove(before));
            }
            return Err(Diagnostic::new(
                Code::ArrayKind,
                span,
                "an expression array read requires a scalar array element or record field",
            ));
        };
        let secret = locals.is_secret(&array.text);
        let taint = secret.then(|| Name {
            text: locals.shown(&array.text),
            span,
        });
        let mut words = Vec::new();
        for lane in 0..ty.words() {
            let prefix = if kids(el, Rule::Expression).len() > 1 {
                "$multi_read"
            } else if field {
                "$record_read"
            } else {
                "$array_read"
            };
            let x = locals.fresh_temp(prefix, span);
            if secret {
                locals.mark_secret(&x);
            }
            self.array_reads.borrow_mut().push(RawStmt::ArrayAccess {
                kind: ArrayAccessKind::Mem {
                    op: MemOp::Xor,
                    x: x.clone(),
                    lane,
                },
                array: array.clone(),
                index: index.clone(),
                inverted: false,
                span,
            });
            words.push(crate::wide64::var(&x));
        }
        Ok(if ty.is_wide() {
            Value::wide(words.try_into().expect("two wide lanes"), ty, taint, false)
        } else {
            Value::word(words.remove(0), ExprType::Known(ty), taint)
        })
    }

    pub(crate) fn capture_reads<T>(
        &self,
        f: impl FnOnce() -> Result<T, Diagnostic>,
    ) -> Result<(T, Vec<RawStmt>), Diagnostic> {
        let previous = self.array_reads.take();
        let result = f();
        let reads = self.array_reads.replace(previous);
        Ok((result?, reads))
    }

    pub(crate) fn wrap_reads(
        &self,
        setup: Vec<RawStmt>,
        body: Vec<RawStmt>,
        first: usize,
        span: Span,
    ) -> Result<Vec<RawStmt>, Diagnostic> {
        if setup.is_empty() {
            return Ok(body);
        }
        let lets = read_slots(&setup);
        if lets
            .iter()
            .any(|n| n.text.starts_with("$const_read") || n.text.starts_with("$multi_read"))
        {
            let mut reads = std::collections::HashSet::new();
            crate::const_array_lut::dependencies(&setup, &mut reads);
            for stmt in &body {
                if let RawStmt::Core(st) = stmt
                    && let recant_ast::ast::StmtKind::Update { x, .. } = &st.kind
                    && reads.contains(&x.text)
                {
                    return Err(Diagnostic::new(
                        Code::SelfUpdate,
                        span,
                        "the update writes its constant table index",
                    ));
                }
            }
        }
        if let Some(error) = crate::read_with::expansion_limit(&setup, &body, lets.len(), span) {
            return Err(error);
        }
        let locals = self.locals.borrow();
        let names: Vec<_> = lets.iter().map(|x| x.text.clone()).collect();
        let inner = locals
            .slots_since(first)
            .filter(|x| !names.iter().any(|n| n == x))
            .map(str::to_owned)
            .collect();
        Ok(vec![RawStmt::PendingWith(Box::new(
            crate::read_with::PendingWith {
                block: crate::with_uncompute::WithBlock {
                    initializers: Vec::new(),
                    pattern: lets
                        .iter()
                        .any(|n| n.text.starts_with("$array_read"))
                        .then_some(crate::match_indexed::Guard::ArrayRead),
                    setup,
                    body,
                    lets: names,
                    inner,
                    sources: locals
                        .open_sources()
                        .map(|(slot, source)| (slot.to_owned(), source.to_owned()))
                        .collect(),
                    span,
                },
                lets,
            },
        ))])
    }

    pub(crate) fn forbid_reads<T>(
        &self,
        span: Span,
        where_msg: &str,
        f: impl FnOnce() -> Result<T, Diagnostic>,
    ) -> Result<T, Diagnostic> {
        let (value, reads) = self.capture_reads(f)?;
        if where_msg == "`fi` exit assertions"
            && !reads.is_empty()
            && read_slots(&reads)
                .iter()
                .all(|n| n.text.starts_with("$const_read"))
        {
            self.array_reads.borrow_mut().extend(reads);
            return Ok(value);
        }
        if !reads.is_empty() {
            return Err(Diagnostic::new(
                Code::ArrayKind,
                span,
                format!(
                    "record array field reads are not allowed in {where_msg}; bind the field in a variable or `with` block"
                ),
            ));
        }
        Ok(value)
    }

    pub(crate) fn stmt(&self, n: &Cst) -> Result<Vec<RawStmt>, Diagnostic> {
        let first = self.locals.borrow().slot_count();
        let (body, setup) = self.capture_reads(|| self.stmt_inner(n))?;
        self.wrap_reads(setup, body, first, self.span(n))
    }
}

pub(crate) fn read_slots(reads: &[RawStmt]) -> Vec<Name> {
    let mut out = Vec::new();
    for read in reads {
        match read {
            RawStmt::ArrayAccess {
                kind: ArrayAccessKind::Mem { x, .. },
                ..
            } => out.push(x.clone()),
            RawStmt::Core(stmt) => {
                if let recant_ast::ast::StmtKind::Update { x, .. } = &stmt.kind
                    && x.text.starts_with("$const_read")
                {
                    out.push(x.clone());
                }
            }
            RawStmt::If { t, f, .. } => {
                out.extend(read_slots(t));
                out.extend(read_slots(f));
            }
            _ => {}
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|x| seen.insert(x.text.clone()));
    out
}

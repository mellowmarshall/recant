//! The reading of a concrete tree into the AST, with the span of every
//! node.
//!
//! The reading knows the statement productions by name (each is one core
//! form) and the operators through [`Spelled`]; it does not restate the
//! expression levels: an expression production is a list of operands and
//! operators, folded to the left, so the grammar alone fixes precedence and
//! associativity.
//!
//! Declaration and procedure-header reading live in [`crate::read_decl`];
//! statement reading lives in [`crate::read_stmt`].

use crate::arrays::ArrayLayout;
use crate::ast::{Name, Program};
use crate::const_expr::ConstValue;
use crate::contracts::Found;
use crate::contracts_template::{self, Expanded};
use crate::diag::{Code, Diagnostic};
use crate::engine::{Cst, MAX_DEPTH};
use crate::grammar::Rule;
use crate::lexer::{Kind, Token};
use crate::params::{self, RawProc};
use crate::parse::FileContext;
use crate::scoped::Locals;
use crate::span::Span;
use crate::structs::{ConstWord, StructLayout};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;

/// The diagnostic of an expression that chains more than [`MAX_DEPTH`]
/// operators, or of a program that nests deeper (`nesting`).
pub(crate) fn too_deep(span: Span, nesting: bool) -> Diagnostic {
    let message = match nesting {
        true => format!(
            "the program nests more than {MAX_DEPTH} grammar productions deep here; \
             a pair of parentheses takes 11 of them, an `if` or a `from` 3, a `!` 1"
        ),
        false => format!("an expression chains more than {MAX_DEPTH} operators"),
    };
    Diagnostic::new(Code::TooDeep, span, message)
}

/// The reader of one parse.
pub(crate) struct Reader<'a> {
    pub(crate) toks: &'a [Token],
    /// The scopes of the locals ([`crate::scoped`]).
    pub(crate) locals: RefCell<Locals>,
    /// Whether the program declares any `array` (top-level or parameter).
    pub(crate) has_arrays: Cell<bool>,
    /// The contracts read, which the program erases ([`crate::contracts`]).
    pub(crate) contracts: RefCell<Found>,
    pub(crate) array_reads: RefCell<Vec<crate::params::RawStmt>>,
}

pub(crate) fn leaf(n: &Cst) -> &Cst {
    match n.kids.as_slice() {
        [only] => leaf(only),
        _ => n,
    }
}

pub(crate) fn kids(n: &Cst, r: Rule) -> Vec<&Cst> {
    n.kids.iter().filter(|k| k.rule == r).collect()
}

impl<'a> Reader<'a> {
    /// The reader of `toks`.
    pub(crate) fn new(toks: &'a [Token]) -> Self {
        Reader {
            toks,
            locals: RefCell::default(),
            has_arrays: Cell::new(false),
            contracts: RefCell::default(),
            array_reads: RefCell::default(),
        }
    }

    /// The span of the tokens of `n`.
    pub(crate) fn span(&self, n: &Cst) -> Span {
        let first = self.toks.get(n.start).map(|t| t.span);
        let last = self.toks.get(n.end.wrapping_sub(1)).map(|t| t.span);
        match (first, last) {
            (Some(a), Some(b)) if n.end > n.start => a.to(b),
            (Some(a), _) => Span::point(a.start),
            _ => Span::default(),
        }
    }

    pub(crate) fn odd(&self, n: &Cst) -> Diagnostic {
        Diagnostic::new(
            Code::Syntax,
            self.span(n),
            format!("the parser does not know this shape of {}", n.rule.name()),
        )
    }

    pub(crate) fn name(&self, n: &Cst) -> Result<Name, Diagnostic> {
        let n = leaf(n);
        match self.toks.get(n.start) {
            Some(t) if n.rule == Rule::Identifier && t.kind == Kind::Identifier => Ok(Name {
                text: self.toks[n.start..n.end]
                    .iter()
                    .map(|t| t.text.as_str())
                    .collect(),
                span: self.span(n),
            }),
            _ => Err(self.odd(n)),
        }
    }

    pub(crate) fn number_value(&self, n: &Cst) -> Result<ConstValue, Diagnostic> {
        match self.toks.get(n.start).map(|t| t.kind) {
            Some(Kind::Number(v)) => Ok(ConstValue::Word(v)),
            Some(Kind::WideNumber(v)) => Ok(ConstValue::Wide(v)),
            Some(Kind::Character(v)) => Ok(ConstValue::Word(u32::from(v))),
            _ => Err(self.odd(n)),
        }
    }

    pub(crate) fn number(&self, n: &Cst) -> Result<u32, Diagnostic> {
        self.number_value(n)?.word().ok_or_else(|| {
            Diagnostic::new(
                Code::TypeMismatch,
                self.span(n),
                "expected a literal below 2^32",
            )
        })
    }

    pub(crate) fn const_word(&self, n: &Cst) -> Result<ConstWord, Diagnostic> {
        let atom = leaf(n);
        if matches!(atom.rule, Rule::Number | Rule::CharacterLiteral) {
            return Ok(ConstWord::Lit(self.number(atom)?, self.span(atom)));
        }
        Ok(ConstWord::Expr(self.const_expr(n)?, self.span(n)))
    }

    pub(crate) fn place(&self, n: &Cst) -> Result<Vec<Name>, Diagnostic> {
        let ids = kids(n, Rule::Identifier);
        if ids.is_empty() {
            return Err(self.odd(n));
        }
        ids.into_iter().map(|id| self.name(id)).collect()
    }

    /// The program of `n`, or every diagnostic of its reading.
    pub(crate) fn program(
        &self,
        n: &Cst,
        file: Option<&FileContext<'_>>,
    ) -> Result<Program, Vec<Diagnostic>> {
        if !crate::impl_methods::present(n) {
            return self.program_lowered(n, file);
        }
        let mut tree = n.clone();
        let mut tokens = self.toks.to_vec();
        crate::impl_methods::definitions(&mut tree, &mut tokens).map_err(|d| vec![d])?;
        let reader = Reader::new(&tokens);
        let result = reader.program_lowered(&tree, file);
        self.contracts.replace(reader.contracts.take());
        result
    }

    fn program_lowered(
        &self,
        n: &Cst,
        file: Option<&FileContext<'_>>,
    ) -> Result<Program, Vec<Diagnostic>> {
        let imports = self.import_decls(n).map_err(|d| vec![d])?;
        if !imports.is_empty() {
            let Some(file) = file else {
                let ds = imports
                    .into_iter()
                    .map(|(raw, span, _)| {
                        Diagnostic::new(
                            Code::Import,
                            span,
                            format!(
                                "cannot resolve `import \"{raw}\"` without a source file path (use `parse_file`)"
                            ),
                        )
                    })
                    .collect();
                return Err(ds);
            };
            return crate::imports::build_program(self, n, &imports, file);
        }
        let mut tree = n.clone();
        let mut tokens = self.toks.to_vec();
        let mut initial = StructLayout::default();
        initial.aliases = crate::type_alias::prepare(&mut tree, &mut tokens, &mut initial)
            .map_err(|d| vec![d])?;
        crate::method_calls::prepare(&mut tree, &mut tokens, &initial, &mut [])?;
        crate::const_generics::prepare(&mut tree, &mut tokens, &mut initial, &mut [])?;
        let reader = Reader::new(&tokens);
        let result = reader.prepared_program(&tree, initial);
        self.contracts.replace(reader.contracts.take());
        result
    }

    fn prepared_program(&self, n: &Cst, initial: StructLayout) -> Result<Program, Vec<Diagnostic>> {
        let mut decl_errors = Vec::new();
        let (vars, layout, raw_procs, span) =
            self.unscoped(n, initial, &mut decl_errors).map_err(|d| {
                decl_errors.push(d);
                crate::diag::sorted_unique(std::mem::take(&mut decl_errors))
            })?;
        let (slots, struct_layout, suppressed, mut errors) = self.locals.take().finish();
        errors.extend(decl_errors);
        self.finish_program(
            vars,
            slots,
            layout,
            struct_layout,
            suppressed,
            raw_procs,
            0,
            span,
            errors,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finish_program(
        &self,
        mut vars: Vec<Name>,
        mut slots: Vec<Name>,
        layout: ArrayLayout,
        struct_layout: StructLayout,
        suppressed: HashSet<String>,
        mut raw_procs: Vec<RawProc>,
        imported_count: usize,
        span: Span,
        mut errors: Vec<Diagnostic>,
    ) -> Result<Program, Vec<Diagnostic>> {
        crate::if_exit::resolve_withs(
            &mut raw_procs,
            imported_count,
            &struct_layout,
            &mut slots,
            None,
            &mut |_, d| errors.push(d),
        );
        crate::if_exit::check_from(&raw_procs, imported_count, &struct_layout, &mut errors);
        let slot_names: HashSet<&str> = slots.iter().map(|s| s.text.as_str()).collect();
        crate::with_uncompute::check_from(
            &raw_procs,
            imported_count,
            &struct_layout,
            &slot_names,
            &mut errors,
        );
        // a contract's template is built from the procedures as read
        let raw = (!self.contracts.borrow().list.is_empty()).then(|| raw_procs.clone());
        let expanded = params::expand(
            &vars,
            &slots,
            &layout,
            &struct_layout,
            &suppressed,
            raw_procs,
            &mut errors,
        );
        if !errors.is_empty() {
            return Err(crate::diag::sorted_unique(errors));
        }
        vars.extend(slots);
        let crate::specialize::ExpandedProcs {
            procs,
            origins,
            loops,
            borrows,
        } = expanded.unwrap_or_default();
        let mut found = self.contracts.borrow_mut();
        (found.origins, found.loops, found.borrows) = (origins, loops, borrows);
        found.arrays = contracts_template::regions(&layout);
        found.enum_tags = crate::enums::tag_indices(&struct_layout, &vars);
        drop(found);
        if let Some(raw) = raw {
            let x = Expanded {
                raw: &raw,
                vars: &vars,
                procs: &procs,
                layout: &layout,
                structs: &struct_layout,
            };
            let mut found = self.contracts.borrow_mut();
            contracts_template::build(&mut found.list, &x);
        }
        Ok(Program { vars, procs, span })
    }
}

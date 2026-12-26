//! Reading top-level declarations (`const`, `struct`, `array`, scalar) and
//! procedure headers from the concrete syntax tree ([`crate::read::Reader`]).

use crate::arrays::{ArrayLayout, Param, ParamKind};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::lexer::Token;
use crate::params::RawProc;
use crate::read::{Reader, kids};
use crate::scoped::Locals;
use crate::structs::{self, ConstWord, FieldDecl, StructLayout, TopDecl};
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::HashSet;

pub(crate) fn header_kids(n: &Cst, r: Rule) -> Vec<&Cst> {
    if n.rule == Rule::ModuleHeader {
        return kids(n, r);
    }
    kids(n, Rule::ModuleHeader)
        .into_iter()
        .flat_map(|h| kids(h, r))
        .collect()
}

pub(crate) fn proc_has_array_param(p: &Cst, toks: &[Token], structs: &StructLayout) -> bool {
    if crate::local_arrays::present(p, toks, structs) {
        return true;
    }
    kids(p, Rule::ParameterList).into_iter().any(|pl| {
        kids(pl, Rule::Parameter).into_iter().any(|param| {
            param.kids.last().is_some_and(|decl| {
                decl.kids.iter().any(|k| match k.rule {
                    Rule::ArrayDeclaration | Rule::SliceDeclaration => true,
                    Rule::StructDeclaration | Rule::EnumDeclaration => kids(k, Rule::Identifier)
                        .first()
                        .and_then(|id| Reader::new(toks).name(id).ok())
                        .is_some_and(|n| {
                            n.text.starts_with('[') || structs.type_has_arrays(&n.text)
                        }),
                    _ => false,
                })
            })
        })
    })
}

impl Reader<'_> {
    pub(crate) fn scalar_type(&self, n: &Cst) -> Result<Option<ScalarType>, Diagnostic> {
        match &kids(n, Rule::ScalarType)[..] {
            [] => Ok(None),
            [st] => ScalarType::from_rule(st.kids[0].rule)
                .map(Some)
                .ok_or_else(|| self.odd(st)),
            _ => Err(self.odd(n)),
        }
    }

    fn var_decl(&self, n: &Cst) -> Result<(Name, ScalarType), Diagnostic> {
        let ty = self.scalar_type(n)?.unwrap_or_default();
        match &kids(n, Rule::Identifier)[..] {
            [name] => Ok((self.name(name)?, ty)),
            _ => Err(self.odd(n)),
        }
    }

    fn array_decl(&self, n: &Cst) -> Result<(Name, ScalarType, ConstWord), Diagnostic> {
        let name = self.name(kids(n, Rule::Identifier)[0])?;
        let (elem_ty, size) = self.array_type(n)?;
        Ok((name, elem_ty, size))
    }

    fn struct_decl(&self, n: &Cst) -> Result<(Name, Name), Diagnostic> {
        match &kids(n, Rule::Identifier)[..] {
            [type_name, name] => {
                let mut ty = self.name(type_name)?;
                if n.rule == Rule::EnumDeclaration {
                    ty.text = crate::enums::type_key(&ty.text);
                }
                Ok((ty, self.name(name)?))
            }
            _ => Err(self.odd(n)),
        }
    }

    /// Whether declaration `n` is qualified `secret` (Law L8).
    pub(crate) fn secret(&self, n: &Cst) -> bool {
        !kids(n, Rule::SecretQualifier).is_empty()
    }

    fn check_secret(&self, n: &Cst, what: &str) -> Result<bool, Diagnostic> {
        let count = kids(n, Rule::SecretQualifier).len();
        if count > 1 {
            return Err(Diagnostic::new(
                Code::Syntax,
                self.span(n),
                format!("duplicate `secret` qualifier on {what}"),
            ));
        }
        Ok(count == 1)
    }

    fn field_decl(&self, n: &Cst) -> Result<FieldDecl, Diagnostic> {
        let [child] = n.kids.as_slice() else {
            return Err(self.odd(n));
        };
        let secret = self.check_secret(child, "field")?;
        match child.rule {
            Rule::ArrayDeclaration => {
                let (name, elem_ty, size) = self.array_decl(child)?;
                Ok(FieldDecl::Array {
                    name,
                    elem_ty,
                    size,
                    secret,
                })
            }
            Rule::StructDeclaration | Rule::EnumDeclaration => {
                let (type_name, name) = self.struct_decl(child)?;
                Ok(FieldDecl::Struct {
                    type_name,
                    name,
                    secret,
                    infer_enum: infer_enum(child),
                })
            }
            Rule::VariableDeclaration => {
                let (name, ty) = self.var_decl(child)?;
                Ok(FieldDecl::Scalar { name, ty, secret })
            }
            _ => Err(self.odd(child)),
        }
    }

    fn param(&self, n: &Cst) -> Result<(Param, bool), Diagnostic> {
        let child = self.param_decl(n)?;
        let borrow = crate::borrow::Borrow::read(n);
        if self.secret(n) && self.secret(child) {
            return Err(Diagnostic::new(
                Code::Syntax,
                self.span(n),
                "duplicate `secret` qualifier on parameter",
            ));
        }
        let secret = self.secret(n) || self.secret(child);
        match child.rule {
            Rule::ArrayDeclaration => {
                let is_simd = crate::ed2027_simd::is_simd_node(child);
                let (name, elem_ty, size) = self.array_decl(child)?;
                let size_span = size.span();
                let resolved = self.locals.borrow_mut().const_word(&size);
                crate::simd_calls::validate_array_param(
                    child, is_simd, elem_ty, resolved, self, size_span,
                );
                Ok((
                    Param {
                        name,
                        kind: ParamKind::Array {
                            dims: crate::multi_dim::dimensions(
                                &size,
                                &self.locals.borrow().structs,
                                &mut Vec::new(),
                            )
                            .unwrap_or_default(),
                            len: resolved.unwrap_or(0),
                            elem_ty,
                            valid_size: resolved.is_some(),
                            size_span,
                        },
                        borrow,
                        secret,
                    },
                    is_simd,
                ))
            }
            Rule::StructDeclaration | Rule::EnumDeclaration => {
                let (type_name, name) = self.struct_decl(child)?;
                let mut locals = self.locals.borrow_mut();
                let mut errors = Vec::new();
                crate::record_arrays::ensure(&mut locals.structs, &type_name, &mut errors);
                locals.errors.extend(errors);
                let key = locals
                    .structs
                    .record_key(&type_name.text, infer_enum(child));
                let valid_type = locals.structs.types.contains_key(key.as_ref());
                Ok((
                    Param {
                        name,
                        kind: ParamKind::Struct {
                            type_name: key.into_owned(),
                            valid_type,
                            type_span: type_name.span,
                        },
                        borrow,
                        secret,
                    },
                    false,
                ))
            }
            Rule::VariableDeclaration | Rule::SliceDeclaration => {
                let (name, ty) = self.var_decl(child)?;
                let kind = match child.rule {
                    Rule::SliceDeclaration => ParamKind::Slice(ty),
                    _ => ParamKind::Scalar(ty),
                };
                Ok((
                    Param {
                        name,
                        kind,
                        borrow,
                        secret,
                    },
                    false,
                ))
            }
            _ => Err(self.odd(child)),
        }
    }

    fn param_decl<'a>(&self, n: &'a Cst) -> Result<&'a Cst, Diagnostic> {
        kids(n, Rule::ParameterDeclaration)
            .first()
            .and_then(|decl| decl.kids.first())
            .ok_or_else(|| self.odd(n))
    }

    pub(crate) fn import_decls(
        &self,
        n: &Cst,
    ) -> Result<Vec<crate::imports_alias::Import>, Diagnostic> {
        header_kids(n, Rule::ImportDeclaration)
            .into_iter()
            .map(|imp| {
                let [lit] = kids(imp, Rule::StringLiteral)[..] else {
                    return Err(self.odd(imp));
                };
                let Some(tok) = self.toks.get(lit.start) else {
                    return Err(self.odd(lit));
                };
                let raw = tok
                    .text
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .ok_or_else(|| self.odd(lit))?;
                Ok((
                    raw.to_string(),
                    self.span(imp),
                    kids(imp, Rule::Identifier)
                        .first()
                        .map(|n| self.name(n))
                        .transpose()?,
                ))
            })
            .collect()
    }

    pub(crate) fn top_decl(&self, d: &Cst) -> Result<TopDecl, Diagnostic> {
        let [child] = d.kids.as_slice() else {
            return Err(self.odd(d));
        };
        let secret = self.check_secret(child, "declaration")?;
        match child.rule {
            Rule::ConstAssert => self.const_assertion(child).map(TopDecl::ConstAssert),
            Rule::ConstFunction => self.const_function(child).map(TopDecl::ConstFunction),
            Rule::EnumDefinition => self.enum_definition(child),
            Rule::ConstDeclaration => Ok(TopDecl::Const {
                name: self.name(kids(child, Rule::Identifier)[0])?,
                value: self.const_initializer(child)?,
            }),
            Rule::StructDefinition => match (
                &kids(child, Rule::Identifier)[..],
                &kids(child, Rule::FieldList)[..],
            ) {
                ([name], [fl]) => {
                    let fields = kids(fl, Rule::FieldDeclaration)
                        .into_iter()
                        .map(|fd| self.field_decl(fd))
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok(TopDecl::StructDef {
                        name: self.name(name)?,
                        fields,
                    })
                }
                _ => Err(self.odd(child)),
            },
            Rule::StructDeclaration | Rule::EnumDeclaration => {
                let (type_name, name) = self.struct_decl(child)?;
                Ok(TopDecl::StructVar {
                    type_name,
                    name,
                    secret,
                    infer_enum: infer_enum(child),
                })
            }
            Rule::ArrayDeclaration => {
                let (name, elem_ty, size) = self.array_decl(child)?;
                Ok(TopDecl::Array {
                    name,
                    elem_ty,
                    size,
                    secret,
                })
            }
            Rule::VariableDeclaration => {
                let (name, ty) = self.var_decl(child)?;
                Ok(TopDecl::Scalar { name, ty, secret })
            }
            _ => Err(self.odd(child)),
        }
    }

    pub(crate) fn collect_param_names(
        &self,
        procs: &[&Cst],
    ) -> Result<HashSet<String>, Diagnostic> {
        let mut out = HashSet::new();
        for p in procs {
            for pl in kids(p, Rule::ParameterList) {
                for param in kids(pl, Rule::Parameter) {
                    let child = self.param_decl(param)?;
                    let name = match child.rule {
                        Rule::ArrayDeclaration
                        | Rule::SliceDeclaration
                        | Rule::VariableDeclaration => kids(child, Rule::Identifier)
                            .first()
                            .ok_or_else(|| self.odd(child))
                            .and_then(|n| self.name(n))?,
                        Rule::StructDeclaration | Rule::EnumDeclaration => {
                            let (_, name) = self.struct_decl(child)?;
                            name
                        }
                        _ => return Err(self.odd(child)),
                    };
                    out.insert(name.text);
                }
            }
        }
        Ok(out)
    }

    pub(crate) fn read_proc(
        &self,
        p: &Cst,
        record_contracts: bool,
        decl_errors: &mut Vec<Diagnostic>,
    ) -> Result<RawProc, Diagnostic> {
        let param_lists = kids(p, Rule::ParameterList);
        let (params, param_simd, params_span) = match &param_lists[..] {
            [] => (Vec::new(), Vec::new(), None),
            [pl] => {
                let pairs = kids(pl, Rule::Parameter)
                    .into_iter()
                    .map(|param| self.param(param))
                    .collect::<Result<Vec<_>, _>>()?;
                let (params, flags): (Vec<_>, Vec<_>) = pairs.into_iter().unzip();
                (params, flags, Some(self.span(pl)))
            }
            _ => return Err(self.odd(p)),
        };
        match (
            &kids(p, Rule::Identifier)[..],
            &kids(p, Rule::Statements)[..],
        ) {
            ([name], [body]) => {
                let name = self.name(name)?;
                self.attributes(p, &name, decl_errors)?;
                self.record_proc_effects(p, &name, decl_errors);
                self.check_proc_name(&name, decl_errors);
                {
                    let mut locals = self.locals.borrow_mut();
                    locals.open_params(&params);
                    let mut expanded_flags = Vec::new();
                    for (param, is_simd) in params.iter().zip(&param_simd) {
                        if *is_simd {
                            locals.simd.params.insert(param.name.text.clone());
                        }
                        let count = match param.kind {
                            ParamKind::Scalar(ty) if ty.is_wide() => 2,
                            _ => 1,
                        };
                        expanded_flags.extend(std::iter::repeat_n(*is_simd, count));
                    }
                    locals.simd.register_proc(&name.text, expanded_flags);
                }
                let clauses = self.clauses(p, decl_errors)?;
                self.stray_contract_forms(body, decl_errors);
                let body = self.stmts(body)?;
                self.finish_proc_effects(&name);
                self.locals.borrow_mut().close_params();
                let raw = RawProc {
                    name,
                    params: crate::wide_places::expand_params(params),
                    params_span,
                    body,
                    span: self.proc_span(p),
                    withs: Vec::new(),
                };
                if record_contracts {
                    let specs = crate::loop_spec::has_spec(&raw.body);
                    self.record_contract(&raw.name, clauses, specs);
                }
                Ok(raw)
            }
            _ => Err(self.odd(p)),
        }
    }

    pub(crate) fn unscoped(
        &self,
        n: &Cst,
        initial: structs::StructLayout,
        decl_errors: &mut Vec<Diagnostic>,
    ) -> Result<(Vec<Name>, ArrayLayout, Vec<RawProc>, Span), Diagnostic> {
        let decls: Vec<TopDecl> = header_kids(n, Rule::Declaration)
            .into_iter()
            .map(|d| self.top_decl(d))
            .collect::<Result<_, _>>()?;
        let proc_csts = kids(n, Rule::Procedure);
        let reserved = self.collect_param_names(&proc_csts)?;
        let (vars, mut layout, struct_layout) =
            structs::build_decls(&decls, &reserved, initial, decl_errors);
        crate::const_word::validate_aliases(&struct_layout, decl_errors);
        self.contracts.borrow_mut().declared = vars.len();
        self.has_arrays.set(
            !layout.arrays.is_empty()
                || proc_csts
                    .iter()
                    .any(|p| proc_has_array_param(p, self.toks, &struct_layout)),
        );
        let secret = crate::secret::globals(&decls, &struct_layout);
        let mut locals = Locals::new(&layout.arrays, struct_layout);
        locals.secret = secret;
        crate::ed2027_simd::collect_decls(
            n,
            self.toks,
            &locals.structs,
            &mut locals.simd,
            decl_errors,
        );
        self.locals.replace(locals);
        let procs = proc_csts
            .into_iter()
            .map(|p| self.read_proc(p, true, decl_errors))
            .collect::<Result<_, _>>()?;
        self.locals.borrow_mut().append_local_arrays(&mut layout);
        Ok((vars, layout, procs, self.span(n)))
    }

    fn check_proc_name(&self, name: &Name, errors: &mut Vec<Diagnostic>) {
        let locals = self.locals.borrow();
        if locals.structs.const_fns.contains_key(&name.text)
            || locals.structs.consts.contains_key(&name.text)
            || locals.structs.bad_consts.contains(&name.text)
        {
            errors.push(Diagnostic::new(
                Code::Duplicate,
                name.span,
                format!("procedure `{}` has the name of a declared const", name.text),
            ));
        } else if locals.structs.aliases.contains_key(&name.text) {
            errors.push(Diagnostic::new(
                Code::Duplicate,
                name.span,
                format!(
                    "procedure `{}` has the name of a declared type alias",
                    name.text
                ),
            ));
        } else if locals.structs.types.contains_key(&name.text)
            || locals.structs.bad_types.contains(&name.text)
        {
            errors.push(Diagnostic::new(
                Code::Duplicate,
                name.span,
                format!(
                    "procedure `{}` has the name of a declared struct type",
                    name.text
                ),
            ));
        }
    }
}

pub(crate) fn infer_enum(n: &Cst) -> bool {
    n.kids.iter().any(|k| k.rule == Rule::ModernNamedType)
}

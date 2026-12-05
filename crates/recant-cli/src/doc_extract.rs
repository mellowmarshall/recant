//! Module extraction for `recant doc`: CST inspection, `//!` / `///` doc-comment
//! pairing, contracts, attributes, and `recant-mir::cost` inference.

use crate::doc::{
    ArrayDoc, BudgetDoc, ConstDoc, EnumDoc, FieldDoc, GlobalDoc, ImportDoc, LoopDoc, ModuleDoc,
    ProcDoc, StructDoc,
};
use crate::doc_cost::{check_and_cost, proc_cost};
use crate::doc_param::{collect_enum_names, decl_name_ty, read_param, scalar_name};
use crate::energy_programs::Costed;
use crate::exit::Exit;
use crate::stages::{self, fail};
use recant_ast::contracts::Contracted;
use recant_ast::span::{Lines, Span};
use recant_energy::Params;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::{KW_FN, Rule};
use recant_syntax::lexer::{Token, lex};
use recant_syntax::parse::concrete;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) fn extract_module(
    raw: &Path,
    canon: &Path,
    rel: &str,
    canon_map: &HashMap<PathBuf, String>,
    params: &Params,
) -> Result<ModuleDoc, Exit> {
    let label = raw.to_string_lossy();
    let src = stages::read(&label)?;
    let (contracted, costed) = check_and_cost(raw, &label, &src)?;
    let (toks, tree) = concrete(&src)
        .map_err(|_| fail(Exit::Internal, format!("{label}: could not build CST")))?;
    let lines = Lines::new(&src);
    let raw_lines: Vec<&str> = src.lines().collect();
    let doc = module_doc_comment(&src, &lines, toks.first().map(|t| t.span.start));
    let edition = header_kids(&tree, Rule::EditionDeclaration)
        .first()
        .and_then(|d| toks.get(d.start + 1))
        .and_then(|t| strip_quotes(&t.text));
    let parent = canon.parent().unwrap_or_else(|| Path::new(""));
    let imports = header_kids(&tree, Rule::ImportDeclaration)
        .into_iter()
        .filter_map(|imp| {
            let lit = kid(imp, Rule::StringLiteral)?;
            let raw_imp = strip_quotes(&toks.get(lit.start)?.text)?;
            let target = fs::canonicalize(parent.join(&raw_imp))
                .ok()
                .and_then(|p| canon_map.get(&p).cloned());
            Some(ImportDoc {
                alias: kid(imp, Rule::Identifier).map(|n| tok_text(&toks, n)),
                raw: raw_imp,
                target,
            })
        })
        .collect();
    let enums = extract_enums(&tree, &toks, &lines, &raw_lines);
    let enum_names = collect_enum_names(canon, &tree, &toks, &enums);
    let (mut consts, structs, arrays, globals) =
        extract_decls(&tree, &toks, &lines, &raw_lines, &enum_names);
    crate::doc_generic::constants(&tree, &toks, &src, &mut consts);
    let mut procs = tree
        .kids
        .iter()
        .flat_map(|node| {
            if node.rule == Rule::ImplBlock {
                let owner = kid(node, Rule::Identifier).map(|id| tok_text(&toks, id));
                kids(node, Rule::Procedure)
                    .into_iter()
                    .map(|p| (p, owner.clone()))
                    .collect::<Vec<_>>()
            } else if node.rule == Rule::Procedure {
                vec![(node, None)]
            } else {
                Vec::new()
            }
        })
        .map(|(p, owner)| {
            extract_proc(
                p,
                owner.as_deref(),
                &toks,
                &lines,
                &raw_lines,
                &enum_names,
                &contracted,
                &costed,
                params,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    crate::doc_generic::methods(&tree, &toks, &src, &mut procs);
    crate::doc_generic::const_functions(&tree, &toks, &src, &mut procs);
    Ok(ModuleDoc {
        path: rel.to_string(),
        title: rel.strip_suffix(".rc").unwrap_or(rel).to_string(),
        doc,
        edition,
        imports,
        aliases: header_kids(&tree, Rule::Declaration)
            .into_iter()
            .filter_map(|d| {
                let a = kid(d, Rule::TypeAlias)?;
                let name = kid(a, Rule::Identifier)?;
                let ty = kid(a, Rule::ModernType)?;
                let span = cst_span(&toks, a);
                Some(ConstDoc {
                    name: tok_text(&toks, name),
                    expr: norm_ws(lines.text(cst_span(&toks, ty))),
                    doc: leading_doc(&lines, &raw_lines, span.start),
                    line: lines.pos(span.start).line,
                })
            })
            .collect(),
        consts,
        structs,
        enums,
        arrays,
        globals,
        procs,
    })
}

fn extract_decls(
    tree: &Cst,
    toks: &[Token],
    lines: &Lines<'_>,
    raw_lines: &[&str],
    enums: &HashSet<String>,
) -> (Vec<ConstDoc>, Vec<StructDoc>, Vec<ArrayDoc>, Vec<GlobalDoc>) {
    let (mut consts, mut structs, mut arrays, mut globals) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for d in header_kids(tree, Rule::Declaration) {
        let Some(child) = d.kids.first() else {
            continue;
        };
        let sp = cst_span(toks, d);
        let line = lines.pos(sp.start).line;
        let doc = leading_doc(lines, raw_lines, sp.start);
        let secret = kid(child, Rule::SecretQualifier).is_some();
        match child.rule {
            Rule::ConstDeclaration => {
                if let (Some(n), Some(e)) =
                    (kid(child, Rule::Identifier), kid(child, Rule::Expression))
                {
                    consts.push(ConstDoc {
                        name: tok_text(toks, n),
                        expr: norm_ws(lines.text(cst_span(toks, e))),
                        doc,
                        line,
                    });
                }
            }
            Rule::StructDefinition => {
                if let (Some(n), Some(fl)) =
                    (kid(child, Rule::Identifier), kid(child, Rule::FieldList))
                {
                    let fields = kids(fl, Rule::FieldDeclaration)
                        .into_iter()
                        .filter_map(|fd| {
                            let c = fd.kids.first()?;
                            let (name, ty) = decl_name_ty(toks, c, enums)?;
                            Some(FieldDoc {
                                name,
                                ty,
                                secret: kid(c, Rule::SecretQualifier).is_some(),
                            })
                        })
                        .collect();
                    structs.push(StructDoc {
                        signature: crate::doc_generic::type_signature(child, toks),
                        name: tok_text(toks, n),
                        fields,
                        doc,
                        line,
                    });
                }
            }
            Rule::ArrayDeclaration => {
                if let (Some(n), Some(sz)) =
                    (kid(child, Rule::Identifier), kid(child, Rule::ConstWord))
                {
                    arrays.push(ArrayDoc {
                        name: tok_text(toks, n),
                        ty: decl_name_ty(toks, child, enums)
                            .map(|(_, ty)| ty)
                            .map(|ty| {
                                if ty.starts_with('[') {
                                    ty
                                } else {
                                    format!(
                                        "array {}[{}]",
                                        scalar_name(toks, child),
                                        spaced_text(toks, sz)
                                    )
                                }
                            })
                            .unwrap_or_default(),
                        elem_ty: scalar_name(toks, child),
                        len: spaced_text(toks, sz),
                        secret,
                        doc,
                        line,
                    });
                }
            }
            Rule::StructDeclaration | Rule::EnumDeclaration | Rule::VariableDeclaration => {
                if let Some((name, ty)) = decl_name_ty(toks, child, enums) {
                    globals.push(GlobalDoc {
                        name,
                        ty,
                        secret,
                        doc,
                        line,
                    });
                }
            }
            _ => {}
        }
    }
    (consts, structs, arrays, globals)
}

fn extract_enums(tree: &Cst, toks: &[Token], lines: &Lines<'_>, raw: &[&str]) -> Vec<EnumDoc> {
    header_kids(tree, Rule::Declaration)
        .into_iter()
        .filter_map(|decl| {
            let node = kid(decl, Rule::EnumDefinition)?;
            let name = tok_text(toks, kid(node, Rule::Identifier)?);
            let start = cst_span(toks, decl).start;
            Some(EnumDoc {
                signature: crate::doc_generic::type_signature(node, toks),
                name,
                variants: kids(node, Rule::EnumVariant)
                    .into_iter()
                    .map(|variant| norm_ws(lines.text(cst_span(toks, variant))))
                    .collect(),
                doc: leading_doc(lines, raw, start),
                line: lines.pos(start).line,
            })
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn extract_proc(
    p: &Cst,
    owner: Option<&str>,
    toks: &[Token],
    lines: &Lines<'_>,
    raw_lines: &[&str],
    enums: &HashSet<String>,
    contracted: &Contracted,
    costed: &Costed,
    params: &Params,
) -> Result<ProcDoc, Exit> {
    let name = kid(p, Rule::Identifier)
        .map(|n| tok_text(toks, n))
        .unwrap_or_default();
    let name = owner.map_or_else(|| name.clone(), |owner| format!("{owner}::{name}"));
    let full_sp = cst_span(toks, p);
    let kw_tok = kids(p, Rule::Attribute).last().map_or(p.start, |a| a.end);
    let kw_byte = toks.get(kw_tok).map_or(full_sp.start, |t| t.span.start);
    let doc = leading_doc(lines, raw_lines, full_sp.start)
        .or_else(|| leading_doc(lines, raw_lines, kw_byte));
    let line = lines.pos(kw_byte).line;
    let param_docs: Vec<_> = kids(p, Rule::ParameterList)
        .into_iter()
        .flat_map(|pl| {
            pl.kids
                .iter()
                .filter(|p| matches!(p.rule, Rule::Parameter | Rule::ReceiverParameter))
        })
        .filter_map(|param| read_param(toks, param, enums, owner))
        .collect();
    let signature = if toks
        .get(kw_tok)
        .is_some_and(|tok| tok.matches_terminal(KW_FN))
    {
        let end = kid(p, Rule::ParameterList).map_or(full_sp.end, |pl| cst_span(toks, pl).end);
        norm_ws(lines.text(Span::new(kw_byte, end)))
    } else if param_docs.is_empty() {
        format!("procedure {name}")
    } else {
        let list: Vec<&str> = param_docs.iter().map(|pd| pd.sig.as_str()).collect();
        format!("procedure {name}({})", list.join(", "))
    };
    let signature = if kid(p, Rule::ConstParameters).is_some() {
        let mut parts: Vec<_> = kids(p, Rule::Attribute)
            .into_iter()
            .map(|a| norm_ws(lines.text(cst_span(toks, a))))
            .collect();
        parts.push(signature);
        parts.join("\n")
    } else {
        signature
    };
    let (mut requires, mut ensures) = (Vec::new(), Vec::new());
    for cc in kids(p, Rule::ContractClause) {
        if let Some(cl) = cc.kids.first()
            && let Some(cond) = kid(cl, Rule::ContractCondition)
        {
            let text = norm_ws(lines.text(cst_span(toks, cond)));
            match cl.rule {
                Rule::RequiresClause => requires.push(text),
                Rule::EnsuresClause => ensures.push(text),
                _ => {}
            }
        }
    }
    let mut loops = Vec::new();
    if let Some(body) = kid(p, Rule::Statements) {
        collect_loops(body, toks, lines, &mut loops);
    }
    let mut deny = Vec::new();
    for a in kids(p, Rule::Attribute) {
        if kid(a, Rule::Identifier).is_some_and(|n| tok_text(toks, n) == recant_syntax::attrs::DENY)
            && let Some(lint) = kid(a, Rule::AttributeArgs).and_then(|x| kid(x, Rule::Identifier))
        {
            let text = tok_text(toks, lint);
            if !deny.contains(&text) {
                deny.push(text);
            }
        }
    }
    let declaration = kid(p, Rule::Identifier)
        .map(|id| cst_span(toks, id))
        .unwrap_or_default();
    let budgets = contracted
        .budgets
        .iter()
        .find(|b| {
            b.proc.text == name
                || contracted
                    .origins
                    .get(&b.proc.text)
                    .is_some_and(|o| o == &name)
                || b.proc.span == declaration
        })
        .map(|b| {
            b.limits
                .iter()
                .map(|l| BudgetDoc {
                    class: l.class.clone(),
                    limit: l.limit,
                })
                .collect()
        })
        .unwrap_or_default();
    let cost = proc_cost(&name, declaration, contracted, costed, params)?;
    Ok(ProcDoc {
        name,
        signature,
        params: param_docs,
        doc,
        line,
        requires,
        ensures,
        loops,
        deny,
        budgets,
        cost,
    })
}

fn collect_loops(n: &Cst, toks: &[Token], lines: &Lines<'_>, out: &mut Vec<LoopDoc>) {
    if n.rule == Rule::LoopStatement {
        let mut invariants = Vec::new();
        let mut decreases = None;
        for lc in kids(n, Rule::LoopClause) {
            if let Some(cl) = lc.kids.first()
                && let Some(cond) = kid(cl, Rule::ContractCondition)
            {
                let text = norm_ws(lines.text(cst_span(toks, cond)));
                match cl.rule {
                    Rule::InvariantClause => invariants.push(text),
                    Rule::DecreasesClause => decreases = Some(text),
                    _ => {}
                }
            }
        }
        if !invariants.is_empty() || decreases.is_some() {
            out.push(LoopDoc {
                line: lines.pos(cst_span(toks, n).start).line,
                invariants,
                decreases,
            });
        }
    }
    for k in &n.kids {
        collect_loops(k, toks, lines, out);
    }
}

pub(super) fn header_kids(n: &Cst, r: Rule) -> Vec<&Cst> {
    if n.rule == Rule::ModuleHeader {
        return kids(n, r);
    }
    kids(n, Rule::ModuleHeader)
        .into_iter()
        .flat_map(|h| kids(h, r))
        .collect()
}

pub(super) fn kid(n: &Cst, r: Rule) -> Option<&Cst> {
    n.kids.iter().find(|k| k.rule == r)
}

pub(super) fn kids(n: &Cst, r: Rule) -> Vec<&Cst> {
    n.kids.iter().filter(|k| k.rule == r).collect()
}

fn cst_span(toks: &[Token], n: &Cst) -> Span {
    match (
        toks.get(n.start).map(|t| t.span),
        toks.get(n.end.wrapping_sub(1)).map(|t| t.span),
    ) {
        (Some(a), Some(b)) if n.end > n.start => a.to(b),
        (Some(a), _) => Span::point(a.start),
        _ => Span::default(),
    }
}

pub(super) fn tok_text(toks: &[Token], n: &Cst) -> String {
    toks.get(n.start..n.end)
        .map(|ts| ts.iter().map(|t| t.text.as_str()).collect())
        .unwrap_or_default()
}

pub(super) fn spaced_text(toks: &[Token], n: &Cst) -> String {
    let mut out = String::new();
    let mut end = 0;
    for token in toks.get(n.start..n.end).into_iter().flatten() {
        if !out.is_empty() && token.span.start > end {
            out.push(' ');
        }
        out.push_str(&token.text);
        end = token.span.end;
    }
    out
}

pub(super) fn strip_quotes(s: &str) -> Option<String> {
    s.strip_prefix('"')
        .and_then(|x| x.strip_suffix('"'))
        .map(String::from)
}

fn norm_ws(s: &str) -> String {
    let tokens = lex(s).tokens;
    let mut out = String::new();
    let mut end = 0;
    for token in tokens {
        if !out.is_empty() && token.span.start > end {
            out.push(' ');
        }
        out.push_str(&token.text);
        end = token.span.end;
    }
    out
}

fn module_doc_comment(src: &str, lines: &Lines<'_>, first_tok: Option<usize>) -> Option<String> {
    let stop = first_tok.map_or(usize::MAX, |b| lines.pos(b).line as usize);
    let mut out = Vec::new();
    for (i, line) in src.lines().enumerate() {
        if i + 1 >= stop {
            break;
        }
        if let Some(rest) = line.trim_start().strip_prefix("//!") {
            out.push(rest.strip_prefix(' ').unwrap_or(rest));
        }
    }
    trim_doc(out)
}

pub(crate) fn leading_doc(
    lines: &Lines<'_>,
    raw_lines: &[&str],
    byte_start: usize,
) -> Option<String> {
    let pos = lines.pos(byte_start);
    let idx = (pos.line as usize).checked_sub(1)?;
    let prefix: String = raw_lines
        .get(idx)?
        .chars()
        .take((pos.col as usize).saturating_sub(1))
        .collect();
    if !prefix.trim().is_empty() {
        return None;
    }
    let mut out = Vec::new();
    let mut cur = idx;
    while cur > 0 {
        cur -= 1;
        let t = raw_lines[cur].trim_start();
        if let Some(rest) = t.strip_prefix("///")
            && !rest.starts_with('/')
        {
            out.push(rest.strip_prefix(' ').unwrap_or(rest));
        } else {
            break;
        }
    }
    out.reverse();
    trim_doc(out)
}

fn trim_doc(mut lines: Vec<&str>) -> Option<String> {
    while lines.first().is_some_and(|l| l.is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

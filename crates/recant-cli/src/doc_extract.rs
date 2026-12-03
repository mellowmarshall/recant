//! Module extraction for `recant doc`: CST inspection, `//!` / `///` doc-comment
//! pairing, contracts, attributes, and `recant-mir::cost` inference.

use crate::doc::{
    ArrayDoc, BudgetDoc, ConstDoc, EnumDoc, FieldDoc, GlobalDoc, ImportDoc, LoopDoc, ModuleDoc,
    ParamDoc, ProcDoc, StructDoc,
};
use crate::doc_cost::{check_and_cost, proc_cost};
use crate::energy_programs::Costed;
use crate::exit::Exit;
use crate::stages::{self, fail};
use recant_energy::Params;
use recant_syntax::contracts::Contracted;
use recant_syntax::engine::{self, Cst, Special, Stream};
use recant_syntax::grammar::{HASH, KW_PROCEDURE, Rule};
use recant_syntax::lexer::{Kind, Token, lex};
use recant_syntax::parse::RECOVERY;
use recant_syntax::span::{Lines, Span};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

struct Tokens<'a>(&'a [Token]);

impl Stream for Tokens<'_> {
    fn size(&self) -> usize {
        self.0.len()
    }
    fn terminal(&self, i: usize, t: &str) -> Option<usize> {
        self.0.get(i)?.matches_terminal(t).then_some(i + 1)
    }
    fn class(&self, i: usize, r: Rule) -> Option<bool> {
        let want = |k: &Kind| match r {
            Rule::Identifier => Some(matches!(k, Kind::Identifier | Kind::Error)),
            Rule::Number => Some(matches!(
                k,
                Kind::Number(_) | Kind::WideNumber(_) | Kind::Error
            )),
            Rule::CharacterLiteral => Some(matches!(k, Kind::Character(_) | Kind::Error)),
            Rule::ByteStringLiteral => Some(matches!(k, Kind::ByteString | Kind::Error)),
            Rule::StringLiteral => Some(matches!(k, Kind::String | Kind::Error)),
            _ => None,
        };
        match self.0.get(i) {
            Some(t) => want(&t.kind),
            None => want(&Kind::Terminal).map(|_| false),
        }
    }
    fn special(&self, _: usize, _: Special) -> Option<usize> {
        None
    }
    fn is_keyword(&self, _: usize, _: usize) -> bool {
        false
    }
    fn is_error(&self, i: usize) -> bool {
        self.0.get(i).is_some_and(|t| t.kind == Kind::Error)
    }
}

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
    let toks = lex(&src).tokens;
    let has_proc = toks
        .iter()
        .any(|t| t.kind == Kind::Terminal && (t.text == KW_PROCEDURE || t.text == HASH));
    let start = if has_proc {
        Rule::Program
    } else {
        Rule::ModuleHeader
    };
    let tree = engine::run_recovering(&Tokens(&toks), start, &RECOVERY)
        .tree
        .ok_or_else(|| fail(Exit::Internal, format!("{label}: could not build CST")))?;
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
                raw: raw_imp,
                target,
            })
        })
        .collect();
    let (consts, structs, arrays, globals) = extract_decls(&tree, &toks, &lines, &raw_lines);
    let enums = extract_enums(&tree, &toks, &lines, &raw_lines);
    let procs = kids(&tree, Rule::Procedure)
        .into_iter()
        .map(|p| extract_proc(p, &toks, &lines, &raw_lines, &contracted, &costed, params))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ModuleDoc {
        path: rel.to_string(),
        title: rel.strip_suffix(".rc").unwrap_or(rel).to_string(),
        doc,
        edition,
        imports,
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
                            let (name, ty) = decl_name_ty(toks, c)?;
                            Some(FieldDoc {
                                name,
                                ty,
                                secret: kid(c, Rule::SecretQualifier).is_some(),
                            })
                        })
                        .collect();
                    structs.push(StructDoc {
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
                        elem_ty: scalar_name(toks, child),
                        len: tok_text(toks, sz),
                        secret,
                        doc,
                        line,
                    });
                }
            }
            Rule::StructDeclaration | Rule::EnumDeclaration | Rule::VariableDeclaration => {
                if let Some((name, ty)) = decl_name_ty(toks, child) {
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

fn extract_proc(
    p: &Cst,
    toks: &[Token],
    lines: &Lines<'_>,
    raw_lines: &[&str],
    contracted: &Contracted,
    costed: &Costed,
    params: &Params,
) -> Result<ProcDoc, Exit> {
    let name = kid(p, Rule::Identifier)
        .map(|n| tok_text(toks, n))
        .unwrap_or_default();
    let full_sp = cst_span(toks, p);
    let kw_tok = kids(p, Rule::Attribute).last().map_or(p.start, |a| a.end);
    let kw_byte = toks.get(kw_tok).map_or(full_sp.start, |t| t.span.start);
    let doc = leading_doc(lines, raw_lines, full_sp.start)
        .or_else(|| leading_doc(lines, raw_lines, kw_byte));
    let line = lines.pos(kw_byte).line;
    let param_docs: Vec<ParamDoc> = kids(p, Rule::ParameterList)
        .into_iter()
        .flat_map(|pl| kids(pl, Rule::Parameter))
        .filter_map(|param| read_param(toks, param))
        .collect();
    let signature = if param_docs.is_empty() {
        format!("procedure {name}")
    } else {
        let list: Vec<&str> = param_docs.iter().map(|pd| pd.sig.as_str()).collect();
        format!("procedure {name}({})", list.join(", "))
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
    let budgets = contracted
        .budgets
        .iter()
        .find(|b| b.proc.text == name)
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
    let cost = proc_cost(&name, contracted, costed, params)?;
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

fn read_param(toks: &[Token], n: &Cst) -> Option<ParamDoc> {
    let child = n.kids.first()?;
    let secret = kid(child, Rule::SecretQualifier).is_some();
    let (name, ty) = decl_name_ty(toks, child)?;
    let prefix = if secret { "secret " } else { "" };
    let sig = match child.rule {
        Rule::ArrayDeclaration => {
            let sz = tok_text(toks, kid(child, Rule::ConstWord)?);
            match raw_scalar(toks, child) {
                Some(t) => format!("{prefix}array {t} {name}[{sz}]"),
                None => format!("{prefix}array {name}[{sz}]"),
            }
        }
        _ => format!("{prefix}{ty} {name}"),
    };
    Some(ParamDoc {
        name,
        ty,
        secret,
        sig,
    })
}

fn decl_name_ty(toks: &[Token], child: &Cst) -> Option<(String, String)> {
    match child.rule {
        Rule::ArrayDeclaration => {
            let n = tok_text(toks, kid(child, Rule::Identifier)?);
            let sz = tok_text(toks, kid(child, Rule::ConstWord)?);
            let ty = match raw_scalar(toks, child) {
                Some(t) => format!("array {t}[{sz}]"),
                None => format!("array[{sz}]"),
            };
            Some((n, ty))
        }
        Rule::StructDeclaration | Rule::EnumDeclaration => {
            let ids = kids(child, Rule::Identifier);
            let [ty, n] = ids.as_slice() else {
                return None;
            };
            let kind = if child.rule == Rule::EnumDeclaration {
                "enum"
            } else {
                "struct"
            };
            Some((tok_text(toks, n), format!("{kind} {}", tok_text(toks, ty))))
        }
        Rule::VariableDeclaration => {
            let n = tok_text(toks, kid(child, Rule::Identifier)?);
            Some((n, scalar_name(toks, child)))
        }
        _ => None,
    }
}

fn raw_scalar(toks: &[Token], n: &Cst) -> Option<String> {
    kid(n, Rule::ScalarType).map(|s| tok_text(toks, s))
}

fn scalar_name(toks: &[Token], n: &Cst) -> String {
    raw_scalar(toks, n).unwrap_or_else(|| "word".into())
}

fn header_kids(n: &Cst, r: Rule) -> Vec<&Cst> {
    if n.rule == Rule::ModuleHeader {
        return kids(n, r);
    }
    kids(n, Rule::ModuleHeader)
        .into_iter()
        .flat_map(|h| kids(h, r))
        .collect()
}

fn kid(n: &Cst, r: Rule) -> Option<&Cst> {
    n.kids.iter().find(|k| k.rule == r)
}

fn kids(n: &Cst, r: Rule) -> Vec<&Cst> {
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

fn tok_text(toks: &[Token], n: &Cst) -> String {
    toks.get(n.start)
        .map(|t| t.text.clone())
        .unwrap_or_default()
}

fn strip_quotes(s: &str) -> Option<String> {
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

fn leading_doc(lines: &Lines<'_>, raw_lines: &[&str], byte_start: usize) -> Option<String> {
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

#![doc = "The `--zero-burn` scan of `recant test`, `recant check` and `recant harness`: each burn or unburn of a checked (or `--opt`) R-MIR module, and of each unlowered procedure of its source (parameterized, generic, `impl` or library)."]

use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use recant_mir::interp::Site;
use recant_mir::ir::{FlagOp, Instr, Module};
use recant_mir::lower::SourceMap;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;
use std::collections::{HashMap, HashSet};

/// One burn or unburn: its procedure as the source names it, and where.
pub(crate) struct SiteInfo {
    pub(crate) proc_display: String,
    pub(crate) span: Option<Span>,
}

/// Every burn and unburn of a module and its source.
#[derive(Default)]
pub(crate) struct Report {
    pub(crate) burns: usize,
    /// Each burning procedure once, as `` `name` ``, in scan order.
    pub(crate) names: Vec<String>,
    pub(crate) sites: Vec<SiteInfo>,
}

impl Report {
    fn push(&mut self, proc: &str, span: Option<Span>) {
        self.burns += 1;
        let formatted = format!("`{proc}`");
        if !self.names.contains(&formatted) {
            self.names.push(formatted);
        }
        self.sites.push(SiteInfo {
            proc_display: proc.to_owned(),
            span,
        });
    }
}

/// How the unlowered source procedure relates to its lowered names.
enum Shape {
    /// Lowered under exactly this name (`S::step`, or `S__const_4::step`
    /// for a method of `impl S<4>`).
    Plain(String),
    /// A const-generic or type-generic template: lowered under names matching
    /// `prefix` (with `__const_` or `__gen_`), then optional `method`.
    Template {
        prefix: String,
        method: Option<String>,
        generic: bool,
    },
    /// A trait implementation or trait default method lowered under `__trait_*__<method>`.
    TraitMethod { method: String },
}

struct Scan<'a> {
    report: Report,
    lowered: HashSet<&'a str>,
    lowered_burning: HashSet<&'a str>,
}

impl Scan<'_> {
    fn covered(&self, shape: &Shape) -> bool {
        match shape {
            Shape::Plain(name) => self.lowered.contains(name.as_str()),
            Shape::Template {
                prefix,
                method,
                generic,
            } => self.lowered_burning.iter().any(|o| {
                let Some(rest) = o
                    .strip_prefix(&format!("{prefix}__const_"))
                    .or_else(|| o.strip_prefix(&format!("{prefix}__gen_")))
                else {
                    return false;
                };
                method.as_ref().is_none_or(|m| {
                    rest.contains(&format!("::{m}__const_"))
                        || rest.contains(&format!("::{m}__gen_"))
                        || (!generic && rest.ends_with(&format!("::{m}")))
                })
            }),
            Shape::TraitMethod { method } => self.lowered_burning.iter().any(|o| {
                o.contains("__trait_")
                    && (o.ends_with(&format!("__{method}"))
                        || o.contains(&format!("__{method}__gen_"))
                        || o.contains(&format!("__{method}__const_")))
            }),
        }
    }
}

/// The source name of the lowered procedure `name`: each `::` segment
/// without its const-generic, type-generic, or trait-method suffix.
pub(crate) fn display(name: &str) -> String {
    if let Some((head, tail)) = name.split_once("__trait_")
        && let Some((_, method)) = tail.rsplit_once("__")
    {
        let clean_method = method
            .split_once("__gen_")
            .or_else(|| method.split_once("__const_"))
            .map_or(method, |(m, _)| m);
        let owner = head
            .strip_prefix("n_")
            .and_then(|s| s.split_once('_').map(|(_, rest)| rest))
            .or_else(|| head.strip_prefix("s_"))
            .unwrap_or(head);
        return format!("{owner}::{clean_method}");
    }
    let strip = |seg: &str| {
        if let Some(i) = seg.find("__const_")
            && seg[i + "__const_".len()..]
                .bytes()
                .all(|b| b.is_ascii_digit() || b == b'_')
        {
            return seg[..i].to_owned();
        }
        if let Some(i) = seg.find("__gen_") {
            return seg[..i].to_owned();
        }
        seg.to_owned()
    };
    name.split("::").map(strip).collect::<Vec<_>>().join("::")
}

/// Each burn and unburn in `main` and the procedures of `target`, at its
/// statement when `map` is given, then each `burn` of a procedure of `src`
/// that `target` does not hold.
pub(crate) fn scan(
    target: &Module,
    map: Option<&SourceMap>,
    src: &str,
    origins: &HashMap<String, String>,
) -> Report {
    let mut scan = Scan {
        report: Report::default(),
        lowered: HashSet::new(),
        lowered_burning: HashSet::new(),
    };
    for (index, proc) in std::iter::once(&target.main)
        .chain(&target.procs)
        .enumerate()
    {
        let origin = (origins.get(&proc.name).map(String::as_str)).unwrap_or(&proc.name);
        scan.lowered.insert(origin);
        let shown = display(origin);
        for (b, block) in proc.blocks.iter().enumerate() {
            for (k, instr) in block.body.iter().enumerate() {
                if let Instr::Flag {
                    op: FlagOp::Burn | FlagOp::Unburn,
                    ..
                } = instr
                {
                    let span = map
                        .and_then(|m| m.at(index.checked_sub(1), Site::Instr(b, k)))
                        .map(|s| s.span);
                    scan.report.push(&shown, span);
                    scan.lowered_burning.insert(origin);
                }
            }
        }
    }
    if src.contains("burn")
        && let Ok((tokens, tree)) = recant_syntax::parse::concrete(src)
    {
        unlowered(&tree, &tokens, &mut scan);
    }
    scan.report
}

fn node_text(node: &Cst, tokens: &[Token]) -> String {
    (tokens[node.start..node.end].iter())
        .map(|t| t.text.as_str())
        .collect()
}

fn first_name(node: &Cst, tokens: &[Token]) -> Option<String> {
    (node.kids.iter())
        .find(|k| matches!(k.rule, Rule::QualifiedName | Rule::Identifier))
        .map(|k| node_text(k, tokens))
}

fn has(node: &Cst, rule: Rule) -> bool {
    node.kids.iter().any(|k| k.rule == rule)
}

fn burn_spans(node: &Cst, tokens: &[Token], out: &mut Vec<Span>) {
    if node.rule == Rule::BurnStatement {
        if node.end > node.start {
            out.push(tokens[node.start].span.to(tokens[node.end - 1].span));
        }
        return;
    }
    for k in &node.kids {
        burn_spans(k, tokens, out);
    }
}

/// The literal const arguments of `impl S<4, 2>` as the lowered key
/// (`S__const_4_2`), or `None` when one is not a literal.
fn concrete_key(owner: &str, args: &Cst, tokens: &[Token]) -> Option<String> {
    let words: Option<Vec<String>> = (args.kids.iter())
        .filter(|k| k.rule == Rule::ConstWord)
        .map(|w| literal(&node_text(w, tokens)).map(|v| v.to_string()))
        .collect();
    let words = words.filter(|w| !w.is_empty())?;
    Some(format!("{owner}__const_{}", words.join("_")))
}

fn literal(text: &str) -> Option<u32> {
    let t = text.replace('_', "");
    match t.get(..2) {
        Some("0x" | "0X") => u32::from_str_radix(&t[2..], 16).ok(),
        Some("0b" | "0B") => u32::from_str_radix(&t[2..], 2).ok(),
        _ => t.parse().ok(),
    }
}

/// The type of an `impl` or `trait` block: plain (`impl S`), concrete (`impl S<4>`),
/// generic template (`impl<const N: u32> S<N>` / `impl<T> Pair<T>`), or trait impl/def.
enum Owner {
    Plain(String),
    Concrete(String),
    Template(String),
    Trait(String),
}

fn shape(owner: Option<&Owner>, name: &str, generic: bool) -> Shape {
    let fn_template = |prefix: String| Shape::Template {
        prefix,
        method: None,
        generic,
    };
    match (owner, generic) {
        (None, false) => Shape::Plain(name.to_owned()),
        (None, true) => fn_template(name.to_owned()),
        (Some(Owner::Plain(ty)), false) => Shape::Plain(format!("{ty}::{name}")),
        (Some(Owner::Plain(ty)), true) => fn_template(format!("{ty}::{name}")),
        (Some(Owner::Concrete(key)), false) => Shape::Plain(format!("{key}::{name}")),
        (Some(Owner::Concrete(key)), true) => fn_template(format!("{key}::{name}")),
        (Some(Owner::Template(ty)), _) => Shape::Template {
            prefix: ty.clone(),
            method: Some(name.to_owned()),
            generic,
        },
        (Some(Owner::Trait(_)), _) => Shape::TraitMethod {
            method: name.to_owned(),
        },
    }
}

fn visit(proc: &Cst, tokens: &[Token], owner: Option<&Owner>, scan: &mut Scan<'_>) {
    let Some(name) = first_name(proc, tokens) else {
        return;
    };
    if scan.covered(&shape(owner, &name, has(proc, Rule::ConstParameters))) {
        return;
    }
    let mut spans = Vec::new();
    burn_spans(proc, tokens, &mut spans);
    let label = match owner {
        Some(Owner::Plain(ty) | Owner::Concrete(ty) | Owner::Template(ty) | Owner::Trait(ty)) => {
            format!("{}::{name}", display(ty))
        }
        None => name,
    };
    for span in spans {
        scan.report.push(&label, Some(span));
    }
}

fn impl_owner(node: &Cst, tokens: &[Token]) -> Option<Owner> {
    if has(node, Rule::ImplTraitHeader) {
        let ty = node
            .kids
            .iter()
            .find(|k| k.rule == Rule::ModernType)
            .map(|ty| node_text(ty, tokens))
            .or_else(|| first_name(node, tokens))?;
        return Some(Owner::Trait(ty));
    }
    let ty = first_name(node, tokens)?;
    let args = node
        .kids
        .iter()
        .find(|k| k.rule == Rule::TypeConstArguments);
    Some(match (has(node, Rule::ConstParameters), args) {
        (true, _) => Owner::Template(ty),
        (false, Some(a)) => match concrete_key(&ty, a, tokens) {
            Some(key) => Owner::Concrete(key),
            None => Owner::Template(ty),
        },
        (false, None) => Owner::Plain(ty),
    })
}

fn visit_trait(node: &Cst, tokens: &[Token], scan: &mut Scan<'_>) {
    let Some(tr_name) = first_name(node, tokens) else {
        return;
    };
    let owner = Owner::Trait(tr_name);
    for item in &node.kids {
        if item.rule == Rule::TraitMethodItem {
            visit(item, tokens, Some(&owner), scan);
        }
    }
}

fn unlowered(tree: &Cst, tokens: &[Token], scan: &mut Scan<'_>) {
    for node in &tree.kids {
        match node.rule {
            Rule::ModuleHeader => {
                for decl in &node.kids {
                    for inner in &decl.kids {
                        if inner.rule == Rule::TraitDefinition {
                            visit_trait(inner, tokens, scan);
                        }
                    }
                }
            }
            Rule::TraitDefinition => visit_trait(node, tokens, scan),
            Rule::Procedure => visit(node, tokens, None, scan),
            Rule::ImplBlock => {
                let owner = impl_owner(node, tokens);
                for item in &node.kids {
                    let procs = match item.rule {
                        Rule::Procedure => std::slice::from_ref(item),
                        Rule::ImplItem => item.kids.as_slice(),
                        _ => &[],
                    };
                    for p in procs.iter().filter(|p| p.rule == Rule::Procedure) {
                        visit(p, tokens, owner.as_ref(), scan);
                    }
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn diagnostics(
    src: &str,
    effective: &str,
    module: &Module,
    map: &SourceMap,
    origins: &HashMap<String, String>,
) -> Vec<Diagnostic> {
    let report = scan(module, Some(map), effective, origins);
    let mut ds: Vec<Diagnostic> = Vec::new();
    for site in report.sites {
        let span = (site.span)
            .filter(|s| s.end <= src.len())
            .unwrap_or(Span::point(0));
        let d = Diagnostic {
            code: Code::OverBudget,
            span,
            message: format!(
                "`{}` contains a burn/unburn instruction (--zero-burn)",
                site.proc_display
            ),
            expected: Vec::new(),
        };
        if !ds.contains(&d) {
            ds.push(d);
        }
    }
    ds
}

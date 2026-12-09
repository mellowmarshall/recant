#![doc = "`recant test --zero-burn`: refuse a file whose checked (or `--opt`) R-MIR or unlowered procedures burn or unburn."]

use crate::args_test::{TestCmd, TestFormat};
use crate::sarif::{self, SarifResult};
use recant_ast::span::Lines;
use recant_mir::interp::Site;
use recant_mir::ir::{FlagOp, Instr, Module};
use recant_mir::lower::SourceMap;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;
use std::collections::{HashMap, HashSet};

/// The places a `--zero-burn` failure of the file at `path` goes.
pub(super) struct Sink<'a> {
    pub(super) path: &'a str,
    pub(super) errors: &'a mut Vec<String>,
    pub(super) sarif: &'a mut Vec<SarifResult>,
}

struct Scan<'a> {
    burns: usize,
    names: Vec<String>,
    first_line: Option<u32>,
    lowered: HashSet<&'a str>,
    lowered_burning: HashSet<&'a str>,
}

impl<'a> Scan<'a> {
    fn new() -> Self {
        Self {
            burns: 0,
            names: Vec::new(),
            first_line: None,
            lowered: HashSet::new(),
            lowered_burning: HashSet::new(),
        }
    }

    fn push_name(&mut self, name: &str) {
        let formatted = format!("`{name}`");
        if !self.names.contains(&formatted) {
            self.names.push(formatted);
        }
    }

    fn covered(&self, owner: Option<&str>, name: &str, specialized: bool) -> bool {
        match (owner, specialized) {
            (None, false) => self.lowered.contains(name),
            (None, true) => {
                let prefix = format!("{name}__const_");
                self.lowered_burning.iter().any(|o| o.starts_with(&prefix))
            }
            (Some(ty), false) => {
                let full = format!("{ty}::{name}");
                self.lowered.contains(full.as_str())
            }
            (Some(ty), true) => {
                let exact_generic = format!("{ty}::{name}__const_");
                let ty_prefix = format!("{ty}__const_");
                let suffix = format!("::{name}");
                let generic_method = format!("::{name}__const_");
                self.lowered_burning.iter().any(|o| {
                    o.starts_with(&exact_generic)
                        || (o.starts_with(&ty_prefix)
                            && (o.ends_with(&suffix) || o.contains(&generic_method)))
                })
            }
        }
    }

    fn visit_proc(
        &mut self,
        proc: &Cst,
        tokens: &[Token],
        lines: &Lines,
        owner: Option<&str>,
        impl_specialized: bool,
    ) {
        let Some(name) = first_name(proc, tokens) else {
            return;
        };
        let fn_generic = proc.kids.iter().any(|k| k.rule == Rule::ConstParameters);
        if self.covered(owner, &name, impl_specialized || fn_generic) {
            return;
        }
        let mut first_offset = None;
        let count = count_cst_burns(proc, tokens, &mut first_offset);
        if count > 0 {
            self.burns += count;
            let label = match owner {
                Some(ty) => format!("{ty}::{name}"),
                None => name,
            };
            self.push_name(&label);
            if self.first_line.is_none()
                && let Some(offset) = first_offset
            {
                self.first_line = Some(lines.pos(offset).line);
            }
        }
    }
}

/// Record a `--zero-burn` failure in `out` when `target` has a burn or an
/// unburn in `main` or any lowered procedure, or when an unlowered procedure
/// in `src` (parameterized, generic, `impl` or library) contains `burn`.
pub(super) fn check(
    c: &TestCmd,
    out: Sink<'_>,
    target: &Module,
    map: Option<&SourceMap>,
    src: &str,
    origins: &HashMap<String, String>,
) {
    let mut scan = Scan::new();
    let lines = Lines::new(src);
    for (index, proc) in std::iter::once(&target.main)
        .chain(&target.procs)
        .enumerate()
    {
        let origin = origins
            .get(&proc.name)
            .map(String::as_str)
            .unwrap_or(&proc.name);
        scan.lowered.insert(origin);
        let before = scan.burns;
        for (b, block) in proc.blocks.iter().enumerate() {
            for (k, instr) in block.body.iter().enumerate() {
                if matches!(
                    instr,
                    Instr::Flag {
                        op: FlagOp::Burn | FlagOp::Unburn,
                        ..
                    }
                ) {
                    scan.burns += 1;
                    if scan.first_line.is_none()
                        && let Some(site) =
                            map.and_then(|m| m.at(index.checked_sub(1), Site::Instr(b, k)))
                    {
                        scan.first_line = Some(lines.pos(site.span.start).line);
                    }
                }
            }
        }
        if scan.burns > before {
            scan.lowered_burning.insert(origin);
            scan.push_name(origin);
        }
    }
    if let Ok((tokens, tree)) = recant_syntax::parse::concrete(src) {
        scan_unlowered(&tree, &tokens, &lines, &mut scan);
    }
    if scan.burns == 0 {
        return;
    }
    let message = format!(
        "--zero-burn failed: {} burn/unburn instruction(s) in {}",
        scan.burns,
        scan.names.join(", ")
    );
    if c.format == TestFormat::Sarif {
        out.sarif.push(sarif::test_failure(
            Some(out.path),
            scan.first_line,
            None,
            message.clone(),
        ));
    }
    out.errors.push(message);
}

fn node_text(node: &Cst, tokens: &[Token]) -> String {
    tokens[node.start..node.end]
        .iter()
        .map(|t| t.text.as_str())
        .collect()
}

fn first_name(node: &Cst, tokens: &[Token]) -> Option<String> {
    node.kids
        .iter()
        .find(|k| matches!(k.rule, Rule::QualifiedName | Rule::Identifier))
        .map(|k| node_text(k, tokens))
}

fn count_cst_burns(node: &Cst, tokens: &[Token], first: &mut Option<usize>) -> usize {
    if node.rule == Rule::BurnStatement {
        if let Some(tok) = tokens.get(node.start) {
            first.get_or_insert(tok.span.start);
        }
        return 1;
    }
    node.kids
        .iter()
        .map(|k| count_cst_burns(k, tokens, first))
        .sum()
}

fn scan_unlowered(tree: &Cst, tokens: &[Token], lines: &Lines, scan: &mut Scan<'_>) {
    for node in &tree.kids {
        match node.rule {
            Rule::Procedure => scan.visit_proc(node, tokens, lines, None, false),
            Rule::ImplBlock => {
                let owner = first_name(node, tokens);
                let impl_specialized = node
                    .kids
                    .iter()
                    .any(|k| matches!(k.rule, Rule::ConstParameters | Rule::TypeConstArguments));
                for item in &node.kids {
                    match item.rule {
                        Rule::Procedure => {
                            scan.visit_proc(item, tokens, lines, owner.as_deref(), impl_specialized)
                        }
                        Rule::ImplItem => {
                            for sub in &item.kids {
                                if sub.rule == Rule::Procedure {
                                    scan.visit_proc(
                                        sub,
                                        tokens,
                                        lines,
                                        owner.as_deref(),
                                        impl_specialized,
                                    );
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

use super::{Edit, Finding, Rule, sarif};
use crate::inc_store_json::CachedLintItem;
use crate::sarif::OutputFormat;
use recant_ast::span::{Lines, Pos, Span};
use recant_syntax::render::string;
use std::fmt::Write;

pub(super) struct Item {
    pub(super) file: String,
    pub(super) start: Pos,
    pub(super) end: Pos,
    pub(super) finding: Finding,
    pub(super) fixed: bool,
}

#[derive(Default)]
pub(super) struct Report {
    items: Vec<Item>,
    fixed: usize,
}

impl Report {
    pub(super) fn push(&mut self, file: &str, src: &str, finding: Finding, fixed: bool) {
        let lines = Lines::new(src);
        self.fixed += usize::from(fixed);
        self.items.push(Item {
            file: file.to_owned(),
            start: lines.pos(finding.span.start),
            end: lines.pos(finding.span.end),
            finding,
            fixed,
        });
    }

    pub(super) fn len(&self) -> usize {
        self.items.len()
    }

    pub(super) fn snapshot_from(&self, start: usize) -> Vec<CachedLintItem> {
        self.items[start..]
            .iter()
            .map(|item| CachedLintItem {
                file: item.file.clone(),
                line: item.start.line,
                col: item.start.col,
                end_line: item.end.line,
                end_col: item.end.col,
                code: item.finding.rule.fields().0.to_owned(),
                message: item.finding.message.clone(),
                suggestion: item.finding.suggestion.clone(),
                fixable: item.finding.edit.is_some(),
            })
            .collect()
    }

    pub(super) fn push_cached(&mut self, items: Vec<CachedLintItem>) -> bool {
        let mut parsed = Vec::with_capacity(items.len());
        for item in items {
            let Some(rule) = Rule::parse(&item.code) else {
                return false;
            };
            let edit = item.fixable.then(|| Edit {
                span: Span::default(),
                replacement: String::new(),
            });
            parsed.push(Item {
                file: item.file,
                start: Pos {
                    line: item.line,
                    col: item.col,
                },
                end: Pos {
                    line: item.end_line,
                    col: item.end_col,
                },
                finding: Finding {
                    rule,
                    span: Span::default(),
                    message: item.message,
                    suggestion: item.suggestion,
                    edit,
                },
                fixed: false,
            });
        }
        self.items.extend(parsed);
        true
    }

    pub(super) fn fixed_count(&self) -> usize {
        self.fixed
    }

    pub(super) fn remaining(&self) -> usize {
        self.items.len() - self.fixed
    }

    pub(super) fn items_split(mut self, mark_fixed: bool) -> (Vec<String>, Vec<String>, String) {
        self.sort();
        let mut fixed_items = Vec::new();
        let mut unfixed_items = Vec::new();
        let mut unfixed = String::new();
        for item in &self.items {
            let mut buf = String::new();
            item.json_with_fixed(&mut buf, item.fixed && mark_fixed);
            if item.fixed {
                fixed_items.push(buf);
            } else {
                unfixed_items.push(buf);
                item.human(&mut unfixed);
            }
        }
        (fixed_items, unfixed_items, unfixed)
    }

    fn sort(&mut self) {
        self.items.sort_by(|a, b| {
            (&a.file, a.start, a.end, a.finding.rule).cmp(&(
                &b.file,
                b.start,
                b.end,
                b.finding.rule,
            ))
        });
    }

    pub(super) fn session(mut self) -> (String, String) {
        self.sort();
        let mut human = String::new();
        let mut json = String::from("[");
        for (i, item) in self.items.iter().enumerate() {
            let (code, name, _) = item.finding.rule.fields();
            let _ = writeln!(human, "{code} {name}: {}", item.finding.message);
            if i > 0 {
                json.push(',');
            }
            item.json(&mut json);
        }
        json.push(']');
        (human, json)
    }

    pub(super) fn unfixed_human(mut self) -> String {
        self.sort();
        let mut out = String::new();
        for item in self.items.iter().filter(|item| !item.fixed) {
            item.human(&mut out);
        }
        out
    }

    pub(super) fn output(mut self, files: usize, ok: bool, format: OutputFormat) -> String {
        self.sort();
        if format == OutputFormat::Sarif {
            return sarif::render(&self.items);
        }
        let mut out = String::new();
        if format == OutputFormat::Json {
            let _ = write!(out, "{{\"ok\":{ok},\"files\":{files},\"lints\":[");
            for (i, item) in self.items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                item.json(&mut out);
            }
            let _ = writeln!(out, "],\"fixed_count\":{}}}", self.fixed);
        } else {
            for item in &self.items {
                item.human(&mut out);
            }
            let _ = writeln!(
                out,
                "{files} files, {} unfixed lints, {} fixed",
                self.remaining(),
                self.fixed
            );
        }
        out
    }
}

impl Item {
    fn human(&self, out: &mut String) {
        let (code, name, law) = self.finding.rule.fields();
        let status = if self.fixed {
            "fixed"
        } else if self.finding.edit.is_some() {
            "fixable"
        } else {
            "advisory"
        };
        let _ = writeln!(
            out,
            "{}:{}: {code} {name} [{law}] ({status}): {}. {}",
            self.file, self.start, self.finding.message, self.finding.suggestion
        );
    }

    fn json(&self, out: &mut String) {
        self.json_with_fixed(out, self.fixed);
    }

    fn json_with_fixed(&self, out: &mut String, fixed: bool) {
        let (code, name, law) = self.finding.rule.fields();
        let _ = write!(
            out,
            "{{\"file\":{},\"line\":{},\"col\":{},\"end_line\":{},\"end_col\":{},\"code\":{},\"name\":{},\"law\":{},\"severity\":\"warning\",\"message\":{},\"fixable\":{},\"fixed\":{},\"suggestion\":{}}}",
            string(&self.file),
            self.start.line,
            self.start.col,
            self.end.line,
            self.end.col,
            string(code),
            string(name),
            string(law),
            string(&self.finding.message),
            self.finding.edit.is_some(),
            fixed,
            string(&self.finding.suggestion),
        );
    }
}

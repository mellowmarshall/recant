use super::{Finding, sarif};
use crate::sarif::OutputFormat;
use recant_ast::span::{Lines, Pos};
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

    pub(super) fn remaining(&self) -> usize {
        self.items.len() - self.fixed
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
            self.fixed,
            string(&self.finding.suggestion),
        );
    }
}

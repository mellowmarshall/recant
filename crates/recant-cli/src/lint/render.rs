use super::{Finding, Rule};
use recant_ast::span::{Lines, Pos};
use recant_syntax::render::string;
use std::fmt::Write;

impl Rule {
    fn fields(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::ManualUncompute => ("LINT-001", "manual-uncompute", "L6"),
            Self::AvoidableBurn => ("LINT-002", "avoidable-burn", "L2/L4"),
            Self::IdlePark => ("LINT-003", "idle-park", "L7"),
            Self::RedundantFi => ("LINT-004", "redundant-fi", "L1"),
            Self::RedundantSkip => ("LINT-005", "redundant-skip", "L1"),
            Self::IdentityCast => ("LINT-006", "identity-cast", "L1"),
        }
    }
}

struct Item {
    file: String,
    start: Pos,
    end: Pos,
    finding: Finding,
    fixed: bool,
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

    pub(super) fn output(mut self, files: usize, ok: bool, json: bool) -> String {
        self.items.sort_by(|a, b| {
            (&a.file, a.start, a.end, a.finding.rule).cmp(&(
                &b.file,
                b.start,
                b.end,
                b.finding.rule,
            ))
        });
        let mut out = String::new();
        if json {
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

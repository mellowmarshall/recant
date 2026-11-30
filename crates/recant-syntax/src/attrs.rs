//! Procedure attributes (#52, #1015; spec/lang/README.md, Attributes):
//! `#[deny(thermodynamic_loss)]` before a procedure's `procedure`. The
//! reader knows this one attribute; any other is `R-SYN-001`, with the
//! one it knows. An attribute is read and then erased, as a contract is
//! ([`crate::contracts`]): the program [`crate::parse`] gives has no trace
//! of it, and [`crate::contracts::Contracted::denied`] names the
//! procedures under it. recant-cli's `analyze_deny` enforces it
//! (`R-NRG-004`).

use crate::ast::Name;
use crate::diag::{Code, Diagnostic};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use crate::span::Span;

/// The attribute's kind.
pub const DENY: &str = "deny";

/// The one lint it takes.
pub const THERMODYNAMIC_LOSS: &str = "thermodynamic_loss";

/// The attribute as it is written.
pub const DENY_LOSS: &str = "#[deny(thermodynamic_loss)]";

impl Reader<'_> {
    /// Read the attributes of procedure `p`, named `name`: record `name`
    /// under `#[deny(thermodynamic_loss)]`, and report every other
    /// attribute into `errors`.
    pub(crate) fn attributes(
        &self,
        p: &Cst,
        name: &Name,
        errors: &mut Vec<Diagnostic>,
    ) -> Result<(), Diagnostic> {
        for a in kids(p, Rule::Attribute) {
            let (kind, lint) = match &kids(a, Rule::Identifier)[..] {
                [k, l] => (self.name(k)?, self.name(l)?),
                _ => return Err(self.odd(a)),
            };
            if kind.text == DENY && lint.text == THERMODYNAMIC_LOSS {
                let mut found = self.contracts.borrow_mut();
                if !found.denied.iter().any(|d| d.text == name.text) {
                    found.denied.push(name.clone());
                }
                continue;
            }
            let message = format!(
                "unknown attribute `#[{}({})]`: Recant reads one attribute, `{DENY_LOSS}`",
                kind.text, lint.text
            );
            let mut d = Diagnostic::new(Code::Syntax, self.span(a), message);
            d.expected = vec![DENY_LOSS.to_string()];
            errors.push(d);
        }
        Ok(())
    }

    /// The span of procedure `p` from its `procedure` to the end of its
    /// body: its attributes are not part of it.
    pub(crate) fn proc_span(&self, p: &Cst) -> Span {
        let start = kids(p, Rule::Attribute).last().map_or(p.start, |a| a.end);
        match (self.toks.get(start), self.toks.get(p.end.wrapping_sub(1))) {
            (Some(a), Some(b)) if p.end > start => a.span.to(b.span),
            _ => self.span(p),
        }
    }
}

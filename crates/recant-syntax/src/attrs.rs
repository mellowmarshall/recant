//! Procedure attributes (#52, #1015, #1104; spec/lang/README.md,
//! Attributes), before a procedure's `procedure`. The reader knows two:
//!
//! - `#[deny(thermodynamic_loss)]`: [`crate::contracts::Contracted::denied`]
//!   names the procedures under it; recant-cli's `analyze_deny` enforces it
//!   (`R-NRG-004`).
//! - `#[budget(CLASS <= N, ...)]`: a limit on some of the procedure's
//!   static worst-case event counts, each CLASS one of [`BUDGET_CLASSES`]
//!   (recant_mir::cost::CLASSES, in its order) and each N a `const word`
//!   (a number or a declared `const`, else `R-WF-017`). The limits of every
//!   `#[budget(...)]` on one procedure add up, in source order, on
//!   [`crate::contracts::Contracted::budgets`]; recant-cli's
//!   `source_budget` enforces them (`R-NRG-002`, `R-NRG-003`).
//!
//! Any other attribute is `R-SYN-001`, naming both. An attribute is read
//! and then erased, as a contract is ([`crate::contracts`]): the program
//! [`crate::parse`] gives has no trace of it.

use crate::ast::Name;
use crate::diag::{Code, Diagnostic};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use crate::span::Span;
use crate::structs::ConstWord;

/// The deny attribute's kind.
pub const DENY: &str = "deny";

/// The one lint it takes.
pub const THERMODYNAMIC_LOSS: &str = "thermodynamic_loss";

/// The deny attribute as it is written.
pub const DENY_LOSS: &str = "#[deny(thermodynamic_loss)]";

/// The budget attribute's kind.
pub const BUDGET: &str = "budget";

/// The budget attribute's form.
pub const BUDGET_FORM: &str = "#[budget(CLASS <= N, ...)]";

/// The classes a budget limits: recant_mir::cost::CLASSES, in its order
/// (recant-cli pins the two equal).
pub const BUDGET_CLASSES: [&str; 6] = [
    "data",
    "erased_bits",
    "fanouts",
    "parks",
    "memory",
    "control",
];

/// One `CLASS <= N` of a `#[budget(...)]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BudgetLimit {
    /// The class, one of [`BUDGET_CLASSES`].
    pub class: String,
    /// N, resolved.
    pub limit: u64,
    /// `CLASS <= N` in the source (an imported procedure's: its `import`).
    pub span: Span,
}

/// The budget of one procedure: the limits of its `#[budget(...)]`
/// attributes, in source order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcBudget {
    /// The procedure, at its name.
    pub proc: Name,
    /// Its limits.
    pub limits: Vec<BudgetLimit>,
}

/// Add `b` to `list`: its limits after those of the same procedure.
pub(crate) fn add_budget(list: &mut Vec<ProcBudget>, b: ProcBudget) {
    match list.iter_mut().find(|x| x.proc.text == b.proc.text) {
        Some(x) => x.limits.extend(b.limits),
        None => list.push(b),
    }
}

impl Reader<'_> {
    /// Read the attributes of procedure `p`, named `name`: record `name`
    /// under `#[deny(thermodynamic_loss)]` and its `#[budget(...)]`
    /// limits, and report every other attribute into `errors`.
    pub(crate) fn attributes(
        &self,
        p: &Cst,
        name: &Name,
        errors: &mut Vec<Diagnostic>,
    ) -> Result<(), Diagnostic> {
        let mut limits = Vec::new();
        for a in kids(p, Rule::Attribute) {
            let (kind, args) = match (
                &kids(a, Rule::Identifier)[..],
                &kids(a, Rule::AttributeArgs)[..],
            ) {
                ([k], [args]) => (self.name(k)?, *args),
                _ => return Err(self.odd(a)),
            };
            let lint = match &kids(args, Rule::Identifier)[..] {
                [l] => Some(self.name(l)?),
                _ => None,
            };
            let bounds = kids(args, Rule::BudgetLimit);
            match (kind.text.as_str(), &lint) {
                (DENY, Some(l)) if l.text == THERMODYNAMIC_LOSS => {
                    let mut found = self.contracts.borrow_mut();
                    if !found.denied.iter().any(|d| d.text == name.text) {
                        found.denied.push(name.clone());
                    }
                }
                (BUDGET, None) if !bounds.is_empty() => {
                    for b in bounds {
                        limits.extend(self.budget_limit(b, errors)?);
                    }
                }
                _ => {
                    let inner = match &lint {
                        Some(l) => l.text.clone(),
                        None => self.limits_text(&bounds)?,
                    };
                    errors.push(unknown(self.span(a), &kind.text, &inner));
                }
            }
        }
        if !limits.is_empty() {
            let b = ProcBudget {
                proc: name.clone(),
                limits,
            };
            add_budget(&mut self.contracts.borrow_mut().budgets, b);
        }
        Ok(())
    }

    /// One `CLASS <= N`, or `None` (reported into `errors`) when its class
    /// is unknown or its N is not a const word.
    fn budget_limit(
        &self,
        b: &Cst,
        errors: &mut Vec<Diagnostic>,
    ) -> Result<Option<BudgetLimit>, Diagnostic> {
        let (class, word) = match (
            &kids(b, Rule::Identifier)[..],
            &kids(b, Rule::ConstWord)[..],
        ) {
            ([c], [w]) => (self.name(c)?, self.const_word(w)?),
            _ => return Err(self.odd(b)),
        };
        let limit = self.locals.borrow_mut().const_word(&word);
        if !BUDGET_CLASSES.contains(&class.text.as_str()) {
            let message = format!(
                "unknown budget class `{}`: a budget limits {}",
                class.text,
                BUDGET_CLASSES.join(", ")
            );
            let mut d = Diagnostic::new(Code::Syntax, class.span, message);
            d.expected = BUDGET_CLASSES.iter().map(|c| c.to_string()).collect();
            errors.push(d);
            return Ok(None);
        }
        Ok(limit.map(|n| BudgetLimit {
            class: class.text,
            limit: u64::from(n),
            span: self.span(b),
        }))
    }

    /// `CLASS <= N, ...` as written, for a message.
    fn limits_text(&self, bounds: &[&Cst]) -> Result<String, Diagnostic> {
        let mut words = Vec::new();
        for b in bounds {
            let (class, word) = match (
                &kids(b, Rule::Identifier)[..],
                &kids(b, Rule::ConstWord)[..],
            ) {
                ([c], [w]) => (self.name(c)?, self.const_word(w)?),
                _ => return Err(self.odd(b)),
            };
            let n = match word {
                ConstWord::Lit(v, _) => v.to_string(),
                ConstWord::Ident(n) => n.text,
            };
            words.push(format!("{} <= {n}", class.text));
        }
        Ok(words.join(", "))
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

/// `R-SYN-001` for the attribute `#[kind(inner)]` at `span`.
fn unknown(span: Span, kind: &str, inner: &str) -> Diagnostic {
    let message = format!(
        "unknown attribute `#[{kind}({inner})]`: Recant reads two attributes, `{DENY_LOSS}` and `{BUDGET_FORM}`"
    );
    let mut d = Diagnostic::new(Code::Syntax, span, message);
    d.expected = vec![DENY_LOSS.to_string(), BUDGET_FORM.to_string()];
    d
}

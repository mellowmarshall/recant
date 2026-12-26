use crate::engine::Cst;
use crate::grammar::Rule;
use crate::imports_span::strip_private_scope;
use crate::read::{Reader, kids};
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cap {
    Burn = 0,
    Horizon = 1,
    Memory = 2,
    Park = 3,
}

impl Cap {
    pub(crate) const ALL: [Self; 4] = [Self::Burn, Self::Horizon, Self::Memory, Self::Park];
    pub(crate) const NAMES: [&'static str; 4] = ["Burn", "Horizon", "Memory", "Park"];

    fn parse(text: &str) -> Option<Self> {
        match text {
            "Burn" => Some(Self::Burn),
            "Horizon" => Some(Self::Horizon),
            "Memory" => Some(Self::Memory),
            "Park" => Some(Self::Park),
            _ => None,
        }
    }

    pub(crate) const fn bit(self) -> u8 {
        1u8 << (self as u8)
    }

    pub(crate) const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trap {
    Bounds = 0,
    DivZero = 1,
    Assert = 2,
    Horizon = 3,
    Frame = 4,
}

impl Trap {
    pub(crate) const ALL: [Self; 5] = [
        Self::Bounds,
        Self::DivZero,
        Self::Assert,
        Self::Horizon,
        Self::Frame,
    ];
    pub(crate) const NAMES: [&'static str; 5] = ["Bounds", "DivZero", "Assert", "Horizon", "Frame"];

    fn parse(text: &str) -> Option<Self> {
        match text {
            "Bounds" => Some(Self::Bounds),
            "DivZero" => Some(Self::DivZero),
            "Assert" => Some(Self::Assert),
            "Horizon" => Some(Self::Horizon),
            "Frame" => Some(Self::Frame),
            _ => None,
        }
    }

    pub(crate) const fn bit(self) -> u8 {
        1u8 << (self as u8)
    }

    pub(crate) const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ClauseDecl {
    pub(crate) mask: u8,
    pub(crate) malformed: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LoweredTraps {
    pub(crate) bounds: Option<Span>,
    pub(crate) assert: Option<Span>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ProcEffects {
    pub(crate) needs: Option<ClauseDecl>,
    pub(crate) fails: Option<ClauseDecl>,
    pub(crate) direct_bounds: Option<Span>,
    pub(crate) direct_assert: Option<Span>,
}

impl Reader<'_> {
    pub(crate) fn record_bounds_trap(&self, span: Span) {
        self.lowered_traps.borrow_mut().bounds.get_or_insert(span);
    }

    pub(crate) fn record_assert_trap(&self, span: Span) {
        self.lowered_traps.borrow_mut().assert.get_or_insert(span);
    }

    pub(crate) fn finish_proc_effects(&self, name: &Name) {
        let lowered = self.lowered_traps.take();
        if let Some(eff) = self.proc_effects.borrow_mut().get_mut(&name.text) {
            if eff.direct_bounds.is_none() {
                eff.direct_bounds = lowered.bounds;
            }
            if eff.direct_assert.is_none() {
                eff.direct_assert = lowered.assert;
            }
        }
    }

    pub(crate) fn record_proc_effects(
        &self,
        proc_cst: &Cst,
        name: &Name,
        errors: &mut Vec<Diagnostic>,
    ) {
        self.lowered_traps.take();
        let mut effects = ProcEffects::default();
        for clause in kids(proc_cst, Rule::EffectClause) {
            let Some(inner) = clause.kids.first() else {
                continue;
            };
            match inner.rule {
                Rule::NeedsClause => {
                    if effects.needs.is_some() {
                        errors.push(Diagnostic::new(
                            Code::UnknownEffect,
                            self.span(inner),
                            format!("duplicate `needs` clause on procedure `{}`", name.text),
                        ));
                        continue;
                    }
                    effects.needs = Some(self.parse_needs(inner, errors));
                }
                Rule::FailsClause => {
                    if effects.fails.is_some() {
                        errors.push(Diagnostic::new(
                            Code::UnknownEffect,
                            self.span(inner),
                            format!("duplicate `fails` clause on procedure `{}`", name.text),
                        ));
                        continue;
                    }
                    effects.fails = Some(self.parse_fails(inner, errors));
                }
                _ => {}
            }
        }
        if let Some(body) = kids(proc_cst, Rule::Statements).first() {
            effects.direct_assert = first_assert_span(self, body);
        }
        self.proc_effects
            .borrow_mut()
            .entry(name.text.clone())
            .or_insert(effects);
    }

    fn parse_needs(&self, clause: &Cst, errors: &mut Vec<Diagnostic>) -> ClauseDecl {
        let mut decl = ClauseDecl::default();
        for list in kids(clause, Rule::EffectList) {
            for id in kids(list, Rule::Identifier) {
                let Ok(token) = self.name(id) else {
                    continue;
                };
                match Cap::parse(&token.text) {
                    Some(cap) if (decl.mask & cap.bit()) != 0 => {
                        decl.malformed = true;
                        errors.push(Diagnostic::new(
                            Code::UnknownEffect,
                            token.span,
                            format!("duplicate capability `{}` in `needs` clause", token.text),
                        ));
                    }
                    Some(cap) => decl.mask |= cap.bit(),
                    None => {
                        decl.malformed = true;
                        let mut d = Diagnostic::new(
                            Code::UnknownEffect,
                            token.span,
                            format!(
                                "unknown capability `{}` in `needs` clause (expected one of {})",
                                token.text,
                                Cap::NAMES.join(", ")
                            ),
                        );
                        d.expected = Cap::NAMES.iter().map(|s| (*s).to_string()).collect();
                        errors.push(d);
                    }
                }
            }
        }
        decl
    }

    fn parse_fails(&self, clause: &Cst, errors: &mut Vec<Diagnostic>) -> ClauseDecl {
        let mut decl = ClauseDecl::default();
        for list in kids(clause, Rule::EffectList) {
            for id in kids(list, Rule::Identifier) {
                let Ok(token) = self.name(id) else {
                    continue;
                };
                match Trap::parse(&token.text) {
                    Some(trap) if (decl.mask & trap.bit()) != 0 => {
                        decl.malformed = true;
                        errors.push(Diagnostic::new(
                            Code::UnknownEffect,
                            token.span,
                            format!("duplicate trap domain `{}` in `fails` clause", token.text),
                        ));
                    }
                    Some(trap) => decl.mask |= trap.bit(),
                    None => {
                        decl.malformed = true;
                        let mut d = Diagnostic::new(
                            Code::UnknownEffect,
                            token.span,
                            format!(
                                "unknown trap domain `{}` in `fails` clause (expected one of {})",
                                token.text,
                                Trap::NAMES.join(", ")
                            ),
                        );
                        d.expected = Trap::NAMES.iter().map(|s| (*s).to_string()).collect();
                        errors.push(d);
                    }
                }
            }
        }
        decl
    }
}

fn first_assert_span(reader: &Reader<'_>, node: &Cst) -> Option<Span> {
    match node.rule {
        Rule::AssertStatement
        | Rule::LocalStatement
        | Rule::LoopStatement
        | Rule::RetagStatement => return Some(reader.span(node)),
        Rule::IfStatement if kids(node, Rule::Expression).len() >= 2 => {
            return Some(reader.span(kids(node, Rule::Expression)[1]));
        }
        _ => {}
    }
    for child in &node.kids {
        if let Some(span) = first_assert_span(reader, child) {
            return Some(span);
        }
    }
    None
}

pub(crate) fn report_missing_cap(
    proc_name: &str,
    cap: Cap,
    span: Span,
    via: Option<&str>,
    uncall: bool,
    errors: &mut Vec<Diagnostic>,
) {
    let proc_shown = strip_private_scope(proc_name);
    let how = match via {
        Some(callee) if uncall => format!(" via `recant {}`", strip_private_scope(callee)),
        Some(callee) => format!(" via `{}`", strip_private_scope(callee)),
        None => String::new(),
    };
    errors.push(Diagnostic::new(
        Code::UndeclaredCapability,
        span,
        format!(
            "procedure `{proc_shown}` requires capability `{}`{how}, which is not listed in its `needs` clause",
            cap.name()
        ),
    ));
}

pub(crate) fn report_missing_trap(
    proc_name: &str,
    trap: Trap,
    span: Span,
    via: Option<&str>,
    uncall: bool,
    errors: &mut Vec<Diagnostic>,
) {
    let proc_shown = strip_private_scope(proc_name);
    let how = match via {
        Some(callee) if uncall => format!(" via `recant {}`", strip_private_scope(callee)),
        Some(callee) => format!(" via `{}`", strip_private_scope(callee)),
        None => String::new(),
    };
    errors.push(Diagnostic::new(
        Code::UndeclaredTrap,
        span,
        format!(
            "procedure `{proc_shown}` may fail with trap domain `{}`{how}, which is not listed in its `fails` clause",
            trap.name()
        ),
    ));
}

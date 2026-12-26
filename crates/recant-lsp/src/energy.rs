use crate::symbols::contains;
use recant_ast::span::Span;
use recant_mir::charge_audit::{self, ChargeAudit};
use recant_mir::cost::{self, CLASSES, Costs, ProcId, Worst};
use recant_mir::cost_report::{self, CostReport};
use recant_mir::interp::Site;
use recant_mir::ir::Module;
use recant_mir::lower::{Form, SourceMap};
use std::cell::{Ref, RefCell};
use std::collections::HashMap;

type StatementCosts = HashMap<ProcId, Vec<(Site, Worst)>>;

pub(crate) struct Energy {
    statements: RefCell<StatementCosts>,
    module: Module,
    map: SourceMap,
    costs: RefCell<Option<Costs>>,
    report: RefCell<Option<CostReport>>,
    audit: RefCell<Option<ChargeAudit>>,
    origins: HashMap<String, String>,
}

impl Energy {
    pub(crate) fn new(module: Module, map: SourceMap, origins: HashMap<String, String>) -> Self {
        Self {
            statements: RefCell::default(),
            module,
            map,
            costs: RefCell::new(None),
            report: RefCell::new(None),
            audit: RefCell::new(None),
            origins,
        }
    }

    fn costs(&self) -> Ref<'_, Costs> {
        if self.costs.borrow().is_none() {
            *self.costs.borrow_mut() = Some(cost::infer(&self.module));
        }
        Ref::map(self.costs.borrow(), |costs| costs.as_ref().unwrap())
    }

    pub(crate) fn cost_report(&self) -> Ref<'_, CostReport> {
        if self.report.borrow().is_none() {
            *self.report.borrow_mut() = Some(cost_report::report(&self.module));
        }
        Ref::map(self.report.borrow(), |report| report.as_ref().unwrap())
    }

    pub(crate) fn charge_audit(&self) -> Ref<'_, ChargeAudit> {
        if self.audit.borrow().is_none() {
            *self.audit.borrow_mut() = Some(charge_audit::audit(&self.module));
        }
        Ref::map(self.audit.borrow(), |audit| audit.as_ref().unwrap())
    }

    pub(crate) fn origin_of<'a>(&'a self, lowered: &'a str) -> &'a str {
        self.origins.get(lowered).map_or(lowered, String::as_str)
    }

    #[cfg(test)]
    pub(crate) fn has_cached_report(&self) -> bool {
        self.report.borrow().is_some()
    }

    #[cfg(test)]
    pub(crate) fn has_cached_audit(&self) -> bool {
        self.audit.borrow().is_some()
    }

    fn procedures(&self) -> impl Iterator<Item = ProcId> {
        std::iter::once(None).chain((0..self.module.procs.len()).map(Some))
    }

    fn declaration(&self, id: ProcId) -> Option<Span> {
        let blocks = match id {
            Some(index) => self.map.procs.get(index)?,
            None => &self.map.main,
        };
        let entry = blocks.first()?.head;
        (entry.form == Form::Proc).then_some(entry.span)
    }

    fn summary(&self, bound: &Worst) -> String {
        match bound {
            Ok(events) => CLASSES
                .iter()
                .zip(events.0)
                .map(|(class, count)| format!("{class}: {count}"))
                .collect::<Vec<_>>()
                .join(", "),
            Err(error) => format!("no inferred bound ({}).", error.reason(&self.module)),
        }
    }

    pub(crate) fn procedure(&self, name: &str) -> Option<String> {
        let costs = self.costs();
        let mut bounds = self
            .procedures()
            .filter(|&id| {
                let lowered = &cost::proc(&self.module, id).name;
                self.origins.get(lowered).unwrap_or(lowered) == name
            })
            .map(|id| costs.of(id).clone());
        let mut bound = bounds.next()?;
        for other in bounds {
            bound = match (bound, other) {
                (Ok(events), Ok(other)) => Ok(events.max(other)),
                (Err(error), _) | (_, Err(error)) => Err(error),
            };
        }
        let mut text = format!("Worst-case energy events: {}", self.summary(&bound));
        if let Some(multiarch) = self.procedure_multiarch_hover(name) {
            text.push_str("\n\n");
            text.push_str(&multiarch);
        }
        Some(text)
    }

    pub(crate) fn lens(&self, name: &str) -> Option<String> {
        let costs = self.costs();
        let mut bounds = self
            .procedures()
            .filter(|&id| {
                let lowered = &cost::proc(&self.module, id).name;
                self.origins.get(lowered).unwrap_or(lowered) == name
            })
            .map(|id| costs.of(id));
        let mut events = *bounds.next()?.as_ref().ok()?;
        for bound in bounds {
            events = events.max(*bound.as_ref().ok()?);
        }
        Some(format!(
            "{} erased bits · {} data",
            events.0[1], events.0[0]
        ))
    }

    pub(crate) fn statement(&self, procedure: Span, offset: usize) -> Option<String> {
        let costs = self.costs();
        let mut spans = std::collections::BTreeMap::<Span, Vec<String>>::new();
        let mut statements = self.statements.borrow_mut();
        for id in self
            .procedures()
            .filter(|&id| self.declaration(id) == Some(procedure))
        {
            let sites = statements
                .entry(id)
                .or_insert_with(|| cost::statements(&self.module, &costs, id));
            for (site, bound) in sites.iter() {
                let Some(src) = self.map.at(id, *site) else {
                    continue;
                };
                let span = src.span;
                if src.form != Form::Proc && contains(span, offset) {
                    let summary = self.summary(bound);
                    let at = spans.entry(span).or_default();
                    if !at.contains(&summary) {
                        at.push(summary);
                    }
                }
            }
        }
        let (_, notes) = spans
            .into_iter()
            .min_by_key(|(span, _)| span.end - span.start)?;
        Some(format!(
            "R-NRG-001 energy events by lowered site:\n\n- {}",
            notes.join("\n- ")
        ))
    }
}

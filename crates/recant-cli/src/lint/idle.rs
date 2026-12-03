use super::{Checked, Finding, Rule, idle_flow};
use crate::exit::Exit;
use crate::stages::fail;
use recant_energy::{Params, WORD_BITS, calibrate::PICKS};
use recant_engine::ledger::null_stop_decision;
use recant_engine::prices::{Prices, Tables};
use recant_mir::{park, wf};
use recant_syntax::span::Span;
use std::collections::BTreeSet;

pub(super) struct Price {
    set: String,
    threshold: f64,
    pair: f64,
    saving_per_cycle: f64,
}

pub(super) fn params(path: Option<&str>) -> Result<Option<Price>, Exit> {
    let p = match path {
        Some(path) => {
            let src = std::fs::read_to_string(path)
                .map_err(|e| fail(Exit::Usage, format!("{path}: {e}")))?;
            recant_energy::parse(&src).map_err(|e| fail(Exit::Usage, format!("{path}: {e}")))?
        }
        None => recant_energy::default_set(),
    };
    price(&p).map_err(|e| fail(Exit::Diagnostics, e))
}

fn price(p: &Params) -> Result<Option<Price>, String> {
    let name = &p.calibration.name;
    let Some(&(hz, _, _)) = PICKS.iter().find(|(_, pick, _)| pick == name) else {
        return Ok(None);
    };
    let prices = Prices::at(&Tables::committed()?, hz, name)?;
    let eta = p.eta.1.hi;
    let (_, (low, high)) = null_stop_decision(0.0, &prices, eta);
    let threshold = low.max(high);
    let pair = prices.restart.restart + prices.restart.switches;
    let hold = prices.at_eta(prices.hold, eta);
    let saving_per_cycle = hold.0.min(hold.1) - prices.restart.stopped;
    Ok(threshold.is_finite().then(|| Price {
        set: format!("{} {name}, eta {eta}", crate::profile_energy::word(p)),
        threshold,
        pair,
        saving_per_cycle,
    }))
}

pub(super) fn find(checked: &Checked, price: &Price) -> Vec<Finding> {
    let Ok(mir) = wf::check(&checked.mir) else {
        return Vec::new();
    };
    let (sums, _) = park::summaries(&mir);
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    for (i, ((proc, info), map)) in mir
        .procs()
        .zip(checked.map.procs.iter().chain([&checked.map.main]))
        .enumerate()
    {
        if checked.library && i == checked.mir.procs.len() {
            continue;
        }
        let index = (i < checked.mir.procs.len()).then_some(i);
        for idle in idle_flow::spans(proc, info, &sums, index, price.threshold) {
            let block = &map[idle.block];
            let mut start = usize::MAX;
            let mut end = 0usize;
            for src in &block.body[idle.first..=idle.last] {
                start = start.min(src.span.start);
                end = end.max(src.span.end);
            }
            let span = Span::new(start, end);
            let var = &checked.mir.vars[idle.slot];
            if var.starts_with("$branch") || !seen.insert((span, var, idle.steps)) {
                continue;
            }
            let saving = WORD_BITS as f64
                * (idle.steps as f64 * price.saving_per_cycle - price.pair)
                / 1e-18;
            found.push(Finding {
                rule: Rule::IdlePark,
                span,
                message: format!(
                    "{var} holds zero and is idle for {} R-MIR steps (break-even {:.6} cycles, estimated saving {:.3} aJ per word, {})",
                    idle.steps, price.threshold, saving, price.set
                ),
                suggestion: format!("Consider parkz {var} and wakez {var} around the idle span"),
                edit: None,
            });
        }
    }
    found
}

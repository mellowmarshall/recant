#![doc = "Static target projections over the same bidirectional plans as [`cost::infer`]."]
#![doc = "Each dimension has its own worst path. Counts preserve the usual overflow"]
#![doc = "refusal. Prices and depth saturate independently at `u64::MAX`."]

use crate::cost::{self, CLASS_COUNT, Costs, Events, Unbounded, WORD_BITS};
use crate::interp::Site;
use crate::invert::{self, Oriented};
use crate::ir::{Dir, Instr};
use crate::target::{TargetArch, TargetCostModel};
use crate::wf::Checked;

#[doc = "Bounds for one activation, including callees and basic-block ends."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Projection {
    #[doc = "Model architecture."]
    pub arch: TargetArch,
    #[doc = "Worst-case operation counts in [`cost::CLASSES`] order."]
    pub events: Events,
    #[doc = "Model price of the event vector. This coarse estimate can miss instruction surcharges."]
    pub event_cost: u64,
    #[doc = "Instruction and block-end cost, including burns."]
    pub execution_cost: u64,
    #[doc = "Instruction and block-end cost plus hold pressure, maximized together."]
    pub weighted_cost: u64,
    #[doc = "Price of all erased words at the model's burn rate."]
    pub burn_penalty: u64,
    #[doc = "Price of reversible updates and swaps."]
    pub reversible_op_cost: u64,
    #[doc = "Price of memory exchanges and XOR reads."]
    pub memory_cost: u64,
    #[doc = "Active optical layers or clocked work steps."]
    pub depth: u64,
    #[doc = "Hold pressure with every store slot active throughout execution."]
    pub hold_cost: u64,
}

const METRICS: usize = 5;
const TARGETS: usize = TargetArch::ALL.len();

struct Pricing<'a> {
    model: &'a dyn TargetCostModel,
    hold: u64,
}

impl Pricing<'_> {
    fn weights(&self, instr: Option<&Instr>) -> [u64; METRICS] {
        let m = self.model;
        let (exec, depth) = match instr {
            Some(i) => (m.instr_cost(i), m.instr_depth(i)),
            None => (m.block_end_cost(), m.block_end_depth()),
        };
        let weighted = exec.saturating_add(depth.saturating_mul(self.hold));
        let mut row = [exec, weighted, 0, 0, depth];
        match instr {
            Some(Instr::Update { .. } | Instr::Swap { .. }) => row[2] = exec,
            Some(Instr::Mem { .. }) => row[3] = exec,
            _ => {}
        }
        row
    }

    fn report(&self, events: Events, row: &[u64; METRICS]) -> Projection {
        let [
            execution_cost,
            weighted_cost,
            reversible_op_cost,
            memory_cost,
            depth,
        ] = *row;
        let words = events.0[1] / WORD_BITS;
        Projection {
            arch: self.model.arch(),
            events,
            event_cost: self.model.events_cost(events),
            execution_cost,
            weighted_cost,
            burn_penalty: words.saturating_mul(self.model.burn_word_cost()),
            reversible_op_cost,
            memory_cost,
            depth,
            hold_cost: depth.saturating_mul(self.hold),
        }
    }
}

#[doc = "One column per event class, followed by each model's instruction weights."]
#[doc = "Maximizing over an instruction and its inverse also covers asymmetric models."]
fn price<const N: usize>(models: &[Pricing<'_>], instr: Option<&Instr>) -> [u64; N] {
    let events = instr.map_or_else(Events::end, |i| Events::of(Oriented::of(i, Dir::Forward)));
    let mut out = [0; N];
    out[..CLASS_COUNT].copy_from_slice(&events.0);
    let inverse = instr.map(invert::instr);
    let (rows, _) = out[CLASS_COUNT..].as_chunks_mut::<METRICS>();
    for (row, model) in rows.iter_mut().zip(models) {
        let forward = model.weights(instr);
        let backward = model.weights(inverse.as_ref());
        for (k, weight) in row.iter_mut().enumerate() {
            *weight = forward[k].max(backward[k]);
        }
    }
    out
}

fn project_with<const N: usize, T>(
    checked: &Checked<'_>,
    models: &[&dyn TargetCostModel],
    report: impl Fn(Events, &[Pricing<'_>], &[[u64; METRICS]]) -> T,
) -> Costs<T> {
    assert_eq!(N, CLASS_COUNT + METRICS * models.len());
    let m = checked.module();
    let pricing: Vec<_> = models
        .iter()
        .map(|&model| Pricing {
            model,
            hold: model
                .hold_per_slot_step()
                .saturating_mul(m.vars.len() as u64),
        })
        .collect();
    let end = price::<N>(&pricing, None);
    let costs: Costs<[u64; N]> = cost::infer_by(m, &|p, me, writes, callee| {
        let mut own = vec![end; p.blocks.len()];
        for (b, block) in p.blocks.iter().enumerate() {
            for (j, instr) in block.body.iter().enumerate() {
                let mut add = |row: [u64; N]| {
                    for (sum, value) in own[b].iter_mut().zip(row) {
                        *sum = sum.saturating_add(value);
                    }
                };
                add(price(&pricing, Some(instr)));
                if let Instr::Call { proc, .. } = instr
                    && let Some(result) = callee(*proc)
                {
                    add(result.map_err(|_| Unbounded::Callee {
                        site: Site::Instr(b, j),
                        callee: *proc,
                    })?);
                }
            }
        }
        let me = me.map(|id| (id, Dir::Forward));
        cost::worst_dimensions(p, me, writes, &own, CLASS_COUNT)
    });
    let convert = |row: [u64; N]| {
        let events = Events(std::array::from_fn(|k| row[k]));
        report(
            events,
            &pricing,
            row[CLASS_COUNT..].as_chunks::<METRICS>().0,
        )
    };
    Costs {
        main: costs.main.map(convert),
        procs: costs.procs.into_iter().map(|r| r.map(convert)).collect(),
    }
}

#[doc = "Project every procedure using a supplied target model."]
pub fn project(checked: &Checked<'_>, model: &dyn TargetCostModel) -> Costs<Projection> {
    project_with::<{ CLASS_COUNT + METRICS }, _>(checked, &[model], |events, pricing, row| {
        pricing[0].report(events, &row[0])
    })
}

#[doc = "Project all default models in [`TargetArch::ALL`] order with one inference traversal."]
pub fn project_all(checked: &Checked<'_>) -> Costs<[Projection; TARGETS]> {
    let models = TargetArch::ALL.map(TargetArch::default_model);
    let refs = models.each_ref().map(|m| m.as_ref());
    project_with::<{ CLASS_COUNT + METRICS * TARGETS }, _>(
        checked,
        &refs,
        |events, pricing, row| std::array::from_fn(|k| pricing[k].report(events, &row[k])),
    )
}

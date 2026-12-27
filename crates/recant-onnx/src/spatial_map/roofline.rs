#![doc = "Four uniform fabric sweeps over the same checked inference. [I] UNCALIBRATED."]

use super::{Mapping, SpatialAiPlan};
use recant_mir::spatial::{LinkKind, cost};
use recant_mir::target::TargetArch;

/// MIR's WDM endpoint term, also charged for optical ports on electrical media.
const CONVERSION_FJ_PER_BIT: u64 = 100;

/// Per-inference projection on one fabric. All energy fields are in pJ.
#[derive(Clone, Debug, PartialEq)]
pub struct Projection {
    /// Physical link applied to every FIFO.
    pub link: LinkKind,
    /// Launched payload, including control and output.
    pub bits: u64,
    /// Number of directed channels crossing between optical and electrical regions.
    pub boundaries: u64,
    /// One conversion per word on each such crossing.
    pub eoe_count: u64,
    /// Cost of those crossings.
    pub eoe_pj: f64,
    /// Same-domain words carried on the opposite medium require two adapters.
    pub adapter_count: u64,
    /// Same-domain adapter energy.
    pub adapter_pj: f64,
    /// Transmission including SerDes transceivers, excluding optical conversions.
    pub transfer_pj: f64,
    /// Transfer plus all conversion costs.
    pub link_pj: f64,
    /// Compute plus weight retention plus link.
    pub total_pj: f64,
    /// Share of total energy due to communication.
    pub link_fraction: f64,
    /// Sum of burst service times in picoseconds.
    pub link_ps: u64,
    /// Inferences per second with serial compute and communication.
    pub throughput_per_s: f64,
}

/// All fabrics in canonical MIR order, with shared inference costs factored out.
#[derive(Clone, Debug, PartialEq)]
pub struct Roofline {
    /// Display label.
    pub name: String,
    /// Selected placement for the skeleton.
    pub mapping: Mapping,
    /// Weight allocation policy.
    pub policy: &'static str,
    /// Number of logical model parameters.
    pub parameter_count: usize,
    /// Physical 32-bit words in the resident bank.
    pub parked_weight_words: usize,
    /// Measured fraction of weight word-steps parked.
    pub park_duty_cycle_frac: f64,
    /// All executed steps, including inverse calls and block ends.
    pub forward_steps: u64,
    /// Conv or QKV MAC updates, including uncomputation.
    pub linear_updates: u64,
    /// Compute including all switch operations.
    pub compute_pj: f64,
    /// Bank retention across the observed inference.
    pub retention_pj: f64,
    /// Serial compute interval in ps.
    pub compute_ps: u64,
    /// Exactly one row per link.
    pub links: [Projection; 4],
}

impl Roofline {
    /// Minimum energy, breaking ties by canonical link order.
    pub fn optimal_link(&self) -> LinkKind {
        self.links
            .iter()
            .min_by(|a, b| a.total_pj.total_cmp(&b.total_pj))
            .unwrap()
            .link
    }
}

#[derive(Default)]
struct Traffic {
    bits: u64,
    boundaries: u64,
    eoe: u64,
    adapters: u64,
    eoe_fj: u64,
    adapter_fj: u64,
    transfer_fj: u64,
    ps: u64,
}

impl Traffic {
    fn add(&mut self, row: &cost::LinkCost, src: TargetArch, dst: TargetArch, clock_ps: u64) {
        let words = row.words as u64;
        let bits = words * u64::from(row.word_bits);
        let optical_src = src == TargetArch::OpticalMzi;
        let optical_dst = dst == TargetArch::OpticalMzi;
        let wdm = row.link == LinkKind::OpticalWdm;
        let conversion_fj = bits * CONVERSION_FJ_PER_BIT;
        self.bits += bits;
        if optical_src != optical_dst {
            self.boundaries += 1;
            self.eoe += words;
            self.eoe_fj += conversion_fj;
        } else if optical_src != wdm {
            self.adapters += 2 * words;
            self.adapter_fj += 2 * conversion_fj;
        }
        let mut fj = (row.pj_per_word * 1000.0).round() as u64 * words;
        if wdm {
            fj -= u64::from(row.conversions_per_word) * conversion_fj;
        }
        self.transfer_fj += fj;
        let interval = clock_ps.max(row.serialization_ps);
        self.ps += row.flight_ps + interval * words;
    }
}

impl SpatialAiPlan {
    fn price(&self, link: LinkKind) -> Result<Projection, String> {
        let mut p = self.program.clone();
        for ch in &mut p.topology.channels {
            ch.link = link;
        }
        let report = cost::report(&p).map_err(|e| e.to_string())?;
        let mut t = Traffic::default();
        for row in report.links {
            let ch = &p.topology.channels[row.id.0 as usize];
            let src = &p.topology.regions[ch.src.0 as usize];
            let dst = &p.topology.regions[ch.dst.0 as usize];
            t.add(
                &row,
                src.arch,
                dst.arch,
                src.clock_period_ps.max(dst.clock_period_ps),
            );
        }
        let link_fj = t.transfer_fj + t.eoe_fj + t.adapter_fj;
        let link_pj = link_fj as f64 / 1000.0;
        let total = 8 * (self.work.compute_fj + link_fj) + self.work.retention_eighth_fj();
        let total_pj = total as f64 / 8000.0;
        Ok(Projection {
            link,
            bits: t.bits,
            boundaries: t.boundaries,
            eoe_count: t.eoe,
            eoe_pj: t.eoe_fj as f64 / 1000.0,
            adapter_count: t.adapters,
            adapter_pj: t.adapter_fj as f64 / 1000.0,
            transfer_pj: t.transfer_fj as f64 / 1000.0,
            link_pj,
            total_pj,
            link_fraction: link_pj / total_pj,
            link_ps: t.ps,
            throughput_per_s: 1e12 / (self.work.compute_ps + t.ps) as f64,
        })
    }

    /// Sweep all fabrics without rerunning inference or changing placements.
    pub fn roofline(&self) -> Result<Roofline, String> {
        let w = &self.work;
        let [wire, bond, serdes, wdm] = LinkKind::ALL.map(|link| self.price(link));
        Ok(Roofline {
            name: self.name.clone(),
            mapping: self.mapping,
            policy: w.policy,
            parameter_count: w.parameters,
            parked_weight_words: w.words,
            park_duty_cycle_frac: w.duty,
            forward_steps: w.steps,
            linear_updates: w.linear_updates,
            compute_pj: w.compute_fj as f64 / 1000.0,
            retention_pj: w.retention_eighth_fj() as f64 / 8000.0,
            compute_ps: w.compute_ps,
            links: [wire?, bond?, serdes?, wdm?],
        })
    }
}

//! Kahn stall-invariance torture verifier and 4-link comparison suite across
//! canonical multi-island workloads (`fft8_q15`, `fir`, `arx_feistel`, `linear_arx`).

use crate::gals_exec::Dir;

use super::horizon::SpatialRunStats;
use super::profiles::{
    TORTURE_CLOCK_PROFILES, TORTURE_DEPTHS, build_workload_fabric, canonical_workloads,
    check_energy_and_eoe, check_forward_state, expected_boundary_counts,
};
use super::{SpatialFabricError, SpatialLinkKind};

/// Verified 4-link comparison row for one `(workload, link_kind)` pair.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkComparisonRow {
    /// Canonical workload identifier.
    pub workload: String,
    /// Physical channel descriptor under test.
    pub link_kind: SpatialLinkKind,
    /// FIFO credit depth configured on every channel.
    pub fifo_depth_words: usize,
    /// Number of islands including electrical host input and output relays.
    pub island_count: usize,
    /// Number of directed internal channels.
    pub channel_count: usize,
    /// Words transferred per pipeline cut.
    pub words_per_crossing: u64,
    /// Exact flattened forward output record verified against uncut reference.
    pub output: Vec<u32>,
    /// Forward traversal statistics.
    pub forward: SpatialRunStats,
    /// Backward traversal statistics after pre-commit restoration.
    pub backward: SpatialRunStats,
    /// Words committed across the verified external horizon test.
    pub committed_words: u64,
    /// Number of external commit events recorded before restoration.
    pub horizon_events: usize,
    /// Confirmed fail-closed rejection when reversing past committed horizon.
    pub horizon_reject_verified: bool,
    /// Confirmed bit-exact state restoration after backward traversal.
    pub backward_restored: bool,
}

/// One verified configuration in the Kahn stall-invariance torture suite.
#[derive(Clone, Debug, PartialEq)]
pub struct TortureCaseResult {
    /// Canonical workload identifier.
    pub workload: String,
    /// Physical link kind.
    pub link_kind: SpatialLinkKind,
    /// Clock ratio profile key.
    pub clock_profile: String,
    /// Even-island clock period, ps.
    pub period_a_ps: u64,
    /// Odd-island clock period, ps.
    pub period_b_ps: u64,
    /// Configured FIFO depth, words.
    pub fifo_depth_words: usize,
    /// Whether any `SyncWire` engaged its CDC synchronizer penalty.
    pub synchronizer_active: bool,
    /// Forward makespan, ps.
    pub forward_elapsed_ps: u128,
    /// Backward makespan, ps.
    pub backward_elapsed_ps: u128,
    /// Forward internal channel words.
    pub internal_words: u64,
    /// Irreversible internal burn (strictly zero).
    pub internal_burn: u64,
    /// Forward EO conversion events.
    pub forward_eo_events: u128,
    /// Forward OE conversion events.
    pub forward_oe_events: u128,
    /// Total forward send + receive stalls.
    pub forward_stalls: u64,
    /// Total backward send + receive stalls.
    pub backward_stalls: u64,
    /// Peak FIFO occupancy observed across all forward channels.
    pub peak_fifo_occupancy: usize,
    /// `[I] UNCALIBRATED` forward total dynamic energy, pJ.
    pub forward_total_pj: f64,
    /// `[I] UNCALIBRATED` forward link energy (transport + conversion), pJ.
    pub forward_link_pj: f64,
    /// Forward internal channel throughput, words/ns.
    pub throughput_words_per_ns: f64,
    /// True when forward outputs bit-exactly match the canonical reference.
    pub forward_exact: bool,
    /// True when backward reversal restored initial state with 0 leftover words.
    pub backward_restored: bool,
}

/// Aggregate summary of the Kahn stall-invariance torture suite.
#[derive(Clone, Debug, PartialEq)]
pub struct TortureSummary {
    /// Total distinct `(clock_ratio, fifo_depth, link_kind)` configurations tested.
    pub total_configs: usize,
    /// Configurations passing all forward, backward, EOE, and zero-burn invariants.
    pub passed_configs: usize,
    /// Distinct clock profiles tested.
    pub clock_profiles: usize,
    /// Distinct FIFO depths tested.
    pub fifo_depths: Vec<usize>,
    /// Distinct workloads covered.
    pub workloads: Vec<String>,
    /// Maximum forward stall count observed in any single configuration.
    pub max_forward_stalls: u64,
    /// Total forward stalls accumulated across all torture configurations.
    pub total_forward_stalls: u64,
    /// Total zero-burn internal words verified across all forward runs.
    pub total_internal_words: u64,
    /// Total internal burn across all runs (strictly zero).
    pub total_internal_burn: u64,
}

/// Complete deterministic 4-link comparison and stall-invariance report.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialFabricReport {
    /// Shared per-direction edge budget.
    pub max_ticks: u64,
    /// Canonical 4-workload × 4-link comparison rows.
    pub comparison_rows: Vec<LinkComparisonRow>,
    /// Aggregate torture-suite summary.
    pub torture_summary: TortureSummary,
    /// Individual verified torture-suite configurations.
    pub torture_cases: Vec<TortureCaseResult>,
}

/// Compare all four physical spatial link kinds on all four canonical workloads,
/// verifying forward parity, commit-horizon rejection, restoration, and reversal.
pub fn compare_four_links(max_ticks: u64) -> Result<Vec<LinkComparisonRow>, String> {
    let workloads = canonical_workloads()?;
    let depth = 2;
    let mut rows = Vec::with_capacity(workloads.len() * SpatialLinkKind::ALL.len());
    for work in &workloads {
        let words_per_crossing: u64 = work.input.iter().map(|s| s.len() as u64).sum();
        let expected_internal = words_per_crossing * (work.stages.len() as u64 + 1);
        for kind in SpatialLinkKind::ALL {
            let (mut exec, techs, channel_count) =
                build_workload_fabric(work, kind, depth, None, false)?;
            let initial = exec.state();
            exec.run(Dir::Forward, max_ticks)
                .map_err(|e| format!("{} {}: {e}", work.name, kind.key()))?;
            let forward = exec.stats();
            let (exp_eo, exp_oe) = expected_boundary_counts(kind, &techs, words_per_crossing);
            check_energy_and_eoe(work.name, &forward, expected_internal, exp_eo, exp_oe)?;
            let output = check_forward_state(work, &initial, &exec.state())?;

            let sink = techs.len() - 1;
            let events = exec
                .commit_external_outputs(format!("{}:{}", work.name, kind.key()), sink)
                .map_err(|e| e.to_string())?;
            let committed_words = exec.horizon().committed_words;
            if committed_words != output.len() as u64
                || exec.horizon().internal_burn != 0
                || !exec.horizon().irreversible_boundary_crossed
            {
                return Err(format!("{}: commit horizon accounting mismatch", work.name));
            }
            match exec.run(Dir::Backward, max_ticks) {
                Err(SpatialFabricError::HorizonNotReversible { .. }) => {}
                Err(err) => return Err(format!("{}: unexpected horizon error {err}", work.name)),
                Ok(()) => return Err(format!("{}: reversed across committed horizon", work.name)),
            }
            exec.restore_pre_commit().map_err(|e| e.to_string())?;
            exec.run(Dir::Backward, max_ticks)
                .map_err(|e| format!("{} {} backward: {e}", work.name, kind.key()))?;
            let backward = exec.stats();
            check_energy_and_eoe(work.name, &backward, expected_internal, exp_oe, exp_eo)?;
            if exec.state() != initial {
                return Err(format!(
                    "{} {}: backward restoration failed",
                    work.name,
                    kind.key()
                ));
            }
            rows.push(LinkComparisonRow {
                workload: work.name.into(),
                link_kind: kind,
                fifo_depth_words: depth,
                island_count: techs.len(),
                channel_count,
                words_per_crossing,
                output,
                forward,
                backward,
                committed_words,
                horizon_events: events.len(),
                horizon_reject_verified: true,
                backward_restored: true,
            });
        }
    }
    Ok(rows)
}

/// Run the 160-configuration Kahn stall-invariance torture suite spanning
/// 8 clock-ratio profiles × 5 FIFO depths (`1,2,4,8,16`) × 4 link kinds across
/// all four canonical workloads.
pub fn run_torture_suite(
    max_ticks: u64,
) -> Result<(TortureSummary, Vec<TortureCaseResult>), String> {
    let workloads = canonical_workloads()?;
    let canonical_outputs: Vec<Vec<u32>> = workloads
        .iter()
        .map(|w| w.reference.iter().flatten().copied().collect())
        .collect();
    let mut cases = Vec::with_capacity(
        TORTURE_CLOCK_PROFILES.len() * TORTURE_DEPTHS.len() * SpatialLinkKind::ALL.len(),
    );
    let mut max_forward_stalls = 0u64;
    let mut total_forward_stalls = 0u64;
    let mut total_internal_words = 0u64;
    for (clock_idx, profile) in TORTURE_CLOCK_PROFILES.iter().enumerate() {
        let work_idx = clock_idx % workloads.len();
        let work = &workloads[work_idx];
        let words_per_crossing: u64 = work.input.iter().map(|s| s.len() as u64).sum();
        let expected_internal = words_per_crossing * (work.stages.len() as u64 + 1);
        for &depth in &TORTURE_DEPTHS {
            for kind in SpatialLinkKind::ALL {
                let (mut exec, techs, _) =
                    build_workload_fabric(work, kind, depth, Some(*profile), true)?;
                let initial = exec.state();
                exec.run(Dir::Forward, max_ticks).map_err(|e| {
                    format!(
                        "{} {} {} d={depth}: {e}",
                        work.name,
                        kind.key(),
                        profile.name
                    )
                })?;
                let forward = exec.stats();
                let (exp_eo, exp_oe) = expected_boundary_counts(kind, &techs, words_per_crossing);
                check_energy_and_eoe(work.name, &forward, expected_internal, exp_eo, exp_oe)?;
                let output = check_forward_state(work, &initial, &exec.state())?;
                if output != canonical_outputs[work_idx] {
                    return Err(format!(
                        "{} {} {} d={depth}: stall-invariance output drift",
                        work.name,
                        kind.key(),
                        profile.name
                    ));
                }
                exec.run(Dir::Backward, max_ticks).map_err(|e| {
                    format!(
                        "{} {} {} d={depth} bwd: {e}",
                        work.name,
                        kind.key(),
                        profile.name
                    )
                })?;
                let backward = exec.stats();
                check_energy_and_eoe(work.name, &backward, expected_internal, exp_oe, exp_eo)?;
                if exec.state() != initial {
                    return Err(format!(
                        "{} {} {} d={depth}: backward state mismatch",
                        work.name,
                        kind.key(),
                        profile.name
                    ));
                }
                let fwd_stalls = forward.total_send_stalls + forward.total_recv_stalls;
                let bwd_stalls = backward.total_send_stalls + backward.total_recv_stalls;
                let peak_fifo = forward
                    .links
                    .iter()
                    .map(|l| l.traffic.max_occupancy)
                    .max()
                    .unwrap_or(0);
                let sync_active = forward.links.iter().any(|l| l.synchronizer_active);
                max_forward_stalls = max_forward_stalls.max(fwd_stalls);
                total_forward_stalls += fwd_stalls;
                total_internal_words += forward.internal_words;
                cases.push(TortureCaseResult {
                    workload: work.name.into(),
                    link_kind: kind,
                    clock_profile: profile.name.into(),
                    period_a_ps: profile.clock_a.period_ps,
                    period_b_ps: profile.clock_b.period_ps,
                    fifo_depth_words: depth,
                    synchronizer_active: sync_active,
                    forward_elapsed_ps: forward.elapsed_ps,
                    backward_elapsed_ps: backward.elapsed_ps,
                    internal_words: forward.internal_words,
                    internal_burn: forward.internal_burn,
                    forward_eo_events: forward.eo_events,
                    forward_oe_events: forward.oe_events,
                    forward_stalls: fwd_stalls,
                    backward_stalls: bwd_stalls,
                    peak_fifo_occupancy: peak_fifo,
                    forward_total_pj: forward.total_pj,
                    forward_link_pj: forward.transport_pj + forward.conversion_pj,
                    throughput_words_per_ns: forward.throughput_words_per_ns,
                    forward_exact: true,
                    backward_restored: true,
                });
            }
        }
    }
    let summary = TortureSummary {
        total_configs: cases.len(),
        passed_configs: cases
            .iter()
            .filter(|c| c.forward_exact && c.backward_restored && c.internal_burn == 0)
            .count(),
        clock_profiles: TORTURE_CLOCK_PROFILES.len(),
        fifo_depths: TORTURE_DEPTHS.to_vec(),
        workloads: workloads.iter().map(|w| w.name.into()).collect(),
        max_forward_stalls,
        total_forward_stalls,
        total_internal_words,
        total_internal_burn: 0,
    };
    Ok((summary, cases))
}

/// Execute both the 4-link comparison suite and the 160-configuration Kahn
/// stall-invariance torture suite.
pub fn build_spatial_fabric_report(max_ticks: u64) -> Result<SpatialFabricReport, String> {
    let comparison_rows = compare_four_links(max_ticks)?;
    let (torture_summary, torture_cases) = run_torture_suite(max_ticks)?;
    Ok(SpatialFabricReport {
        max_ticks,
        comparison_rows,
        torture_summary,
        torture_cases,
    })
}

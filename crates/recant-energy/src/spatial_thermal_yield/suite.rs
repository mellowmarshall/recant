use super::{Distribution, Draw, Outcome, Rates, YieldConfig, YieldReport, eval, sobol};
use recant_sim::spatial_cosim::{LinkKind, SpatialSimTopology, Violation, benchmarks};

/// [I] UNCALIBRATED leakage-heavy stack with a long optical detour and
/// tighter junction limits. Keep the solver cutoff and iteration budget.
pub fn stressed_3d_near_bifurcation() -> SpatialSimTopology {
    let mut stack = benchmarks::stacked_3d_hybrid_4island();
    for node in &mut stack.islands {
        node.leak_ref_w = 0.11;
        node.t_max_c = Some(85.0);
    }
    for link in &mut stack.links {
        if link.kind == LinkKind::OpticalWdm {
            link.length_um = 45_000.0;
        }
    }
    stack
}

fn rates(draws: &[Draw]) -> Rates {
    let percent = |count: usize| 100.0 * count as f64 / draws.len() as f64;
    let primary = |outcome| percent(draws.iter().filter(|d| d.outcome == outcome).count());
    let any = |matches: fn(&Violation) -> bool| {
        percent(
            draws
                .iter()
                .filter(|d| d.violations.iter().any(matches))
                .count(),
        )
    };
    Rates {
        yield_pct: primary(Outcome::Pass),
        runaway_pct: primary(Outcome::ThermalRunaway),
        thermal_cap_pct: primary(Outcome::ThermalCapViolation),
        link_margin_pct: primary(Outcome::LinkMarginViolation),
        any_link_margin_pct: any(|v| {
            !matches!(v, Violation::ThermalRunaway(_) | Violation::Junction(_))
        }),
        clock_q_pct: any(|v| matches!(v, Violation::ClockQ(_))),
        phase_pct: any(|v| matches!(v, Violation::Phase(_))),
        serdes_ber_pct: any(|v| matches!(v, Violation::SerDesBer(_))),
        optical_budget_pct: any(|v| matches!(v, Violation::OpticalBudget(_))),
    }
}

fn percentile(sorted: &[f64], pct: usize) -> f64 {
    let rank = (sorted.len() - 1) * pct;
    let a = sorted[rank / 100];
    let b = sorted[rank.div_ceil(100)];
    a + (b - a) * ((rank % 100) as f64 / 100.0)
}

fn distribution(draws: &[Draw]) -> Option<Distribution> {
    let mut peaks = Vec::new();
    let mut ratios = Vec::new();
    let mut worst_c = f64::NEG_INFINITY;
    let mut worst_corner = None;
    for d in draws {
        if let Some(point) = d.solved {
            peaks.push(point.peak_c);
            ratios.push(point.coupled_w / d.decoupled_w);
            if point.peak_c > worst_c {
                worst_c = point.peak_c;
                worst_corner = Some(d.corner);
            }
        }
    }
    let worst_corner = worst_corner?;
    let converged = peaks.len();
    let mean = |xs: &[f64]| xs.iter().map(|x| x / converged as f64).sum();
    peaks.sort_unstable_by(f64::total_cmp);
    ratios.sort_unstable_by(f64::total_cmp);
    Some(Distribution {
        converged,
        mean_c: mean(&peaks),
        p05_c: percentile(&peaks, 5),
        p50_c: percentile(&peaks, 50),
        p95_c: percentile(&peaks, 95),
        worst_c,
        worst_corner,
        mean_amplification: mean(&ratios),
        p95_amplification: percentile(&ratios, 95),
    })
}

/// Solve every A, B and hybrid corner. No failed row is discarded from
/// the sensitivity estimators. Only stable A draws enter the distribution.
pub fn analyze_yield(
    name: &str,
    base: &SpatialSimTopology,
    config: YieldConfig,
) -> Result<YieldReport, String> {
    sobol::validate(config.samples)?;
    config.space.validate()?;
    base.validate()?;
    let cutoff_c = base.config.t_runaway_c;
    let mut draws = Vec::with_capacity(config.samples);
    let mut peaks = Vec::with_capacity(config.samples);
    let mut headrooms = Vec::with_capacity(config.samples);
    let mut passes = Vec::with_capacity(config.samples);
    for (a, b) in sobol::pairs().take(config.samples) {
        let mut peak = [cutoff_c; 7];
        let mut headroom = [0.0; 7];
        let mut pass = [0.0; 7];
        for (i, u) in sobol::row(a, b).into_iter().enumerate() {
            let draw = eval::evaluate_validated(base, config.space.map(u))?;
            if let Some(p) = draw.solved {
                peak[i] = p.peak_c;
                headroom[i] = p.headroom_k;
            }
            pass[i] = f64::from(draw.outcome == Outcome::Pass);
            if i == 0 {
                draws.push(draw);
            }
        }
        peaks.push(peak);
        headrooms.push(headroom);
        passes.push(pass);
    }
    Ok(YieldReport {
        name: name.into(),
        config,
        cutoff_c,
        rates: rates(&draws),
        distribution: distribution(&draws),
        draws,
        peak_indices: sobol::indices(&peaks)?,
        headroom_indices: sobol::indices(&headrooms)?,
        pass_indices: sobol::indices(&passes)?,
    })
}

/// Analyze three simulator benchmarks and the stressed stack with common draws.
pub fn spatial_thermal_yield_suite(config: YieldConfig) -> Result<Vec<YieldReport>, String> {
    [
        ("planar_2lal_pair", benchmarks::planar_2lal_pair()),
        (
            "stacked_3d_hybrid_4island",
            benchmarks::stacked_3d_hybrid_4island(),
        ),
        ("photonic_wdm_spine", benchmarks::photonic_wdm_spine()),
        (
            "stressed_3d_near_bifurcation",
            stressed_3d_near_bifurcation(),
        ),
    ]
    .into_iter()
    .map(|(name, t)| analyze_yield(name, &t, config))
    .collect()
}

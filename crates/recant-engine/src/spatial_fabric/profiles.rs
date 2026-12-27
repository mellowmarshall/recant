//! Clock-ratio torture profiles, canonical workload wiring, and invariant
//! checkers shared by the 4-link comparison and stall-invariance suites.

use recant_workloads::fft::Cq15;

use crate::gals_exec::{GalsState, IslandClock};
use crate::hetero_bridge::{IslandSpec, IslandTech};
use crate::hetero_kernels::{self as kernels, Workload};

use super::exec::SpatialFabricExecutor;
use super::horizon::SpatialRunStats;
use super::{SpatialChannel, SpatialLinkKind, SpatialLinkSpec};

/// FIFO credit depths exercised across every clock ratio and link kind.
pub const TORTURE_DEPTHS: [usize; 5] = [1, 2, 4, 8, 16];

/// One clock-ratio profile alternating across adjacent islands in a pipeline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TortureClockProfile {
    /// Deterministic machine-readable profile key.
    pub name: &'static str,
    /// Clock assigned to even-indexed islands.
    pub clock_a: IslandClock,
    /// Clock assigned to odd-indexed islands.
    pub clock_b: IslandClock,
}

/// Eight clock profiles spanning matched, harmonic, phase-offset, and prime ratios.
pub const TORTURE_CLOCK_PROFILES: [TortureClockProfile; 8] = [
    TortureClockProfile {
        name: "matched_200_200",
        clock_a: IslandClock {
            period_ps: 200,
            phase_ps: 0,
        },
        clock_b: IslandClock {
            period_ps: 200,
            phase_ps: 0,
        },
    },
    TortureClockProfile {
        name: "harmonic_200_100",
        clock_a: IslandClock {
            period_ps: 200,
            phase_ps: 0,
        },
        clock_b: IslandClock {
            period_ps: 100,
            phase_ps: 0,
        },
    },
    TortureClockProfile {
        name: "harmonic_60_180",
        clock_a: IslandClock {
            period_ps: 60,
            phase_ps: 0,
        },
        clock_b: IslandClock {
            period_ps: 180,
            phase_ps: 0,
        },
    },
    TortureClockProfile {
        name: "phase_200_200_p37",
        clock_a: IslandClock {
            period_ps: 200,
            phase_ps: 0,
        },
        clock_b: IslandClock {
            period_ps: 200,
            phase_ps: 37,
        },
    },
    TortureClockProfile {
        name: "prime_100_137",
        clock_a: IslandClock {
            period_ps: 100,
            phase_ps: 0,
        },
        clock_b: IslandClock {
            period_ps: 137,
            phase_ps: 11,
        },
    },
    TortureClockProfile {
        name: "prime_173_211",
        clock_a: IslandClock {
            period_ps: 173,
            phase_ps: 7,
        },
        clock_b: IslandClock {
            period_ps: 211,
            phase_ps: 29,
        },
    },
    TortureClockProfile {
        name: "prime_101_149",
        clock_a: IslandClock {
            period_ps: 101,
            phase_ps: 13,
        },
        clock_b: IslandClock {
            period_ps: 149,
            phase_ps: 5,
        },
    },
    TortureClockProfile {
        name: "prime_83_199",
        clock_a: IslandClock {
            period_ps: 83,
            phase_ps: 19,
        },
        clock_b: IslandClock {
            period_ps: 199,
            phase_ps: 41,
        },
    },
];

pub(crate) fn canonical_workloads() -> Result<Vec<Workload>, String> {
    let fft_input = std::array::from_fn(|i| Cq15 {
        re: (i as i16 - 3) * 1000,
        im: if i % 2 == 0 { 500 } else { -500 } * i as i16,
    });
    Ok(vec![
        kernels::fft8(fft_input)?,
        kernels::fir()?,
        kernels::feistel()?,
        kernels::mixed()?,
    ])
}

fn link_spec_for_config(kind: SpatialLinkKind, depth: usize, torture: bool) -> SpatialLinkSpec {
    let mut spec = SpatialLinkSpec::default_for(kind, depth);
    if torture
        && let SpatialLinkSpec::OpticalWdm {
            wavelength_lanes, ..
        } = &mut spec
    {
        *wavelength_lanes = depth.min(8);
    }
    spec
}

pub(crate) fn build_workload_fabric(
    work: &Workload,
    kind: SpatialLinkKind,
    depth: usize,
    clocks: Option<TortureClockProfile>,
    torture: bool,
) -> Result<(SpatialFabricExecutor, Vec<IslandTech>, usize), String> {
    let input = kernels::host(&work.input, true);
    let output = kernels::host(&work.input, false);
    let stages: Vec<_> = std::iter::once(&input)
        .chain(&work.stages)
        .chain([&output])
        .collect();
    let techs: Vec<IslandTech> = stages
        .iter()
        .map(|s| {
            if kind == SpatialLinkKind::OpticalWdm && s.optical {
                IslandTech::PhotonicMzi
            } else {
                IslandTech::Adiabatic2Lal
            }
        })
        .collect();
    let specs_and_plans: Vec<(IslandSpec, crate::kernels::Plan)> = stages
        .iter()
        .zip(&techs)
        .enumerate()
        .map(|(idx, (stage, &tech))| {
            let mut spec = tech.island(format!("s{idx}:{}", stage.name));
            if let Some(profile) = clocks {
                spec.clock = if idx % 2 == 0 {
                    profile.clock_a
                } else {
                    profile.clock_b
                };
            }
            (spec, stage.plan.clone())
        })
        .collect();
    let link_spec = link_spec_for_config(kind, depth, torture);
    let mut channels = Vec::new();
    for (i, pair) in stages.windows(2).enumerate() {
        for (&from, &to) in pair[0].ports.iter().zip(&pair[1].ports) {
            channels.push(SpatialChannel {
                from: (i, from),
                to: (i + 1, to),
                spec: link_spec,
            });
        }
    }
    let channel_count = channels.len();
    let exec = SpatialFabricExecutor::new(specs_and_plans, &channels).map_err(|e| e.to_string())?;
    Ok((exec, techs, channel_count))
}

pub(crate) fn expected_boundary_counts(
    kind: SpatialLinkKind,
    techs: &[IslandTech],
    words_per_crossing: u64,
) -> (u128, u128) {
    if kind != SpatialLinkKind::OpticalWdm {
        return (0, 0);
    }
    let mut eo = 0u128;
    let mut oe = 0u128;
    let w = u128::from(words_per_crossing);
    for pair in techs.windows(2) {
        match (
            pair[0] == IslandTech::PhotonicMzi,
            pair[1] == IslandTech::PhotonicMzi,
        ) {
            (true, true) => {}
            (false, true) => eo += w,
            (true, false) => oe += w,
            (false, false) => {
                eo += w;
                oe += w;
            }
        }
    }
    (eo, oe)
}

pub(crate) fn check_energy_and_eoe(
    label: &str,
    run: &SpatialRunStats,
    expected_internal_words: u64,
    expected_eo: u128,
    expected_oe: u128,
) -> Result<(), String> {
    if run.internal_words != expected_internal_words || run.internal_burn != 0 {
        return Err(format!(
            "{label}: internal word or burn accounting mismatch"
        ));
    }
    if run.eo_events != expected_eo || run.oe_events != expected_oe {
        return Err(format!(
            "{label}: EOE mismatch (got {}/{}, want {expected_eo}/{expected_oe})",
            run.eo_events, run.oe_events
        ));
    }
    let expected_total = run.compute_pj + run.transport_pj + run.conversion_pj;
    if (run.total_pj - expected_total).abs() > 1e-9 {
        return Err(format!("{label}: energy conservation mismatch"));
    }
    for link in &run.links {
        if (link.traffic.energy_pj - (link.transport_pj + link.conversion_pj)).abs() > 1e-9 {
            return Err(format!("{label}: per-link energy sum mismatch"));
        }
    }
    Ok(())
}

pub(crate) fn check_forward_state(
    work: &Workload,
    initial: &GalsState,
    end: &GalsState,
) -> Result<Vec<u32>, String> {
    let sink = end.islands.len() - 1;
    if end.channels.iter().any(|q| !q.is_empty())
        || end.islands.iter().enumerate().any(|(i, state)| {
            state.inputs.iter().any(|p| !p.is_empty())
                || state.latches != initial.islands[i].latches
                || state.outputs.iter().enumerate().any(|(p, actual)| {
                    if i == sink && p < work.reference.len() {
                        actual != &work.reference[p]
                    } else {
                        !actual.is_empty()
                    }
                })
        })
    {
        return Err(format!("{}: forward output or drain mismatch", work.name));
    }
    Ok(end.islands[sink]
        .outputs
        .iter()
        .flatten()
        .copied()
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gals_exec::Dir;

    #[test]
    fn reject_single_bit_forward_drift_and_nonzero_internal_burn() {
        let mut work = kernels::mixed().unwrap();
        let (mut exec, techs, _) =
            build_workload_fabric(&work, SpatialLinkKind::OpticalWdm, 2, None, false).unwrap();
        let initial = exec.state();
        exec.run(Dir::Forward, 100_000).unwrap();
        let mut run = exec.stats();
        let (eo, oe) = expected_boundary_counts(SpatialLinkKind::OpticalWdm, &techs, 4);
        check_energy_and_eoe(work.name, &run, 20, eo, oe).unwrap();
        run.internal_burn = 1;
        assert!(check_energy_and_eoe(work.name, &run, 20, eo, oe).is_err());
        run.internal_burn = 0;
        assert!(check_energy_and_eoe(work.name, &run, 20, eo + 1, oe).is_err());
        work.reference[0][0] ^= 1;
        assert!(check_forward_state(&work, &initial, &exec.state()).is_err());
    }
}

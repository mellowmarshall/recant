//! Real, small inputs through the public engine and simulator entry points.

use std::f64::consts::{FRAC_PI_2, PI};

use recant_engine::gals_exec::IslandClock;
use recant_engine::gals_fft_demo::{Fft8Demo, FftMode};
use recant_engine::gals_wdm::InterconnectSpec::*;
use recant_engine::hybrid_partition::*;
use recant_sim::optical_budget::ModulatorTech;
use recant_sim::optical_yield::{YieldConfig, YieldPoint, sweep_optical_yield};
use recant_sim::photonic_mesh::PhotonicMesh;
use recant_sim::tank_transient::*;

pub const HOSTILE: &str = "<>&\"'\0\x1b</template><script>α</script>\u{fffe}\u{ffff}\\";
pub const BUDGET: u64 = 250_000;

pub fn fft() -> Fft8Demo {
    let source = include_str!("../../../../../spec/lang/examples/scoped/fft8_q15.rc");
    let ast = recant_syntax::parse_checked(source).unwrap();
    let mir = recant_mir::lower::lower(&ast).unwrap();
    let checked = recant_mir::wf::check(&mir).unwrap();
    let case = recant_ast::runs::runs(source).unwrap().remove(0);
    Fft8Demo::compile(&checked, &[case.start[..16].try_into().unwrap()]).unwrap()
}

pub fn modes() -> [FftMode; 3] {
    let clock = IslandClock {
        period_ps: 200,
        phase_ps: 0,
    };
    let clocks = [
        clock,
        IslandClock {
            period_ps: 300,
            phase_ps: 17,
        },
    ];
    [
        FftMode {
            name: "Lockstep".into(),
            clocks: [clock; 2],
            link: SynchronousWire,
        },
        FftMode {
            name: "RTWO SerDes".into(),
            clocks,
            link: RtwoGalsSerDes {
                flight_time_ps: 1250,
                serdes_pj_per_bit: 0.5,
                fifo_depth_words: 1,
            },
        },
        FftMode {
            name: "WDM microcomb".into(),
            clocks,
            link: WdmMicrocombLink {
                wavelength_lanes: 8,
                flight_time_ps: 1700,
                laser_comb_pj_per_bit: 0.125,
                eoe_tx_rx_pj_per_bit: 0.25,
                fifo_depth_words: 4,
            },
        },
    ]
}

pub fn burst(family: ClockFamily, cycles: usize) -> (TankTransientReport, Vec<TankSample>) {
    let mut cfg = TankTransientConfig {
        family,
        cycles,
        load_modulation_frac: 0.015,
        jitter_rms_s: 25e-12,
        seed: 709,
        ..Default::default()
    };
    cfg.dt_s = cfg.freq_hz.recip() / 128.0;
    let mut samples = Vec::new();
    let report = simulate_with_samples(&cfg, |s| samples.push(s)).unwrap();
    (report, samples)
}

pub fn sweep() -> Vec<YieldPoint> {
    let configs = [0.25, 0.0, 0.04, 0.10].map(|sigma_phase_rad| YieldConfig {
        seed: 2533,
        samples: 64,
        sigma_phase_rad,
        sigma_kappa: 0.01,
        phase_dac_bits: 12,
        delta_temp_k: 0.0,
        trim_w_per_pi: 0.015,
        tech: ModulatorTech::ThermoOpticSi,
        f_sym_hz: 25e9,
    });
    [8, 4]
        .into_iter()
        .flat_map(|depth| {
            let mesh = PhotonicMesh::clements_dual_rail(4, depth, FRAC_PI_2, PI, false).unwrap();
            sweep_optical_yield(&mesh, &configs).unwrap()
        })
        .collect()
}

pub fn partition(linear: bool) -> HybridPartitionReport {
    use StageKind::*;
    let middle = if linear { WalshHadamard } else { ControlBranch };
    let stages = [ButterflyFft, middle, BitPermutation]
        .into_iter()
        .map(|kind| StageSpec {
            name: format!("{kind:?}"),
            kind,
        })
        .collect();
    solve_optimal_partition(&PipelineSpec {
        stages,
        f_sym_hz: 25e9,
        overhead: EoeOverhead {
            e_to_o_energy_j: 2e-13,
            o_to_e_energy_j: 4e-13,
            e_to_o_latency_s: 1e-10,
            o_to_e_latency_s: 3e-10,
            ..Default::default()
        },
        host_entry: true,
        host_exit: true,
        objective: PartitionObjective::MinLatency,
        max_latency_s: None,
        min_cumulative_fidelity: None,
    })
    .unwrap()
}

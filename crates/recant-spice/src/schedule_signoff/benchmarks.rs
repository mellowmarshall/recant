//! Canonical post-layout schedule comparison benchmarks covering 4-phase 2LAL,
//! 8-phase S2LAL, and Edition `"2028"` cross-island vertical hybrid-bond
//! resonant clock coupling.

use super::model::{
    ClockFamily, HTreeSpec, HybridBondBridgeSpec, ResonantTankSpec, ScheduleCandidate,
    ScheduleKind, SignoffBenchmark,
};

const NOMINAL_VDD_V: f64 = 0.70;
const NOMINAL_FREQ_HZ: f64 = 25.0e6;
const NOMINAL_Q_TANK: f64 = 45.0;
const NOMINAL_R_SWITCH_OHM: f64 = 120.0;
const DEFAULT_HTREE_STAGES: usize = 4;
const DEFAULT_SIM_CYCLES: usize = 20;
const DEFAULT_WINDOW_CYCLES: usize = 4;
const DEFAULT_STEPS_PER_CYCLE: usize = 256;

/// Placed `ripple_carry_adder` on a 4-phase 2LAL resonant clock tank and
/// 4-stage distributed RC H-tree (`Unbalanced`, `PhaseBalanced`, `WorstSkew`).
pub fn ripple_carry_adder_2lal() -> SignoffBenchmark {
    let htree = HTreeSpec {
        stages: DEFAULT_HTREE_STAGES,
        r_tree_ohm: 220.0,
        c_wire_f: 0.80e-12,
    };
    let tank = ResonantTankSpec::tuned(
        NOMINAL_FREQ_HZ,
        NOMINAL_VDD_V,
        24.0e-12,
        htree.c_wire_f,
        1.60e-12,
        NOMINAL_Q_TANK,
        NOMINAL_R_SWITCH_OHM,
    )
    .expect("canonical ripple_carry_adder_2lal tank");

    SignoffBenchmark {
        id: "ripple_carry_adder_2lal".into(),
        kernel: "ripple_carry_adder".into(),
        edition: "2026".into(),
        family: ClockFamily::Lal2,
        tank,
        htree,
        hybrid_bridge: None,
        candidates: vec![
            ScheduleCandidate {
                name: "unbalanced".into(),
                kind: ScheduleKind::Unbalanced,
                c_phase_f: vec![2.30e-12, 0.90e-12, 2.10e-12, 1.10e-12],
                secondary_c_phase_f: Vec::new(),
            },
            ScheduleCandidate {
                name: "phase_balanced".into(),
                kind: ScheduleKind::PhaseBalanced,
                c_phase_f: vec![1.60e-12, 1.60e-12, 1.60e-12, 1.60e-12],
                secondary_c_phase_f: Vec::new(),
            },
            ScheduleCandidate {
                name: "worst_skew".into(),
                kind: ScheduleKind::WorstSkew,
                c_phase_f: vec![2.80e-12, 0.40e-12, 2.50e-12, 0.70e-12],
                secondary_c_phase_f: Vec::new(),
            },
        ],
        sim_cycles: DEFAULT_SIM_CYCLES,
        steady_window_cycles: DEFAULT_WINDOW_CYCLES,
        steps_per_cycle: DEFAULT_STEPS_PER_CYCLE,
    }
}

/// Placed `fft8_q15_butterfly` on a 4-phase 2LAL resonant clock tank and
/// 4-stage distributed RC H-tree (`Unbalanced`, `PhaseBalanced`, `WorstSkew`).
pub fn fft8_q15_butterfly_2lal() -> SignoffBenchmark {
    let htree = HTreeSpec {
        stages: DEFAULT_HTREE_STAGES,
        r_tree_ohm: 240.0,
        c_wire_f: 1.00e-12,
    };
    let tank = ResonantTankSpec::tuned(
        NOMINAL_FREQ_HZ,
        NOMINAL_VDD_V,
        32.0e-12,
        htree.c_wire_f,
        2.40e-12,
        NOMINAL_Q_TANK,
        NOMINAL_R_SWITCH_OHM,
    )
    .expect("canonical fft8_q15_butterfly_2lal tank");

    SignoffBenchmark {
        id: "fft8_q15_butterfly_2lal".into(),
        kernel: "fft8_q15_butterfly".into(),
        edition: "2026".into(),
        family: ClockFamily::Lal2,
        tank,
        htree,
        hybrid_bridge: None,
        candidates: vec![
            ScheduleCandidate {
                name: "unbalanced".into(),
                kind: ScheduleKind::Unbalanced,
                c_phase_f: vec![3.40e-12, 1.40e-12, 3.10e-12, 1.70e-12],
                secondary_c_phase_f: Vec::new(),
            },
            ScheduleCandidate {
                name: "phase_balanced".into(),
                kind: ScheduleKind::PhaseBalanced,
                c_phase_f: vec![2.40e-12, 2.40e-12, 2.40e-12, 2.40e-12],
                secondary_c_phase_f: Vec::new(),
            },
            ScheduleCandidate {
                name: "worst_skew".into(),
                kind: ScheduleKind::WorstSkew,
                c_phase_f: vec![4.00e-12, 0.80e-12, 3.60e-12, 1.20e-12],
                secondary_c_phase_f: Vec::new(),
            },
        ],
        sim_cycles: DEFAULT_SIM_CYCLES,
        steady_window_cycles: DEFAULT_WINDOW_CYCLES,
        steps_per_cycle: DEFAULT_STEPS_PER_CYCLE,
    }
}

/// Placed `fft8_q15_butterfly` on an 8-phase S2LAL resonant clock tank and
/// 4-stage distributed RC H-tree (`Unbalanced`, `PhaseBalanced`, `WorstSkew`).
pub fn fft8_q15_butterfly_s2lal() -> SignoffBenchmark {
    let htree = HTreeSpec {
        stages: DEFAULT_HTREE_STAGES,
        r_tree_ohm: 210.0,
        c_wire_f: 0.70e-12,
    };
    let tank = ResonantTankSpec::tuned(
        NOMINAL_FREQ_HZ,
        NOMINAL_VDD_V,
        22.0e-12,
        htree.c_wire_f,
        1.50e-12,
        NOMINAL_Q_TANK,
        NOMINAL_R_SWITCH_OHM,
    )
    .expect("canonical fft8_q15_butterfly_s2lal tank");

    SignoffBenchmark {
        id: "fft8_q15_butterfly_s2lal".into(),
        kernel: "fft8_q15_butterfly".into(),
        edition: "2026".into(),
        family: ClockFamily::S2lal,
        tank,
        htree,
        hybrid_bridge: None,
        candidates: vec![
            ScheduleCandidate {
                name: "unbalanced".into(),
                kind: ScheduleKind::Unbalanced,
                c_phase_f: vec![
                    2.20e-12, 0.80e-12, 2.10e-12, 0.90e-12, 1.90e-12, 1.10e-12, 2.00e-12, 1.00e-12,
                ],
                secondary_c_phase_f: Vec::new(),
            },
            ScheduleCandidate {
                name: "phase_balanced".into(),
                kind: ScheduleKind::PhaseBalanced,
                c_phase_f: vec![1.50e-12; 8],
                secondary_c_phase_f: Vec::new(),
            },
            ScheduleCandidate {
                name: "worst_skew".into(),
                kind: ScheduleKind::WorstSkew,
                c_phase_f: vec![
                    2.60e-12, 0.40e-12, 2.50e-12, 0.50e-12, 2.30e-12, 0.70e-12, 2.40e-12, 0.60e-12,
                ],
                secondary_c_phase_f: Vec::new(),
            },
        ],
        sim_cycles: DEFAULT_SIM_CYCLES,
        steady_window_cycles: DEFAULT_WINDOW_CYCLES,
        steps_per_cycle: DEFAULT_STEPS_PER_CYCLE,
    }
}

/// Edition `"2028"` two-island 4-phase 2LAL + 8-phase S2LAL cross-island resonant
/// clock coupling joined through extracted vertical Cu-Cu hybrid-bond RC bridges.
pub fn multi_island_hybrid_bond() -> SignoffBenchmark {
    let primary_htree = HTreeSpec {
        stages: DEFAULT_HTREE_STAGES,
        r_tree_ohm: 220.0,
        c_wire_f: 0.80e-12,
    };
    let primary_tank = ResonantTankSpec::tuned(
        NOMINAL_FREQ_HZ,
        NOMINAL_VDD_V,
        28.0e-12,
        primary_htree.c_wire_f,
        2.00e-12,
        NOMINAL_Q_TANK,
        NOMINAL_R_SWITCH_OHM,
    )
    .expect("canonical multi_island_hybrid_bond primary tank");

    let secondary_htree = HTreeSpec {
        stages: DEFAULT_HTREE_STAGES,
        r_tree_ohm: 210.0,
        c_wire_f: 0.70e-12,
    };
    let secondary_tank = ResonantTankSpec::tuned(
        NOMINAL_FREQ_HZ,
        NOMINAL_VDD_V,
        22.0e-12,
        secondary_htree.c_wire_f,
        1.50e-12,
        NOMINAL_Q_TANK,
        NOMINAL_R_SWITCH_OHM,
    )
    .expect("canonical multi_island_hybrid_bond secondary tank");

    let bridge = HybridBondBridgeSpec {
        r_bridge_ohm: 96.8,
        c_bridge_f: 24.0e-15,
        secondary_family: ClockFamily::S2lal,
        secondary_tank,
        secondary_htree,
    };

    SignoffBenchmark {
        id: "multi_island_hybrid_bond".into(),
        kernel: "multi_island_hybrid_bond".into(),
        edition: "2028".into(),
        family: ClockFamily::Lal2,
        tank: primary_tank,
        htree: primary_htree,
        hybrid_bridge: Some(bridge),
        candidates: vec![
            ScheduleCandidate {
                name: "unbalanced".into(),
                kind: ScheduleKind::Unbalanced,
                c_phase_f: vec![2.80e-12, 1.20e-12, 2.60e-12, 1.40e-12],
                secondary_c_phase_f: vec![
                    2.20e-12, 0.80e-12, 2.00e-12, 1.00e-12, 2.10e-12, 0.90e-12, 1.90e-12, 1.10e-12,
                ],
            },
            ScheduleCandidate {
                name: "phase_balanced".into(),
                kind: ScheduleKind::PhaseBalanced,
                c_phase_f: vec![2.00e-12; 4],
                secondary_c_phase_f: vec![1.50e-12; 8],
            },
            ScheduleCandidate {
                name: "worst_skew".into(),
                kind: ScheduleKind::WorstSkew,
                c_phase_f: vec![3.30e-12, 0.70e-12, 3.00e-12, 1.00e-12],
                secondary_c_phase_f: vec![
                    2.50e-12, 0.50e-12, 2.40e-12, 0.60e-12, 2.30e-12, 0.70e-12, 2.20e-12, 0.80e-12,
                ],
            },
        ],
        sim_cycles: DEFAULT_SIM_CYCLES,
        steady_window_cycles: DEFAULT_WINDOW_CYCLES,
        steps_per_cycle: DEFAULT_STEPS_PER_CYCLE,
    }
}

/// All four canonical post-layout schedule comparison benchmarks in deterministic order.
pub fn canonical_benchmarks() -> Vec<SignoffBenchmark> {
    vec![
        ripple_carry_adder_2lal(),
        fft8_q15_butterfly_2lal(),
        fft8_q15_butterfly_s2lal(),
        multi_island_hybrid_bond(),
    ]
}

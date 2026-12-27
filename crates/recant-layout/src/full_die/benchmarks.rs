#![doc = "Illustrative schedule loads in fF per tap. Both assignments conserve total pin load."]

use super::{FullDieSpec, IslandProfile, UmRect};
use crate::island_floorplan::Edge::{East, West};
use crate::island_floorplan::benchmarks::{self, Benchmark};

pub(crate) fn profile(design: Benchmark, means: &[f64]) -> FullDieSpec {
    let profiles = design
        .islands
        .iter()
        .zip(means)
        .map(|(s, &mean)| {
            let offsets = [-1.0, 0.5, 1.0, -0.5];
            let unbalanced_ff = (0..s.phase_count).map(|p| mean + offsets[p % 4]).collect();
            let hot = UmRect {
                x0: 80.,
                y0: 60.,
                x1: 160.,
                y1: 140.,
            };
            (
                s.name.clone(),
                IslandProfile {
                    unbalanced_ff,
                    phase_balanced_ff: vec![mean; s.phase_count],
                    hotspots_um: vec![hot],
                },
            )
        })
        .collect();
    FullDieSpec {
        design,
        profiles,
        photonic: Default::default(),
        clearances: Default::default(),
    }
}

/// Two four-phase slices connected by the carry bus.
pub fn adder() -> FullDieSpec {
    let mut b = Benchmark::new("adder", 2, &["low", "high"]);
    b.islands[1].phase_count = 4;
    b.connect("carry", (0, East, 100), (1, West, 100));
    profile(b, &[6., 7.])
}

/// Two butterfly lanes per stage boundary and the feedback bus.
pub fn fft8_q15() -> FullDieSpec {
    profile(benchmarks::fft8_q15(), &[8., 10., 8., 12.])
}

/// Four-phase input and output surrounding an eight-phase compute island.
pub fn hetero_pipeline() -> FullDieSpec {
    let mut b = Benchmark::new("hetero_pipeline", 3, &["decode", "compute", "encode"]);
    b.islands[1].width_um = 280;
    b.connect("operands", (0, East, 60), (1, West, 140));
    b.connect("result", (1, East, 100), (2, West, 100));
    profile(b, &[5., 11., 6.])
}

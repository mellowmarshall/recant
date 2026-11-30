//! The cores the flow builds, each with its top module, its parameters
//! and its firmware images.
//!
//! - Baseline A (#22): PicoRV32, RV32IM, one memory port, the firmware
//!   built for plain RV32IM.
//! - Baseline B (#49): OpenHW CV32E40P v2 with the CORE-V extensions
//!   (`COREV_PULP=1`), no FPU and no cluster interface, in the wrapper of
//!   [`crate::cv32_wrap`] (Harvard OBI instruction and data ports). It
//!   runs two images: B-simd, the firmware with the `xcv` feature (the
//!   CORE-V SIMD kernels of `recant_workloads::xcv`), and B-scalar, the
//!   same RV32IM image as Baseline A, which is the comparison.

/// A core of the flow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Core {
    /// YosysHQ PicoRV32 (Baseline A).
    PicoRV32,
    /// OpenHW CV32E40P v2, `COREV_PULP=1` (Baseline B).
    Cv32e40p,
}

/// The cores, in report order.
pub const CORES: [Core; 2] = [Core::PicoRV32, Core::Cv32e40p];

/// PicoRV32 parameters, RV32IM with the smallest reasonable options. The
/// rest keep their defaults: all 32 registers, dual-port register file,
/// two-stage shifter, sequential multiplier (`picorv32_pcpi_mul`) and
/// divider, no compressed ISA, no PCPI port, no IRQs. The counters are
/// off (the run counts instructions in simulation instead), and so are
/// the misalignment and illegal-instruction traps.
pub const PICORV32_PARAMS: [(&str, u32); 6] = [
    ("ENABLE_COUNTERS", 0),
    ("ENABLE_COUNTERS64", 0),
    ("CATCH_MISALIGN", 0),
    ("CATCH_ILLINSN", 0),
    ("ENABLE_MUL", 1),
    ("ENABLE_DIV", 1),
];

/// CV32E40P parameters: the CORE-V ISA extensions (hardware loops,
/// post-increment loads and stores, SIMD, MAC, bit manipulation) without
/// `cv.elw` and the cluster interface, and no FPU. The rest keep their
/// defaults (no `Zfinx`, one performance counter).
pub const CV32E40P_PARAMS: [(&str, u32); 3] = [("COREV_PULP", 1), ("COREV_CLUSTER", 0), ("FPU", 0)];

/// A firmware image of a core: its directory in the core's work
/// directory and the firmware crate's features it is built with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image {
    /// The directory (`fw` for the scalar image).
    pub dir: &'static str,
    /// The firmware's Cargo features.
    pub features: &'static [&'static str],
}

/// The RV32IM image: every kernel as plain Rust.
pub const SCALAR: Image = Image {
    dir: "fw",
    features: &[],
};

/// The CORE-V image: the firmware's `xcv` feature, the SIMD kernels.
pub const SIMD: Image = Image {
    dir: "fw_b",
    features: &["xcv"],
};

/// The workloads whose kernels have CORE-V SIMD paths
/// (`recant_workloads::xcv`): Baseline B's suite.
pub const SIMD_WORKLOADS: [&str; 5] = ["fir", "fft", "qgemm", "qcnn", "qcnn_im2col"];

impl Core {
    /// The core's name (its work directory).
    pub fn name(self) -> &'static str {
        match self {
            Core::PicoRV32 => "picorv32",
            Core::Cv32e40p => "cv32e40p",
        }
    }

    /// The core named `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        CORES.into_iter().find(|c| c.name() == name)
    }

    /// The top module of synthesis and of the testbench.
    pub fn top(self) -> &'static str {
        match self {
            Core::PicoRV32 => "picorv32",
            Core::Cv32e40p => crate::cv32_wrap::TOP,
        }
    }

    /// The parameters the top module sets on the core.
    pub fn params(self) -> &'static [(&'static str, u32)] {
        match self {
            Core::PicoRV32 => &PICORV32_PARAMS,
            Core::Cv32e40p => &CV32E40P_PARAMS,
        }
    }

    /// The workloads the flow runs on the core by default: indices of
    /// [`crate::suite::NAMES`]. PicoRV32 runs the whole suite; CV32E40P
    /// the workloads with CORE-V SIMD paths ([`SIMD_WORKLOADS`]).
    pub fn workloads(self) -> Vec<usize> {
        match self {
            Core::PicoRV32 => (0..crate::suite::NAMES.len()).collect(),
            Core::Cv32e40p => SIMD_WORKLOADS
                .iter()
                .filter_map(|&n| crate::workload::index(n))
                .collect(),
        }
    }

    /// The floorplan core utilization (percent) and global placement
    /// density of the core's place and route.
    pub fn floorplan(self) -> (u32, f64) {
        use crate::design;
        match self {
            Core::PicoRV32 => (design::UTILIZATION, design::PLACE_DENSITY),
            Core::Cv32e40p => (design::CV32E40P_UTILIZATION, design::CV32E40P_PLACE_DENSITY),
        }
    }

    /// The firmware images the core runs; the first is its own, the one
    /// every per-workload step measures.
    pub fn images(self) -> &'static [Image] {
        match self {
            Core::PicoRV32 => &[SCALAR],
            Core::Cv32e40p => &[SIMD, SCALAR],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_and_images_start_with_the_cores_own() {
        for c in CORES {
            assert_eq!(Core::from_name(c.name()), Some(c));
            assert!(c.images().contains(&SCALAR), "{c:?}");
        }
        assert_eq!(Core::PicoRV32.images()[0], SCALAR);
        assert_eq!(Core::Cv32e40p.images()[0], SIMD);
        assert_eq!(Core::from_name("ibex"), None);
        assert_eq!(Core::Cv32e40p.workloads().len(), SIMD_WORKLOADS.len());
    }
}

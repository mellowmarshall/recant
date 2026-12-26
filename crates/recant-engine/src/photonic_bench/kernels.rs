//! Four optical modes encode the basis 00, 01, 10, 11. An integer matrix
//! with a shared output scale represents the same map on the reversible array.

use std::f64::consts::{FRAC_PI_2, PI};

use recant_sim::photonic::{MziGate, MziNoiseModel};
use recant_sim::photonic_mesh::{MeshStage, PhotonicMesh};

use crate::apps_vib::reverses;
use crate::kernels::Run;
use crate::kernels::lanes::{self, Lane, TAPS};
use crate::kernels::requant::OUT;
use crate::op::Op;

/// Real orthogonal transforms on a vector of four amplitudes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kernel {
    /// Reverse the two index bits.
    BitPermutation,
    /// Pairwise sum and difference, scaled by 1/√2.
    Haar,
    /// Two levels of Walsh-Hadamard mixing, scaled by 1/2.
    Walsh,
    /// Linear two-bit substitution layer (a, b) → (a, a XOR b) in the mode basis.
    SboxLinear,
    /// Pairwise orthogonal mixing with coefficients 3/5 and 4/5, off the DAC grid.
    RationalButterfly,
}

fn even(left: MziGate, right: MziGate) -> MeshStage {
    MeshStage::new(vec![left, right], vec![])
}

fn odd(theta: f64, phi: f64) -> MeshStage {
    MeshStage::new(vec![MziGate::new(1, 2, theta, phi)], vec![])
}

fn butterfly(theta: f64) -> MeshStage {
    even(
        MziGate::new(0, 1, theta, 0.0),
        MziGate::new(2, 3, theta, 0.0),
    )
}

/// A cross gives iX. Phase -π/2 on its upper input and then upper output
/// gives a real swap. A bar with phi = π/2 supplies that output correction.
fn swap_middle() -> [MeshStage; 3] {
    [
        odd(0.0, -FRAC_PI_2),
        even(MziGate::bar(0, 1), MziGate::bar(2, 3)),
        odd(PI, FRAC_PI_2),
    ]
}

impl Kernel {
    /// Stable report order.
    pub const ALL: [Self; 5] = [
        Self::BitPermutation,
        Self::Haar,
        Self::Walsh,
        Self::SboxLinear,
        Self::RationalButterfly,
    ];

    /// Stable machine-readable identifier.
    pub const fn key(self) -> &'static str {
        match self {
            Self::BitPermutation => "bit_permutation",
            Self::Haar => "haar",
            Self::Walsh => "walsh_hadamard",
            Self::SboxLinear => "sbox_linear",
            Self::RationalButterfly => "rational_butterfly",
        }
    }

    /// Exact integer numerators. Divide all outputs by the norm of one row.
    pub const fn numerators(self) -> [[i32; 4]; 4] {
        match self {
            Self::BitPermutation => [[1, 0, 0, 0], [0, 0, 1, 0], [0, 1, 0, 0], [0, 0, 0, 1]],
            Self::Haar => [[1, 1, 0, 0], [1, -1, 0, 0], [0, 0, 1, 1], [0, 0, 1, -1]],
            Self::Walsh => [[1, 1, 1, 1], [1, -1, 1, -1], [1, 1, -1, -1], [1, -1, -1, 1]],
            Self::SboxLinear => [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 0, 1], [0, 0, 1, 0]],
            Self::RationalButterfly => [[3, 4, 0, 0], [4, -3, 0, 0], [0, 0, 3, 4], [0, 0, 4, -3]],
        }
    }

    /// Shared denominator of the exact integer representation.
    pub fn denominator(self) -> f64 {
        f64::from(self.numerators()[0].iter().map(|v| v * v).sum::<i32>()).sqrt()
    }

    /// Program alternating Clements layers, checking every basis vector
    /// against the digital transform up to a single common optical phase.
    pub fn mesh(self) -> Result<PhotonicMesh, String> {
        let stages = match self {
            Self::BitPermutation => vec![
                even(MziGate::bar(0, 1), MziGate::new(2, 3, PI, FRAC_PI_2)),
                odd(0.0, -FRAC_PI_2),
            ],
            Self::Haar => vec![butterfly(FRAC_PI_2)],
            Self::Walsh => {
                let mut layers = Vec::new();
                for _ in 0..2 {
                    layers.push(butterfly(FRAC_PI_2));
                    layers.extend(swap_middle());
                }
                layers
            }
            Self::SboxLinear => vec![
                even(MziGate::bar(0, 1), MziGate::new(2, 3, 0.0, -FRAC_PI_2)),
                odd(PI, PI),
                even(MziGate::bar(0, 1), MziGate::new(2, 3, PI, FRAC_PI_2)),
            ],
            Self::RationalButterfly => vec![butterfly(2.0 * 0.6_f64.asin())],
        };
        let mesh = PhotonicMesh::new(4, stages).map_err(|e| e.to_string())?;
        let u = mesh
            .transfer_matrix(&MziNoiseModel::ideal())
            .map_err(|e| e.to_string())?;
        let expected = self.numerators();
        let common = u[0][0].scale(1.0 / f64::from(expected[0][0]));
        if (common.norm() * self.denominator() - 1.0).abs() > 1e-12
            || u.iter()
                .flatten()
                .zip(expected.iter().flatten())
                .any(|(&z, &v)| (z - common.scale(f64::from(v))).norm() > 1e-12)
        {
            return Err(format!("{} optical basis mismatch", self.key()));
        }
        Ok(mesh)
    }

    /// Retain the taps, accumulate signed integer numerators on four lanes,
    /// and check a full reverse execution without charging it to the forward run.
    pub(crate) fn execute(self) -> Result<Run, String> {
        let input = [7, -3, 5, 11];
        let matrix = self.numerators();
        let lanes = matrix.map(|row| {
            let mut taps = Vec::new();
            let mut ops = Vec::new();
            for (weight, value) in row.into_iter().zip(input) {
                if weight == 0 {
                    continue;
                }
                let s = TAPS[taps.len()];
                taps.push(value as u32);
                let op = if weight < 0 {
                    Op::Sub { d: OUT, s }
                } else {
                    Op::Add { d: OUT, s }
                };
                ops.extend(std::iter::repeat_n(op, weight.unsigned_abs() as usize));
            }
            Lane {
                taps,
                ops,
                registers: vec![],
            }
        });
        let (actual, run) = lanes::run(&lanes).map_err(|e| format!("{e:?}"))?;
        let expected =
            matrix.map(|row| row.into_iter().zip(input).map(|(x, y)| x * y).sum::<i32>());
        if actual != expected || !reverses(&run) {
            return Err(format!("{} array execution or reversal failed", self.key()));
        }
        Ok(run)
    }
}

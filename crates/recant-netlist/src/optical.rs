#![doc = "Optical/photonic Clements MZI mesh types, reversible bit-level gate IR, and silicon-photonics baseline constants."]

#[doc = "Insertion loss per 2x2 silicon-photonics MZI switch in dB (220 nm SOI at 1550 nm)."]
pub const MZI_LOSS_DB: f64 = 0.2;

#[doc = "Insertion loss per planar silicon waveguide crossing in dB."]
pub const CROSSING_LOSS_DB: f64 = 0.04;

#[doc = "Silicon strip waveguide propagation loss in dB/cm at 1550 nm."]
pub const WAVEGUIDE_LOSS_DB_PER_CM: f64 = 1.5;

#[doc = "Longitudinal pitch per Clements MZI column in cm (200 um stage pitch)."]
pub const MZI_PITCH_CM: f64 = 0.02;

#[doc = "Fail-closed limit on synthesized reversible bit-level gates."]
pub const MAX_OPTICAL_GATES: usize = 200_000;

#[doc = "Fail-closed limit on lowered Clements 2x2 MZI interferometers."]
pub const MAX_OPTICAL_MZIS: usize = 500_000;

#[doc = "A reversible bit-level primitive gate (or explicit O-E-O absorption for `burn`)."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevGate {
    #[doc = "Single-bit NOT on dual-rail bit `target`."]
    Not {
        #[doc = "Target logical bit index."]
        target: usize,
    },
    #[doc = "Unconditional dual-rail bit SWAP between `a` and `b`."]
    Swap {
        #[doc = "First logical bit index."]
        a: usize,
        #[doc = "Second logical bit index."]
        b: usize,
    },
    #[doc = "Controlled-NOT flipping `target` when `control` is 1."]
    Cnot {
        #[doc = "Control logical bit index."]
        control: usize,
        #[doc = "Target logical bit index."]
        target: usize,
    },
    #[doc = "Toffoli (CCNOT) flipping `target` when both `control1` and `control2` are 1."]
    Toffoli {
        #[doc = "First control logical bit index."]
        control1: usize,
        #[doc = "Second control logical bit index."]
        control2: usize,
        #[doc = "Target logical bit index."]
        target: usize,
    },
    #[doc = "Fredkin (CSWAP) swapping `a` and `b` when `control` is 1."]
    Fredkin {
        #[doc = "Control logical bit index."]
        control: usize,
        #[doc = "First swapped logical bit index."]
        a: usize,
        #[doc = "Second swapped logical bit index."]
        b: usize,
    },
    #[doc = "Explicit O-E-O optical absorption resetting `target` to logical 0 (`burn`)."]
    OeoAbsorb {
        #[doc = "Absorbed logical bit index."]
        target: usize,
    },
}

#[doc = "Counts of reversible bit-level gates in a synthesized circuit."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RevGateCounts {
    #[doc = "Single-bit NOT gates."]
    pub not: usize,
    #[doc = "Unconditional SWAP gates."]
    pub swap: usize,
    #[doc = "Controlled-NOT (CNOT) gates."]
    pub cnot: usize,
    #[doc = "Toffoli (CCNOT) gates."]
    pub toffoli: usize,
    #[doc = "Fredkin (CSWAP) gates."]
    pub fredkin: usize,
    #[doc = "Explicit O-E-O bit absorptions from `burn`."]
    pub oeo_absorb: usize,
}

impl RevGateCounts {
    #[doc = "Total primitive operations in the circuit."]
    pub fn total(&self) -> usize {
        self.not + self.swap + self.cnot + self.toffoli + self.fredkin + self.oeo_absorb
    }

    pub(crate) fn record(&mut self, gate: RevGate) {
        match gate {
            RevGate::Not { .. } => self.not += 1,
            RevGate::Swap { .. } => self.swap += 1,
            RevGate::Cnot { .. } => self.cnot += 1,
            RevGate::Toffoli { .. } => self.toffoli += 1,
            RevGate::Fredkin { .. } => self.fredkin += 1,
            RevGate::OeoAbsorb { .. } => self.oeo_absorb += 1,
        }
    }
}

#[doc = "A reversible bit-level circuit synthesized prior to Clements MZI mesh lowering."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevCircuit {
    #[doc = "Store variable names in declaration order."]
    pub vars: Vec<String>,
    #[doc = "Word width in bits (`1..=32`)."]
    pub width: usize,
    #[doc = "Store variable indices fixed to 0 at start."]
    pub zero_vars: Vec<usize>,
    #[doc = "Number of primary non-zero data bits."]
    pub data_bits: usize,
    #[doc = "Total ancilla bits (`zero_vars` bits plus internal scratch bits)."]
    pub ancilla_bits: usize,
    #[doc = "Internal scratch ancilla bits uncomputed to 0 by exit."]
    pub scratch_bits: usize,
    #[doc = "Total logical bits (`vars.len() * width + scratch_bits`)."]
    pub total_bits: usize,
    #[doc = "Ordered reversible gate sequence."]
    pub gates: Vec<RevGate>,
    #[doc = "Exact primitive gate counts."]
    pub gate_counts: RevGateCounts,
}

impl RevCircuit {
    #[doc = "Number of logical bits occupied by the program store (`vars.len() * width`)."]
    pub fn store_bits(&self) -> usize {
        self.vars.len() * self.width
    }

    #[doc = "Construct a reversible circuit from declared variables, width, zero ancillas, and gates."]
    pub fn from_gates(
        vars: Vec<String>,
        width: usize,
        zero_vars: Vec<usize>,
        scratch_bits: usize,
        gates: Vec<RevGate>,
    ) -> Result<Self, String> {
        if width == 0 || width > 32 {
            return Err(format!("width {width} is out of range 1..=32"));
        }
        for (idx, &z) in zero_vars.iter().enumerate() {
            if z >= vars.len() {
                return Err(format!(
                    "zero variable index {z} out of range (0..{})",
                    vars.len()
                ));
            }
            if zero_vars[..idx].contains(&z) {
                return Err(format!("duplicate zero variable index {z}"));
            }
        }
        let store_bits = vars.len() * width;
        let zero_bits = zero_vars.len() * width;
        let data_bits = store_bits - zero_bits;
        let ancilla_bits = zero_bits + scratch_bits;
        let total_bits = store_bits + scratch_bits;
        let mut gate_counts = RevGateCounts::default();
        for &g in &gates {
            gate_counts.record(g);
        }
        Ok(Self {
            vars,
            width,
            zero_vars,
            data_bits,
            ancilla_bits,
            scratch_bits,
            total_bits,
            gates,
            gate_counts,
        })
    }
}

#[doc = "Role of a 2x2 Mach-Zehnder Interferometer cell in the Clements mesh."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MziKind {
    #[doc = "Static theta=pi rail swap implementing NOT."]
    Not,
    #[doc = "Static theta=pi dual-rail cross switch implementing SWAP."]
    Swap,
    #[doc = "Electro-optic controlled theta=pi rail swap implementing CNOT."]
    Cnot,
    #[doc = "Electro-optic controlled theta=pi directional coupler implementing Fredkin (CSWAP)."]
    Fredkin,
    #[doc = "Controlled V (theta=pi/2) half-switch in Sleator-Weinfurter Toffoli decomposition."]
    ToffoliV,
    #[doc = "Controlled V-dagger (theta=-pi/2) inverse half-switch in Toffoli decomposition."]
    ToffoliVdag,
    #[doc = "Controlled CNOT (theta=pi) step in Sleator-Weinfurter Toffoli decomposition."]
    ToffoliCnot,
}

impl MziKind {
    #[doc = "Short label for textual and JSON serialization."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Not => "not",
            Self::Swap => "swap",
            Self::Cnot => "cnot",
            Self::Fredkin => "fredkin",
            Self::ToffoliV => "toffoli_v",
            Self::ToffoliVdag => "toffoli_vdag",
            Self::ToffoliCnot => "toffoli_cnot",
        }
    }
}

#[doc = "A single 2x2 Clements Mach-Zehnder Interferometer cell with phase angles `(theta, phi)`."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MziCell {
    #[doc = "Column index in the Clements rectangular mesh."]
    pub column: usize,
    #[doc = "Upper coupled waveguide rail index."]
    pub rail_a: usize,
    #[doc = "Lower coupled waveguide rail index."]
    pub rail_b: usize,
    #[doc = "Optional electro-optic control logical bit (rail `2 * c + 1` drives phase modulation)."]
    pub control: Option<usize>,
    #[doc = "Internal phase-shifter angle theta in radians when active."]
    pub theta: f64,
    #[doc = "External input-arm phase-shifter angle phi in radians."]
    pub phi: f64,
    #[doc = "Originating reversible photonic primitive kind."]
    pub kind: MziKind,
}

#[doc = "An O-E-O optical absorption sink implementing irreversible `burn` on one dual-rail bit."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OeoAbsorber {
    #[doc = "Column index where absorption and fresh |0> re-injection occur."]
    pub column: usize,
    #[doc = "Logical bit index absorbed (rails `2 * bit` and `2 * bit + 1`)."]
    pub bit: usize,
}

#[doc = "One parallel column of disjoint 2x2 MZI cells in the Clements rectangular mesh."]
#[derive(Clone, Debug, PartialEq)]
pub struct ClementsColumn {
    #[doc = "Zero-based column index."]
    pub index: usize,
    #[doc = "2x2 MZI cells executing in parallel during this column."]
    pub mzis: Vec<MziCell>,
    #[doc = "Explicit O-E-O absorbers executing during this column."]
    pub absorbers: Vec<OeoAbsorber>,
    #[doc = "Maximum single-path waveguide crossings introduced by routing in this column."]
    pub crossings: usize,
}

#[doc = "Deterministic physical silicon-photonics metrics for a synthesized Clements MZI mesh."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpticalMetrics {
    #[doc = "Total optical waveguides (`data_waveguides + ancilla_waveguides`)."]
    pub waveguide_count: usize,
    #[doc = "Dual-rail data waveguides (`2 * data_bits`)."]
    pub data_waveguides: usize,
    #[doc = "Dual-rail ancilla waveguides (`2 * ancilla_bits`)."]
    pub ancilla_waveguides: usize,
    #[doc = "Total 2x2 Mach-Zehnder Interferometers."]
    pub mzi_count: usize,
    #[doc = "Total thermo/electro-optic phase shifters (`2 * mzi_count` for `(theta, phi)`)."]
    pub phase_shifter_count: usize,
    #[doc = "Longest cascaded MZI column chain along any waveguide path."]
    pub optical_depth: usize,
    #[doc = "Worst-case planar waveguide crossings traversed by any optical path."]
    pub crossing_count: usize,
    #[doc = "Waveguide propagation loss along the critical optical path in dB."]
    pub waveguide_propagation_db: f64,
    #[doc = "Total worst-case optical insertion loss in dB."]
    pub insertion_loss_db: f64,
    #[doc = "Unrecovered garbage bits (`0` on clean reversible kernels)."]
    pub garbage_bits: usize,
    #[doc = "Explicit O-E-O optical absorption events from `burn` (`0` on clean kernels)."]
    pub oeo_absorptions: usize,
    #[doc = "Reversible gate counts prior to MZI decomposition."]
    pub gate_counts: RevGateCounts,
}

#[doc = "A scheduled Clements rectangular MZI phase-shifter mesh for dual-rail photonic logic."]
#[derive(Clone, Debug, PartialEq)]
pub struct ClementsMesh {
    #[doc = "Store variable names in declaration order."]
    pub vars: Vec<String>,
    #[doc = "Word width in bits (`1..=32`)."]
    pub width: usize,
    #[doc = "Store variable indices fixed to 0 at start."]
    pub zero_vars: Vec<usize>,
    #[doc = "Logical bits in the program store (`vars.len() * width`)."]
    pub store_bits: usize,
    #[doc = "Total logical bits including internal scratch ancillas."]
    pub total_bits: usize,
    #[doc = "Ordered parallel columns of the Clements rectangular mesh."]
    pub columns: Vec<ClementsColumn>,
    #[doc = "Exact physical silicon-photonics metrics."]
    pub metrics: OpticalMetrics,
}

impl ClementsMesh {
    #[doc = "Return true when the mesh has zero garbage bits and zero O-E-O absorptions."]
    pub fn is_zero_garbage(&self) -> bool {
        self.metrics.garbage_bits == 0 && self.metrics.oeo_absorptions == 0
    }

    #[doc = "Word bitmask for this mesh's word width."]
    pub fn mask(&self) -> u32 {
        if self.width >= 32 {
            u32::MAX
        } else {
            (1u32 << self.width) - 1
        }
    }
}

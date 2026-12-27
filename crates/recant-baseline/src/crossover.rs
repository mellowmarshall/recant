#![doc = r"Analytical RV32I CMOS and adiabatic 2LAL crossover estimates.

Each row prices the same forward batch. The independent RV32I scalar
schedule uses shift-and-add multiplication and sign-extended lanes.
We verify its results and the reversible inverse before pricing. Input
generation, validation, memory traffic and control outside the kernel are
excluded. Neither profile is a measured run of the RV32IM firmware.

A stage's CV² is the common energy unit. RV32I pays a flat rate per
instruction cycle. 2LAL pays a holding cost per power-clock cycle plus
RC/T × the issued stage equivalents, including scratch uncomputation.
This is a sensitivity model. It omits clock supply losses, leakage
variation with ramp time and idle functional units. The cycle ratio is
the RV32I to 2LAL clock frequency ratio required to tie elapsed times."]

use recant_spice::tank_schema::{ADDER_SE, MUL_HIGH_SE, PHASES};
use std::fmt::Write;
use std::num::NonZeroU64;

mod run;

#[doc = "Input pairs per row, each containing all lanes of the kernel."]
pub const BATCH: usize = 64;

pub(crate) const PRODUCT_CYCLES: usize = 25_usize.div_ceil(PHASES);

#[doc = "Matched workloads in report order."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kernel {
    #[doc = "Q16.16 lifting step."]
    LiftQ16,
    #[doc = "Q32.32 lifting step."]
    LiftQ32,
    #[doc = "Four 32-bit Haar transforms."]
    Haar4x32,
    #[doc = "Eight 16-bit Haar transforms."]
    Haar8x16,
    #[doc = "Four 32-bit ReLU residual blocks."]
    Residual4x32,
    #[doc = "Eight 16-bit ReLU residual blocks."]
    Residual8x16,
}

#[doc = "All kernels and stable TSV labels."]
pub const KERNELS: [(Kernel, &str); 6] = [
    (Kernel::LiftQ16, "lift_q16.16"),
    (Kernel::LiftQ32, "lift_q32.32"),
    (Kernel::Haar4x32, "haar_4x32"),
    (Kernel::Haar8x16, "haar_8x16"),
    (Kernel::Residual4x32, "residual_4x32"),
    (Kernel::Residual8x16, "residual_8x16"),
];

#[doc = "Illustrative energy assumptions in units of one stage's CV²."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    #[doc = "Positive CMOS cost per RV32I cycle."]
    pub rv32i_cycle: u32,
    #[doc = "2LAL rail holding cost per power-clock cycle."]
    pub hold_cycle: u32,
    #[doc = "Positive ramp dissipation factor RC/T in thousandths."]
    pub rc_over_t_milli: u32,
}

#[doc = "Exact numerator and denominator of an RV32I / 2LAL crossover ratio."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ratio {
    #[doc = "Irreversible CMOS total."]
    pub rv32i: u64,
    #[doc = "Adiabatic total."]
    pub lal2: NonZeroU64,
}

impl Ratio {
    #[doc = "Ratio in parts per million, truncated only for display. Unity is 1,000,000."]
    pub fn ppm(self) -> u128 {
        u128::from(self.rv32i) * 1_000_000 / u128::from(self.lal2.get())
    }
}

#[doc = "Analytical totals for a verified forward batch."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Comparison {
    #[doc = "Workload run on both profiles."]
    pub kernel: Kernel,
    #[doc = "LCG seed for the batch."]
    pub seed: u32,
    #[doc = "Assumptions used for the energy totals."]
    pub profile: Profile,
    #[doc = "Instruction cycles over power-clock cycles."]
    pub cycles: Ratio,
    #[doc = "Energies in thousandths of a stage CV²."]
    pub energy_milli_cv2: Ratio,
    #[doc = "Issued 2LAL stage equivalents, including scratch cleanup."]
    pub stages: u64,
    #[doc = "Largest positive integral RC/T in thousandths where 2LAL costs at most CMOS."]
    pub max_rc_over_t_milli: Option<u64>,
}

#[doc = r"One serial 32-bit 2LAL datapath with independent halfword lanes.
An adder or wire/logic pass takes one cycle. A full 32×32 product uses
the high multiplier's stage budget and 25 ticks (partial products, eight
two-level reductions, seven adder levels and one output XOR). For Q32.32,
four products give the high and low halves and two cross terms, each
added across three words. Round with one carry chain and accumulate with
another. Undo the rounding, cross terms and products to clear scratch.

Each packed channel occupies four words. Per word, Haar uses two adders and a wired
half shift. Residual uses two adders and two sign masks (two levels per
bit). Each temporary shift or mask is also uncomputed."]
fn lal2_pass(kernel: Kernel) -> (u64, u64) {
    let (products, adds, logic, logic_stages) = match kernel {
        Kernel::LiftQ16 | Kernel::LiftQ32 => {
            let words = if kernel == Kernel::LiftQ16 { 1 } else { 2 };
            let cross_adds = if words == 1 { 0 } else { 6 };
            (2 * words * words, words + 2 * (words + cross_adds), 0, 0)
        }
        Kernel::Haar4x32 | Kernel::Haar8x16 => (0, 4 * 2, 4 * 2, 32),
        Kernel::Residual4x32 | Kernel::Residual8x16 => (0, 4 * 2, 4 * 4, 64),
    };
    let cycles = products * PRODUCT_CYCLES as u64 + adds + logic;
    let stages = products * MUL_HIGH_SE + adds * ADDER_SE + logic * logic_stages;
    (cycles, stages)
}

#[doc = "Run the kernel, verify both directions and price its forward pass."]
pub fn compare(kernel: Kernel, seed: u32, profile: Profile) -> Result<Comparison, String> {
    if profile.rv32i_cycle == 0 || profile.rc_over_t_milli == 0 {
        return Err("RV32I cycle cost and RC/T must be positive".into());
    }
    let (cycles_per_pair, stages_per_pair) = lal2_pass(kernel);
    let cycles = Ratio {
        rv32i: run::rv32i_cycles(kernel, seed)?,
        lal2: NonZeroU64::new(cycles_per_pair * BATCH as u64).expect("every kernel issues work"),
    };
    let stages = stages_per_pair * BATCH as u64;
    let hold = cycles.lal2.get() * u64::from(profile.hold_cycle) * 1000;
    let energy_milli_cv2 = Ratio {
        rv32i: cycles.rv32i * u64::from(profile.rv32i_cycle) * 1000,
        lal2: NonZeroU64::new(hold + stages * u64::from(profile.rc_over_t_milli))
            .expect("positive stage count and ramp cost"),
    };
    let limit = energy_milli_cv2.rv32i.saturating_sub(hold) / stages;
    Ok(Comparison {
        kernel,
        seed,
        profile,
        cycles,
        energy_milli_cv2,
        stages,
        max_rc_over_t_milli: (limit > 0).then_some(limit),
    })
}

#[doc = "Deterministic illustrative ramp sweep in tab-separated form."]
pub fn tsv() -> Result<String, String> {
    let seed = 2434;
    let mut out = format!(
        "# Analytical estimates only. No measured cycles or energy.\n\
         # Forward pairs={BATCH} seed={seed}. RV32I CMOS / adiabatic 2LAL ratios use 1000000 ppm for parity.\n\
         # Energy unit = 0.001 stage CV^2. Cycle prices are in whole stage CV^2.\n\
         kernel\trv32i_cycle_cv2\thold_cycle_cv2\trc_over_t_milli\trv32i_cycles\t2lal_cycles\tcycle_ratio_ppm\t\
         2lal_stages\trv32i_energy_milli_cv2\t2lal_energy_milli_cv2\tenergy_ratio_ppm\tmax_rc_over_t_milli\n"
    );
    for (kernel, label) in KERNELS {
        for rc_over_t_milli in [10, 40, 100, 200] {
            let profile = Profile {
                rv32i_cycle: 32,
                hold_cycle: 1,
                rc_over_t_milli,
            };
            let row = compare(kernel, seed, profile)?;
            let cycles = row.cycles;
            let energy = row.energy_milli_cv2;
            writeln!(
                out,
                "{label}\t{}\t{}\t{rc_over_t_milli}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                profile.rv32i_cycle,
                profile.hold_cycle,
                cycles.rv32i,
                cycles.lal2,
                cycles.ppm(),
                row.stages,
                energy.rv32i,
                energy.lal2,
                energy.ppm(),
                row.max_rc_over_t_milli
                    .map_or_else(|| "-".into(), |limit| limit.to_string())
            )
            .unwrap();
        }
    }
    Ok(out)
}

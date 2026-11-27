//! Shared 2LAL stage-equivalent counts and 8-phase resonant tank-load trace
//! TSV schema (issues #895, #27, #36).
//!
//! Single source of truth consumed directly by both `recant-engine`
//! (`stages.rs`, `tank_trace.rs`) and `recant-core-model` (`tank.rs`) so stage
//! counts and TSV column layouts stay pinned byte-for-byte across both models.

/// Phases of the 8-phase 2LAL adiabatic power clock ([`crate::clocks::TICKS`]).
pub const PHASES: usize = crate::clocks::TICKS;

/// Width of one architectural machine word, in bits.
pub const WORD_BITS: u64 = 32;

/// One 32-bit carry-propagate adder pass: `W · L · stages = 32 × 7/4 × 9 = 504`
/// SE (one measured #20 prefix-slice pass `[SIM on I]`).
pub const ADDER_SE: u64 = 504;

/// One 32-bit multiplier pass: partial products, CSA reduction (5 SE per full
/// adder), and the final carry-propagate adder (`3672` SE `[I]`).
pub const MUL_SE: u64 = 528 + 528 * 5 + ADDER_SE;

/// One 32-bit high-word multiplier pass (`MULHX`): full partial-product array,
/// CSA reduction, final adder, and final XOR level (`6680` SE `[I]`).
pub const MUL_HIGH_SE: u64 = 1024 + 1024 * 5 + ADDER_SE + WORD_BITS;

/// Column header for the 8-phase resonant tank-load trace TSV shared by
/// `recant-engine::tank_trace` and `recant-core-model::tank`.
pub fn tank_trace_header() -> String {
    let phases: Vec<String> = (0..PHASES).map(|i| format!("op_stages_p{i}")).collect();
    format!(
        "cycle\t{}\thold_stages\tdata_f\tballast_f\tenable_j",
        phases.join("\t")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_counts_and_header_match_canonical_schema() {
        assert_eq!(PHASES, 8);
        assert_eq!(WORD_BITS, 32);
        assert_eq!(ADDER_SE, 504);
        assert_eq!(MUL_SE, 3_672);
        assert_eq!(MUL_HIGH_SE, 6_680);

        let header = tank_trace_header();
        assert_eq!(
            header,
            "cycle\top_stages_p0\top_stages_p1\top_stages_p2\top_stages_p3\t\
             op_stages_p4\top_stages_p5\top_stages_p6\top_stages_p7\t\
             hold_stages\tdata_f\tballast_f\tenable_j"
        );
        assert_eq!(header.split('\t').count(), PHASES + 5);
    }
}

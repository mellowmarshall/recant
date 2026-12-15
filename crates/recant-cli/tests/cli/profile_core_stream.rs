//! `recant profile --core`'s tank summary made as the core runs (#2137):
//! on real programs, `core_lockstep::summarized` gives the summary of the
//! full tank trace of `core_lockstep::forward`, field for field, every
//! float bit for bit, with the same counted run.

use crate::profile_core::{compiled, path};
use recant_ast::runs::runs;
use recant_cli::core_lockstep;
use recant_core_model::tank_stream::TankSummary;
use recant_core_model::timing::Timing;
use recant_emu::machine::Dir;
use recant_emu::step::DEFAULT_STEPS;

const EXAMPLES: [&str; 7] = [
    "spec/lang/examples/sum_loop.rc",
    "spec/lang/examples/fibonacci.rc",
    "spec/lang/examples/nested_loops.rc",
    "spec/lang/examples/dot_product.rc",
    "spec/lang/examples/called_loop.rc",
    "spec/lang/examples/memory/burn.rc",
    "spec/lang/examples/scoped/chacha20_block.rc",
];

fn fields(s: &TankSummary) -> (&'static str, u64, u32, [u64; 5]) {
    let floats = [
        s.peak_f,
        s.mean_f,
        s.peak_to_mean(),
        s.active_peak_f,
        s.enable_j,
    ];
    (s.label, s.cycles, s.bits, floats.map(f64::to_bits))
}

#[test]
fn profile_core_tank_summary_streams_bit_for_bit_on_real_programs() {
    let t = Timing::at(10e6).expect("the 10 MHz shape");
    let mut enabled = 0;
    for rel in EXAMPLES {
        let file = path(rel);
        let src = std::fs::read_to_string(&file).expect("the example");
        let run = runs(&src).expect("run lines").swap_remove(0);
        let m = compiled(&file).load(&run.start, Dir::Forward);
        let (full, _) = core_lockstep::forward(m.clone(), t, DEFAULT_STEPS).expect(rel);
        let (counted, streamed) = core_lockstep::summarized(m, t, DEFAULT_STEPS).expect(rel);
        let want = full.trace.summary();
        assert!(want.cycles > 0 && want.peak_f > 0.0, "{rel}: {want:?}");
        assert_eq!(want.cycles, full.events.cycles, "{rel}");
        assert_eq!(
            fields(&streamed),
            fields(&want),
            "{rel}: {streamed:?} {want:?}"
        );
        assert_eq!(counted.events, full.events, "{rel}");
        assert_eq!(
            (counted.lockstep, counted.burns, counted.erased),
            (full.lockstep, full.burns, full.erased),
            "{rel}"
        );
        enabled += usize::from(want.enable_j > 0.0 && want.bits > 0);
    }
    assert_eq!(enabled, EXAMPLES.len());
}

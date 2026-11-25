//! The array is a reversible machine: for every mapped kernel, running
//! all its cycles backward from the final state gives back the initial
//! state bit for bit (registers, link latches, port FIFOs, cycle), with the
//! inputs back in the input FIFOs and the outputs gone. The controller's
//! drain of an output FIFO is the one irreversible step: after it, the
//! backward run stops at the first cycle that needs a drained word.

use recant_engine::array::FaultKind;
use recant_engine::cases::{self, Case};
use recant_engine::kernels::crc32;

fn restore(case: &mut Case) {
    let e = &mut case.run.engine;
    let cycles = e.counters().cycles;
    let outputs = e.state().outputs.clone();
    assert!(
        outputs.iter().any(|o| !o.is_empty()),
        "{}: produced output",
        case.name
    );
    let ran = e
        .run(cycles, true)
        .unwrap_or_else(|f| panic!("{}: backward fault {f:?}", case.name));
    assert_eq!(ran, cycles);
    assert_eq!(
        e.state(),
        &case.run.initial,
        "{}: initial state restored",
        case.name
    );
    assert_eq!(e.counters().backward_cycles, cycles);
}

#[test]
fn every_kernel_runs_back_to_its_initial_state() {
    for mut c in cases::all().expect("cases run") {
        restore(&mut c);
    }
}

#[test]
fn half_back_then_forward_again_reaches_the_same_final_state() {
    for mut c in cases::all().expect("cases run") {
        let e = &mut c.run.engine;
        let final_state = e.state().clone();
        let half = e.counters().cycles / 2;
        e.run(half, true).expect("backward");
        // the timing check holds again on the re-run
        e.run(half, false).expect("forward again");
        assert_eq!(e.state(), &final_state, "{}", c.name);
    }
}

#[test]
fn a_drained_output_is_a_horizon() {
    let (_, mut run) = crc32::run(&[b"abc"]).expect("runs");
    let (_, _, port) = crc32::sites(recant_engine::config::Topology::DEFAULT)[0];
    let words = run.engine.drain(port);
    assert_eq!(words.len(), 4, "3 bytes and the checksum");
    let fault = run
        .engine
        .run(u64::MAX, true)
        .expect_err("cannot pass the drain");
    assert_eq!(fault.kind, FaultKind::LatchEmpty);
    assert_eq!(fault.pe, 0);
    // the run stopped at the last cycle that sent a word: everything after
    // it was undone, and the faulting cycle changed nothing
    assert_eq!(run.engine.state().cycle, fault.cycle + 1);
}

#[test]
fn streaming_kernels_leave_no_words_in_the_array() {
    for c in cases::all().expect("cases run") {
        let (end, start) = (c.run.engine.state(), &c.run.initial);
        match c.name {
            "Q15 FIR" | "Q15 FFT" => {
                assert_eq!(
                    end.regs, start.regs,
                    "{}: registers back to the configuration",
                    c.name
                );
                assert_eq!(
                    end.latches, start.latches,
                    "{}: latches back to the configuration",
                    c.name
                );
            }
            "CRC-32" => {
                for (pe, (e, s)) in end.regs.iter().zip(&start.regs).enumerate() {
                    for r in 0..e.len() {
                        // r1 held the CRC, which left through the port
                        let want = if r == 1 && s[1] != 0 { 0 } else { s[r] };
                        assert_eq!(e[r], want, "CRC PE {pe} r{r}");
                    }
                }
            }
            _ => {}
        }
    }
}

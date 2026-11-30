//! The array is a reversible machine: for every mapped kernel, running
//! all its cycles backward from the final state gives back the initial
//! state bit for bit (registers, link latches, port FIFOs, cycle), with the
//! inputs back in the input FIFOs and the outputs gone. The controller's
//! drain of an output FIFO is the one irreversible step: after it, the
//! backward run stops at the first cycle that needs a drained word. A full
//! backward run counts the forward run's activity (classes, busy cycles,
//! link and port words, latch word-cycles).

use recant_engine::array::FaultKind;
use recant_engine::cases;
use recant_engine::cases_baseline::{CHACHA20_KEY, CHACHA20_NONCE};
use recant_engine::kernels::{Run, chacha, crc32, fir};
use recant_workloads::qgemm::Lcg;

fn restore(name: &str, run: &mut Run) {
    let e = &mut run.engine;
    let cycles = e.counters().cycles;
    let outputs = e.state().outputs.clone();
    assert!(
        outputs.iter().any(|o| !o.is_empty()),
        "{name}: produced output"
    );
    let ran = e
        .run(cycles, true)
        .unwrap_or_else(|f| panic!("{name}: backward fault {f:?}"));
    assert_eq!(ran, cycles);
    assert_eq!(e.state(), &run.initial, "{name}: initial state restored");
    assert_eq!(e.counters().backward_cycles, cycles);
    let k = e.counters();
    assert_eq!(k.backward, k.forward, "{name}: the backward run's activity");
}

#[test]
fn every_kernel_runs_back_to_its_initial_state() {
    for mut c in cases::all().expect("cases run") {
        restore(c.name, &mut c.run);
    }
}

#[test]
fn the_new_mappings_run_back_to_their_initial_state() {
    let mut g = Lcg(35);
    let data: Vec<Vec<u8>> = [0, 7, 3].iter().map(|&n| g.bytes(n)).collect();
    let streams: Vec<&[u8]> = data.iter().map(Vec::as_slice).collect();
    let (_, mut run) = crc32::run(&streams).expect("runs");
    restore("CRC-32 0, 7, 3 bytes", &mut run);
    for k in [16, 21, 30] {
        let taps: Vec<i16> = (0..k).map(|_| g.next_i16() >> 4).collect();
        let x: Vec<i16> = (0..20).map(|_| g.next_i16()).collect();
        let (_, mut run) = fir::run(&taps, &x).expect("runs");
        restore(&format!("FIR {k} taps"), &mut run);
    }
    let text = g.bytes(65);
    let (_, mut run) = chacha::encrypt(&CHACHA20_KEY, 1, &CHACHA20_NONCE, &text).expect("runs");
    restore("ChaCha20 65 bytes", &mut run);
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
    let mut checked = 0;
    for c in cases::all().expect("cases run") {
        if matches!(c.name, "CRC-32" | "Q15 FIR" | "Q15 FFT") {
            let (end, start) = (c.run.engine.state(), &c.run.initial);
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
            checked += 1;
        }
    }
    assert_eq!(checked, 3, "every streaming kernel is in the report");
}

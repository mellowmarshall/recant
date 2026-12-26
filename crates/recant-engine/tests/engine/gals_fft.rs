use recant_ast::runs::{Outcome, runs};
use recant_engine::gals_exec::{Dir, GalsError, IslandClock};
use recant_engine::gals_fft_demo::{Fft8Demo, FftMode};
use recant_engine::gals_wdm::InterconnectSpec::{self, *};

use crate::map::example;

const BUDGET: u64 = 250_000;

fn demo() -> (Fft8Demo, Vec<Vec<u32>>) {
    let (source, module) = example("scoped/fft8_q15");
    let checked = recant_mir::wf::check(&module).unwrap();
    let mut inputs = Vec::new();
    let mut outputs = Vec::new();
    for run in runs(&source).unwrap() {
        assert_eq!(run.start[16..], [0; 55]);
        inputs.push(run.start[..16].try_into().unwrap());
        let Outcome::Ok(end) = run.want else {
            panic!("expected a transform")
        };
        outputs.push(end[..64].to_vec());
    }
    assert_eq!(inputs.len(), 3);
    assert_eq!(outputs[0][63] as i32, -32768);
    assert_eq!(outputs[1][62], 32767);
    (Fft8Demo::compile(&checked, &inputs).unwrap(), outputs)
}

fn mode(a: u64, b: u64, link: InterconnectSpec) -> FftMode {
    let name = match link {
        SynchronousWire => "Lockstep",
        RtwoGalsSerDes { .. } => "RTWO",
        WdmMicrocombLink { .. } => "WDM",
    };
    FftMode {
        name: name.into(),
        clocks: [
            IslandClock {
                period_ps: 100 * b,
                phase_ps: 0,
            },
            IslandClock {
                period_ps: 100 * a,
                phase_ps: if link == SynchronousWire { 0 } else { 17 },
            },
        ],
        link,
    }
}

fn rtwo(depth: usize) -> InterconnectSpec {
    RtwoGalsSerDes {
        fifo_depth_words: depth,
        flight_time_ps: 1250,
        serdes_pj_per_bit: 0.5,
    }
}

fn wdm(lanes: usize, depth: usize) -> InterconnectSpec {
    WdmMicrocombLink {
        wavelength_lanes: lanes,
        fifo_depth_words: depth,
        flight_time_ps: 1700,
        laser_comb_pj_per_bit: 0.125,
        eoe_tx_rx_pj_per_bit: 0.25,
    }
}

#[test]
fn real_fft_stall_invariance() {
    let (demo, golden) = demo();
    let mut modes = vec![mode(1, 1, SynchronousWire)];
    for (a, b) in [(1, 1), (3, 2), (5, 3), (4, 1), (7, 4), (7, 5)] {
        for depth in [1, 2, 4, 8] {
            for link in [rtwo(depth), wdm(8, depth), wdm(16, depth)] {
                modes.push(mode(a, b, link));
            }
        }
    }
    let report = demo.compare(&modes, BUDGET).unwrap();
    assert_eq!(report.outputs, golden);
    assert_eq!(report.rows.len(), 73);
    let reference = &report.rows[0].forward;
    assert_eq!(reference.elapsed_ps, 3 * 2678 * 100);
    assert!(
        reference
            .islands
            .iter()
            .all(|s| s.send_stalls + s.recv_stalls == 0)
    );
    let mut stalls = std::collections::BTreeSet::new();
    let mut cycles = std::collections::BTreeSet::new();
    for row in &report.rows[1..] {
        let run = &row.forward;
        let mut send = 0;
        let mut recv = 0;
        for s in &run.islands {
            assert_eq!(s.active_ticks, 3 * 2678);
            send += s.send_stalls;
            recv += s.recv_stalls;
        }
        assert!(recv > 0, "{:?}", row.mode);
        stalls.insert((send, recv));
        for (l, baseline) in run.links.iter().zip(&reference.links) {
            assert_eq!(l.words, baseline.words);
            assert!(l.max_occupancy <= row.mode.link.depth());
            assert_eq!(l.energy_pj, l.words as f64 * row.mode.link.word_pj());
            cycles.insert(l.flight_cycles);
            if row.mode.link.lanes() > 0 {
                assert!(l.peak_lane_utilization > 0.0 && l.peak_lane_utilization <= 1.0);
            }
        }
    }
    assert!(cycles.len() > 1);
    assert!(stalls.len() > 4);
    assert!(stalls.iter().any(|&(send, _)| send > 0));
    assert_ne!(
        report.rows[1].forward.islands,
        report.rows[10].forward.islands
    );
}

#[test]
fn live_fft_prefix_inverts_with_outstanding_traffic() {
    let (demo, _) = demo();
    let mode = mode(7, 5, wdm(8, 2));
    let mut engine = demo.executor(&mode).unwrap();
    let start = engine.state();
    for _ in 0..BUDGET {
        assert!(!engine.advance(Dir::Forward, 1).unwrap());
        let s = engine.state();
        if s.islands[0].cycle > 100 && s.channels.iter().flatten().any(|t| t.remaining_ps > 0) {
            engine.run(Dir::Backward, BUDGET).unwrap();
            assert_eq!(engine.state(), start);
            engine.run(Dir::Forward, BUDGET).unwrap();
            let end = engine.state();
            assert_eq!(
                engine.run(Dir::Backward, 500),
                Err(GalsError::StepLimitExceeded)
            );
            engine.run(Dir::Forward, BUDGET).unwrap();
            assert_eq!(engine.state(), end);
            engine.run(Dir::Backward, BUDGET).unwrap();
            assert_eq!(engine.state(), start);
            return;
        }
    }
    panic!("no live FFT transfer");
}

#[test]
fn reports_guard_nonfinite_and_escape_cells() {
    let (demo, golden) = demo();
    let mut m = mode(3, 2, wdm(16, 4));
    m.name = "WDM|\u{60}\\\r\n\t\0\u{7f}\u{2028}<row>&\"".into();
    let mut report = demo.compare(&[m], BUDGET).unwrap();
    assert_eq!(report.outputs, golden);
    let json = report.to_json();
    let markdown = report.to_markdown();
    assert_eq!(report.to_json(), json);
    assert_eq!(report.to_markdown(), markdown);
    for output in [&json, &markdown] {
        assert!(output.contains("[I] UNCALIBRATED"));
        assert!(output.contains("fft8_q15"));
    }
    assert!(json.contains(r#"\\\r\n\t\u0000"#));
    assert!(json.contains(r#"\""#));
    assert!(json.contains(r#""wavelength_lanes":16"#));
    assert!(json.contains(r#""eoe_tx_rx_pj_per_bit":0.25"#));
    assert!(markdown.contains("WDM&#124;&#96;&#92;"));
    assert!(markdown.contains("&lt;row&gt;&amp;"));
    assert!(!markdown.contains(['\r', '\t', '\0', '\u{7f}', '\u{2028}']));
    assert_eq!(markdown.lines().filter(|s| s.starts_with('|')).count(), 3);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let row = &mut report.rows[0];
        row.forward.links[1].energy_pj = bad;
        row.forward.links[0].peak_lane_utilization = bad;
        if let WdmMicrocombLink {
            ref mut laser_comb_pj_per_bit,
            ..
        } = row.mode.link
        {
            *laser_comb_pj_per_bit = bad;
        }
        let edited = report.to_json();
        for key in [
            "energy_pj",
            "peak_lane_utilization",
            "laser_comb_pj_per_bit",
        ] {
            assert!(edited.contains(&format!(r#""{key}":null"#)));
        }
        assert!(!edited.contains("NaN") && !edited.contains("inf"));
    }
}

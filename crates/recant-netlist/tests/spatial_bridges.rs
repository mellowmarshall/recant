#![doc = "End-to-end heterogeneous FIFO checks, including live RTL when available."]

use recant_netlist::spatial_bridges::{BridgeError as Error, *};
use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::process::Command;

fn cfg() -> Simulation<'static> {
    Simulation {
        ready: &[false, false, true, true, true],
        ..Simulation::default()
    }
}

fn payload(s: BridgeSpec) -> Vec<u64> {
    (1..=2 * s.depth + 3)
        .map(|i| (i as u64).wrapping_mul(0x91e10da5c79e7b1d) & (u64::MAX >> (64 - s.word_bits)))
        .collect()
}

#[test]
fn matrix_round_trips_wrap_and_commit() {
    let specs = suite_specs();
    assert_eq!(specs.len(), 16);
    assert_eq!(specs.iter().collect::<BTreeSet<_>>().len(), 16);
    for s in specs {
        let b = compile_bridge(&s).unwrap();
        lint_bridge(&b).unwrap();
        let input = payload(s);
        let run = simulate_bridge(&s, &input, cfg()).unwrap();
        assert_eq!(run.forward, input);
        assert_eq!(
            run.backward,
            input.iter().rev().copied().collect::<Vec<_>>()
        );
        assert_eq!(run.restored_words().unwrap(), input);
        assert!(run.restored && !run.locked && !run.fault && !run.bad);
        let serial = s.fabric == BridgeFabric::SerDes;
        let cycles = if serial {
            [232, 347, 385, 403]
        } else {
            [46, 77, 79, 83]
        };
        assert_eq!(run.cycles, cycles[s.ratio.src_ticks as usize - 1]);
        assert_eq!(
            run.max_occupancy,
            if !serial && s.ratio.src_ticks == 1 {
                3
            } else {
                4
            }
        );
        let committed = simulate_bridge(
            &s,
            &input,
            Simulation {
                commit: true,
                ..cfg()
            },
        )
        .unwrap();
        assert!(committed.commit_requested && committed.locked && !committed.restored);
        assert_eq!(committed.restored_words(), Err(Error::Locked));
        assert_eq!(committed.forward, input);
        assert!(committed.backward.is_empty() && !committed.bad && !committed.fault);
    }
}

#[test]
fn every_corrupt_handshake_stops_before_retirement() {
    for s in suite_specs() {
        for kind in BridgeFault::ALL {
            for input in [[0, 255], [255, 0]] {
                let opts = Simulation {
                    inject: Some(kind),
                    ..cfg()
                };
                let a = simulate_bridge(&s, &input, opts).unwrap();
                assert_eq!(simulate_bridge(&s, &input, opts).unwrap(), a);
                assert!(a.accepted && a.bad && a.fault, "{s:?} {kind:?}");
                assert_eq!(a.commit_requested, kind == BridgeFault::CommitWithFault);
                assert!(!a.locked && !a.restored);
                assert!(a.forward.is_empty() && a.backward.is_empty());
                assert!(a.restored_words().is_err());
            }
        }
    }
}

#[test]
fn arbitrary_stalls_and_extreme_widths_preserve_every_bit() {
    let mut ready = [false; 37];
    for (i, on) in ready.iter_mut().enumerate() {
        *on = (i * 17 + i * i) % 13 < 5;
    }
    let words = [0, 1 << 63, 0x123456789abcdef0, u64::MAX, 3, 0, 7, 1];
    for fabric in BridgeFabric::ALL {
        for depth in [1, 2, 8, 64] {
            let spec = BridgeSpec {
                fabric,
                depth,
                word_bits: 64,
                ratio: ClockRatio {
                    src_ticks: 2,
                    dst_ticks: 3,
                },
            };
            let run = simulate_bridge(
                &spec,
                &words,
                Simulation {
                    ready: &ready,
                    ..cfg()
                },
            )
            .unwrap();
            assert_eq!(run.forward, words);
            assert_eq!(run.restored_words().unwrap(), words);
            assert!((1..=depth).contains(&run.max_occupancy));
        }
        let spec = BridgeSpec {
            fabric,
            word_bits: 1,
            depth: 1,
            ..suite_specs()[0]
        };
        lint_bridge(&compile_bridge(&spec).unwrap()).unwrap();
        assert_eq!(
            simulate_bridge(&spec, &[1, 0, 0, 1], cfg())
                .unwrap()
                .backward,
            [1, 0, 0, 1]
        );
    }
    let wide = BridgeSpec {
        depth: MAX_DEPTH,
        word_bits: MAX_WORD_BITS,
        ..suite_specs()[0]
    };
    lint_bridge(&compile_bridge(&wide).unwrap()).unwrap();
    let mut stalls = vec![false; 80];
    stalls.extend([true; 150]);
    let input = payload(wide);
    let run = simulate_bridge(
        &wide,
        &input,
        Simulation {
            ready: &stalls,
            ..cfg()
        },
    )
    .unwrap();
    assert_eq!(run.max_occupancy, MAX_DEPTH);
    assert_eq!(run.restored_words().unwrap(), input);
}

#[test]
fn invalid_inputs_and_unfinished_drains_fail_closed() {
    let base = suite_specs()[0];
    for depth in [0, 3, 5, MAX_DEPTH + 1, 128, usize::MAX] {
        let s = BridgeSpec { depth, ..base };
        assert_eq!(compile_bridge(&s), Err(Error::Depth));
        assert_eq!(simulate_bridge(&s, &[0], cfg()), Err(Error::Depth));
    }
    for word_bits in [0, MAX_WORD_BITS + 1, usize::MAX] {
        assert_eq!(
            compile_bridge(&BridgeSpec { word_bits, ..base }),
            Err(Error::Width)
        );
    }
    for (src_ticks, dst_ticks) in [(0, 1), (1, 0), (0, 0)] {
        assert_eq!(
            compile_bridge(&BridgeSpec {
                ratio: ClockRatio {
                    src_ticks,
                    dst_ticks
                },
                ..base
            }),
            Err(Error::Clock)
        );
    }
    assert!(matches!(run_suite(&[]), Err(Error::Suite)));
    assert!(matches!(run_suite(&[base, base]), Err(Error::Suite)));
    let specs: Vec<_> = (1..=MAX_BRIDGES + 1)
        .map(|word_bits| BridgeSpec { word_bits, ..base })
        .collect();
    assert!(matches!(run_suite(&specs), Err(Error::Suite)));
    for max_cycles in [0, 1, MAX_SIM_CYCLES + 1, usize::MAX] {
        let opts = Simulation {
            max_cycles,
            ..cfg()
        };
        assert_eq!(simulate_bridge(&base, &[1], opts), Err(Error::Cycles));
    }
    let blocked = Simulation {
        ready: &[false],
        ..cfg()
    };
    assert_eq!(simulate_bridge(&base, &[1], blocked), Err(Error::Cycles));
    for input in [vec![], vec![256], vec![0; MAX_SIM_CYCLES + 1]] {
        assert_eq!(simulate_bridge(&base, &input, cfg()), Err(Error::Stimulus));
    }
    let limit = simulate_bridge(&base, &[1], cfg()).unwrap().cycles;
    assert!(
        simulate_bridge(
            &base,
            &[1],
            Simulation {
                max_cycles: limit,
                ..cfg()
            }
        )
        .is_ok()
    );
    assert_eq!(
        simulate_bridge(
            &base,
            &[1],
            Simulation {
                max_cycles: limit - 1,
                ..cfg()
            }
        ),
        Err(Error::Cycles)
    );
}

#[test]
fn circuit_counts_and_framing_are_fabric_specific() {
    for (fabric, link, frame, elements, ff) in [
        (
            BridgeFabric::Wire,
            "R_wire_0_t",
            "{frame_p, frame_t, frame_f} = {raw_p, raw_t, raw_f}",
            1926,
            169,
        ),
        (
            BridgeFabric::HybridBond,
            "C_pad_esd_0_t",
            "pad_esd_ok ? micro_bump : 0",
            1944,
            169,
        ),
        (
            BridgeFabric::SerDes,
            "C_serializer_t",
            "fwd_t[fwd_index] <= fwd_lane_t",
            1866,
            209,
        ),
        (
            BridgeFabric::Wdm,
            "C_detector_0_t",
            "assign link_ok = lane_lock",
            1962,
            169,
        ),
    ] {
        let s = BridgeSpec {
            fabric,
            ..suite_specs()[0]
        };
        let b = compile_bridge(&s).unwrap();
        assert_eq!(
            b.counts,
            BridgeCounts {
                gates: 468,
                transistors: 936,
                elements,
                flip_flops: ff
            }
        );
        assert!(b.spice.contains(link) && b.verilog.contains(frame));
        assert_eq!(b.spice.matches("X_slot_").count(), 144);
        assert!(b.spice.contains("E_read q vss held vss 1"));
        for signal in [
            "w_sync <= rst ? 0 : w_meta",
            "r_sync <= rst ? 0 : r_meta",
            "wire commit_now = commit_req && accepted && !bad;",
            "assign retire = accepted && !bad;",
            "rst ? 0 : locked || (!reverse && commit_now)",
        ] {
            assert!(b.verilog.contains(signal));
        }
    }
}

#[test]
fn lint_rejects_feedback_reset_port_and_control_corruption() {
    let b = compile_bridge(&suite_specs()[0]).unwrap();
    for (old, new) in [
        ("endmodule", ""),
        ("endmodule", "endmodule\nendmodule"),
        ("input [7:0] d_f", "input [6:0] d_f"),
        ("assign bad = fault", "assign bad = bad"),
        ("assign bad = fault", "assign bad = retire"),
        ("wire retire;", "wire retire;\n  assign locked = locked;"),
        ("locked <= rst ? 0 :", "locked <="),
        ("if (rst) outbound[outbound_i] <= 0;", ""),
        ("w_sync <= rst ? 0 : w_meta", "w_sync <= rst ? 0 : wgray"),
        ("commit_req && accepted && !bad", "commit_req && accepted"),
        (
            "assign q_f = retire ? frame_f",
            "assign q_f = retire ? frame_t",
        ),
    ] {
        let mut damaged = b.clone();
        damaged.verilog = b.verilog.replacen(old, new, 1);
        assert_ne!(damaged.verilog, b.verilog);
        assert!(
            matches!(lint_bridge(&damaged), Err(Error::Structure(_))),
            "{old}"
        );
    }
    let mut damaged = b;
    damaged.testbench.clear();
    assert!(lint_bridge(&damaged).is_err());
}

#[test]
fn lint_rejects_bad_passives_floating_nets_and_wrong_counts() {
    let b = compile_bridge(&suite_specs()[0]).unwrap();
    for (old, new) in [
        (".ends bridge_tg", ""),
        (".ends bridge_tg", ".ends bridge_2lal"),
        ("X_pass d q phi", "X_pass d q floating"),
        ("X_master d master", "X_master d"),
        ("C_link_0_t rx_0_t", "C_link_0_t floating"),
        ("1e12", "-2"),
        ("2e-10", "0"),
        ("2e-15", "NaN"),
        ("2e-15", "inf"),
        ("2e-15", "1e-9"),
        ("Mn q en d vss bridge_n W=4e-6 L=1.8e-7", ""),
        ("Mp q enb d vdd bridge_p", "Mn q enb d vdd bridge_p"),
        ("out_0_t capture_0", "out_0_f capture_0"),
    ] {
        let mut damaged = b.clone();
        damaged.spice = b.spice.replacen(old, new, 1);
        assert_ne!(damaged.spice, b.spice);
        assert!(
            matches!(lint_bridge(&damaged), Err(Error::Structure(_))),
            "{old}"
        );
    }
    let mut damaged = b.clone();
    damaged.counts.transistors -= 2;
    assert!(lint_bridge(&damaged).is_err());
    damaged.counts = b.counts;
    damaged.counts.elements += 1;
    assert!(lint_bridge(&damaged).is_err());
}

#[test]
fn report_has_all_rows_and_identical_exports_in_any_input_order() {
    let mut specs = suite_specs();
    let first = run_suite(&specs).unwrap();
    specs.reverse();
    let second = run_suite(&specs).unwrap();
    let json = first.json();
    let md = first.markdown();
    assert!(json.starts_with(r#"{"schema":"recant.netlist.spatial_bridges.v1","#));
    assert_eq!(json.matches(r#""forward_parity":true,"backward_parity":true,"restored":true,"commit_locked":true,"verilog_lint":true,"spice_lint":true"#).count(),16);
    assert_eq!(
        json.matches(r#""bad":true,"fault":true,"locked":false"#)
            .count(),
        80
    );
    assert_eq!(json.matches(r#""commit_req":true"#).count(), 16);
    assert_eq!(json.matches(r#""max_occupancy":4"#).count(), 13);
    assert_eq!(json.matches(r#""gates":468,"transistors":936"#).count(), 16);
    assert_eq!(
        md.matches("| true | true | true | pass | pass |").count(),
        16
    );
    assert_eq!(md.matches("| true | true | false |").count(), 80);
    for kind in BridgeFault::ALL {
        assert_eq!(md.matches(&format!("| {kind:?} |")).count(), 16);
        assert_eq!(json.matches(&format!(r#""kind":"{kind:?}""#)).count(), 16);
    }
    let dir = std::env::temp_dir().join(format!("recant-bridge-export-{}", std::process::id()));
    let (a, b) = (dir.join("a"), dir.join("b"));
    first.export(&a).unwrap();
    second.export(&b).unwrap();
    assert_eq!(fs::read_dir(&a).unwrap().count(), 50);
    assert_eq!(fs::read_dir(&b).unwrap().count(), 50);
    for path in fs::read_dir(&a).unwrap() {
        let path = path.unwrap();
        assert_eq!(
            fs::read(path.path()).unwrap(),
            fs::read(b.join(path.file_name())).unwrap()
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn live_rtl_checks_every_edge_fault_and_inverse_when_installed() {
    for tool in ["iverilog", "vvp"] {
        match Command::new(tool).arg("-V").output() {
            Err(e) if e.kind() == ErrorKind::NotFound => return,
            result => assert!(result.unwrap().status.success()),
        }
    }
    let dir = std::env::temp_dir().join(format!("recant-cdc-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let mut specs = suite_specs();
    for fabric in BridgeFabric::ALL {
        for (depth, word_bits) in [(1, 1), (2, 64)] {
            specs.push(BridgeSpec {
                fabric,
                depth,
                word_bits,
                ..specs[0]
            });
        }
    }
    for s in specs {
        let b = compile_bridge(&s).unwrap();
        let expected = simulate_bridge(&s, &payload(s), cfg()).unwrap();
        fs::write(dir.join("dut.v"), b.verilog).unwrap();
        fs::write(dir.join("tb.v"), b.testbench).unwrap();
        let build = Command::new("iverilog")
            .current_dir(&dir)
            .args(["-g2001", "-Wall", "-o", "run", "dut.v", "tb.v"])
            .output()
            .unwrap();
        assert!(
            build.status.success() && build.stderr.is_empty(),
            "{s:?} {build:?}"
        );
        let vvp = Command::new("vvp")
            .arg("run")
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(
            vvp.status.success() && vvp.stderr.is_empty(),
            "{s:?} {vvp:?}"
        );
        assert_eq!(
            String::from_utf8(vvp.stdout).unwrap(),
            format!("PASS {} {}\n", expected.cycles, expected.max_occupancy)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

//! The parsers on recorded outputs of a real flow run (tests/data): the
//! firmware ELF and its `llvm-objcopy` image, yosys `stat`, the OpenROAD
//! P&R log and reports, OpenSTA `report_power`, the Icarus simulation logs,
//! the head of an Icarus VCD (cut at a time stamp) and part of the OpenRCX
//! SPEF (four nets and their name-map entries). From the slice 2 run (#109):
//! the clock-gated design's yosys `stat` and slack report, the RTL log of
//! the PID workload, and the cells of the post-route clock-gated netlist on
//! the clock paths of two flops, one gated and one not, copied verbatim;
//! and cargo's JSON messages of the firmware build. From the slice 3 run
//! (#135): the RTL logs of the Poly1305 and CRC-32 workloads with their
//! instruction histograms.

use recant_baseline::elf::{self, ElfError};
use recant_baseline::netlist::ClockTree;
use recant_baseline::reports::{self, Power, Slack};
use recant_baseline::sim::SimRun;
use recant_baseline::{memory_map, sdf, spef, vcd, workload};

const ELF: &[u8] = include_bytes!("../data/crc32.elf");

/// The clock network of the slice 1 run the VCD and SPEF excerpts come
/// from: the clock port and the clock-tree nets (that run had no gates).
fn slice1_clock(name: &str) -> bool {
    name == "clk" || name.starts_with("clknet_")
}

#[test]
fn elf_image_matches_objcopy() {
    let image = elf::memory_image(ELF, memory_map::MEMORY_BYTES).unwrap();
    let ours = elf::readmemh(&image);
    let objcopy = include_str!("../data/crc32_objcopy.hex");
    // objcopy writes the loaded bytes only; the rest of the memory is zero
    assert!(ours.starts_with(objcopy));
    assert!(ours[objcopy.len()..].lines().all(|l| l == "00000000"));
    assert_eq!(ours.lines().count(), memory_map::MEMORY_BYTES / 4);
}

#[test]
fn elf_errors() {
    assert_eq!(
        elf::memory_image(ELF, 512),
        Err(ElfError::TooLarge {
            end: 760,
            memory: 512
        })
    );
    assert_eq!(
        elf::memory_image(&ELF[..60], memory_map::MEMORY_BYTES),
        Err(ElfError::Truncated)
    );
    let mut x86 = ELF.to_vec();
    x86[18] = 62;
    assert_eq!(
        elf::memory_image(&x86, memory_map::MEMORY_BYTES),
        Err(ElfError::NotRv32)
    );
}

#[test]
fn yosys_stat() {
    assert_eq!(
        reports::yosys_stat(include_str!("../data/synth_stat.txt")).unwrap(),
        (11867, 1520.15454)
    );
}

#[test]
fn pnr_reports() {
    let s = Slack::parse(include_str!("../data/slack.rpt")).unwrap();
    assert_eq!(
        s,
        Slack {
            setup: 744.432,
            hold: 46.863,
            tns: 0.0
        }
    );
    assert!(s.met());
    assert_eq!(
        reports::design_area(include_str!("../data/area.rpt")).unwrap(),
        (1624.0, 48.0)
    );
    let cells = reports::cell_usage(include_str!("../data/cells.rpt")).unwrap();
    assert_eq!(
        cells.first().unwrap(),
        &("Fill cell".to_string(), 15936, 1729.81)
    );
    assert!(cells.contains(&("Sequential cell".to_string(), 1953, 569.86)));
    assert!(cells.contains(&("Clock buffer".to_string(), 184, 61.75)));
    assert_eq!(
        cells.last().unwrap(),
        &("Total".to_string(), 28834, 3354.13)
    );
    // the counts above Total add up to it
    let sum: u64 = cells[..cells.len() - 1].iter().map(|c| c.1).sum();
    assert_eq!(sum, 28834);
    assert_eq!(
        reports::drc_violations(include_str!("../data/pnr.log")).unwrap(),
        0
    );
}

#[test]
fn power_report_reconciles() {
    let p = Power::parse(include_str!("../data/power_sdf.rpt")).unwrap();
    assert_eq!(p.groups.len(), 5);
    assert_eq!(p.total.total, 2.577561e-03);
    assert_eq!(p.group("Clock").unwrap().switching, 4.332982e-04);
    assert!(p.reconcile_error() < 1e-5, "{}", p.reconcile_error());
}

#[test]
fn simulation_logs() {
    let golden = workload::golden(workload::index("crc32").unwrap());
    let rtl = SimRun::parse(include_str!("../data/rtl.log")).unwrap();
    assert_eq!((rtl.cycles, rtl.fetches, rtl.retired), (23081, 3187, 3135));
    assert_eq!(rtl.results, golden);
    assert_eq!(rtl.window_ps, (16000, 46177001));
    let log = include_str!("../data/gate_sdf.log");
    let gate = SimRun::parse(log).unwrap();
    assert_eq!((gate.cycles, gate.fetches, gate.retired), (23081, 3187, 0));
    assert_eq!(gate.results, golden);
    let msgs = sdf::sdf_messages(log);
    assert!(
        msgs.contains(&("SDF ERROR: Could not find intermodpath!".to_string(), 439)),
        "{msgs:?}"
    );
    assert!(!msgs.iter().any(|(m, _)| m.contains("malformed")));
    assert!(SimRun::parse("ERROR timeout\n").is_err());
}

#[test]
fn vcd_toggles() {
    let t = vcd::count(
        include_str!("../data/rtl_head.vcd").as_bytes(),
        &["tb", "dut"],
        &slice1_clock,
    )
    .unwrap();
    assert_eq!(t.timescale_s, 1e-12);
    assert_eq!(t.time, (16000, 59000));
    // the clock port toggles at every half period after the dump starts
    assert_eq!((t.clock_nets, t.clock_toggles), (1, 43));
    assert_eq!(t.clock_by_net["clk"], 43);
    assert!(t.data_nets > 1000 && t.data_toggles > 0, "{t:?}");
    // a generate block of the core alone has fewer nets
    let mul = vcd::count(
        include_str!("../data/rtl_head.vcd").as_bytes(),
        &["tb", "dut", "genblk1"],
        &slice1_clock,
    );
    assert!(mul.is_ok_and(|m| m.data_nets < t.data_nets));
}

#[test]
fn spef_summary() {
    let p = spef::summarize(include_str!("../data/final_part.spef"), &slice1_clock).unwrap();
    assert_eq!((p.data.nets, p.data.loads), (3, 34));
    assert_eq!((p.clock.nets, p.clock.loads), (1, 4));
    let close = |a: f64, b: f64| (a - b).abs() < 1e-20;
    assert!(close(
        p.data.wire_cap,
        (0.00312598 + 0.00675959 + 0.000143326) * 1e-12
    ));
    assert!(close(p.clock.wire_cap, 0.00819956e-12));
}

#[test]
fn sdf_message_allowlist() {
    // accepted: the timed run of this flow (stdout and stderr), whose SDF
    // has 31878 INTERCONNECT entries; its one "Could not find net" is the
    // 439th interconnect miss (a tie cell driving the eoi port)
    let log = [
        include_str!("../data/gate_sdf.log"),
        include_str!("../data/gate_sdf.log.err"),
    ]
    .concat();
    let msgs = sdf::sdf_messages(&log);
    let net = "Error: Could not find net. Did you run iverilog with '-ginterconnect'?";
    assert_eq!(
        msgs,
        [
            ("SDF ERROR: Chosen value not defined.".to_string(), 2),
            ("SDF ERROR: Could not find intermodpath!".to_string(), 439),
            ("VPI error: Could not insert intermodpath!".to_string(), 438),
            (net.to_string(), 1),
        ]
    );
    assert_eq!(sdf::sdf_rejects(&msgs, 31878), Vec::<String>::new());
    // with fewer interconnects the same misses exceed 2 %
    assert_eq!(sdf::sdf_rejects(&msgs, 20000).len(), 2);
    // rejected: lines Icarus printed in earlier runs of this flow, a
    // one-interconnect SDF elaborated without -ginterconnect and an SDF
    // with COND entries
    let bad = sdf::sdf_messages(include_str!("../data/sdf_rejected.log"));
    assert_eq!(bad.len(), 4, "{bad:?}");
    let rejects = sdf::sdf_rejects(&bad, 1);
    assert_eq!(rejects.len(), 3, "{rejects:?}");
    assert!(rejects.iter().any(|r| r.contains("intermodpath")));
    assert!(rejects.iter().any(|r| r.contains("malformed")));
    assert!(rejects.iter().any(|r| r.contains("syntax error")));
    // a "Could not find net" that explains no interconnect miss is stray
    let stray = sdf::sdf_messages(&format!("{net}\n"));
    assert_eq!(sdf::sdf_rejects(&stray, 31878).len(), 1);
}

#[test]
fn cts_dummy_loads() {
    assert_eq!(
        reports::cts_dummy_loads(include_str!("../data/pnr.log")),
        97
    );
}

#[test]
fn gated_design_reports() {
    let (cells, area) = reports::yosys_stat(include_str!("../data/synth_stat_gated.txt")).unwrap();
    assert_eq!((cells, area), (9340, 1294.60194));
    assert!(
        include_str!("../data/synth_stat_gated.txt").contains("45    11.81   ICGx1_ASAP7_75t_R")
    );
    let s = Slack::parse(include_str!("../data/slack_gated.rpt")).unwrap();
    assert_eq!((s.setup, s.hold, s.tns), (727.956, 37.198, 0.0));
    assert!(s.met());
}

#[test]
fn gated_clock_trace() {
    let t = ClockTree::trace(include_str!("../data/gated_clock_part.v")).unwrap();
    assert_eq!((t.flops, t.gated_flops, t.gates), (2, 1, 1));
    assert_eq!(t.per_gate.len(), 1);
    assert_eq!(
        (t.per_gate[0].name.as_str(), t.per_gate[0].gclk.as_str()),
        ("_16178_", "_08872_")
    );
    assert_eq!(t.per_gate[0].flops, 1);
    // the excerpt holds only clock-path cells
    assert!(t.off_path.is_empty());
    // the gated clock and its subtree, the delay buffers CTS put on the
    // ungated branch, and the root: none of these follow one name pattern
    for n in [
        "clk",
        "_08872_",
        "clknet_0__08872_",
        "clknet_2_0__leaf__08872_",
        "delaynet_2_clk",
        "clk_regs",
        "clknet_leaf_7_clk_regs",
    ] {
        assert!(t.is_clock(n), "{n}");
    }
    assert_eq!(t.nets.len(), 16);
    assert!(!t.is_clock("_00402_") && !t.is_clock("trace_valid"));
}

#[test]
fn pid_rtl_log() {
    let pid = workload::index("pid").unwrap();
    let r = SimRun::parse(include_str!("../data/rtl_pid.log")).unwrap();
    assert_eq!(r.workload, Some(pid as u64));
    assert_eq!((r.cycles, r.fetches, r.retired), (18291, 3350, 3187));
    assert_eq!(r.results, workload::golden(pid));
    // a slice 1 log has no workload field
    assert_eq!(
        SimRun::parse(include_str!("../data/rtl.log"))
            .unwrap()
            .workload,
        None
    );
}

#[test]
fn cargo_executable() {
    // the JSON messages of the firmware build (`--message-format=json`)
    let exes = workload::executables(include_str!("../data/cargo_artifacts.json"));
    assert_eq!(exes.len(), 1);
    assert!(
        exes[0].ends_with("riscv32im-unknown-none-elf/firmware/workloads"),
        "{exes:?}"
    );
}

#[test]
fn rtl_instruction_mix() {
    // two RTL logs of the slice 3 run (#135), with the instruction histogram
    use recant_baseline::mix::{Class, Mix};
    let poly = SimRun::parse(include_str!("../data/rtl_poly1305.log")).unwrap();
    // the RFC 8439 §2.5.2 tag a8061dc1305136c6c22b8baf0c0127a9, as
    // little-endian words
    assert_eq!(
        poly.results,
        [0xc11d06a8, 0xc6365130, 0xaf8b2bc2, 0xa927010c]
    );
    for (log, r) in [
        ("poly1305", poly),
        (
            "crc32",
            SimRun::parse(include_str!("../data/rtl_crc32_mix.log")).unwrap(),
        ),
    ] {
        let m = Mix::of(&r.insns);
        assert_eq!(m.total(), r.retired, "{log}");
        assert_eq!(m.get(Class::Other), 0, "{log}");
        assert!(m.get(Class::Mul) > 0 || log == "crc32", "{log}: {m:?}");
        // the fetches of the run's start and end, beyond one per retired
        // instruction and one per taken branch
        assert_eq!(
            r.fetches - r.retired - m.extra_fetches(),
            recant_baseline::mix::START_END_FETCHES,
            "{log}"
        );
    }
    // a gate-level log has no histogram
    assert!(
        SimRun::parse(include_str!("../data/gate_sdf.log"))
            .unwrap()
            .insns
            .is_empty()
    );
}

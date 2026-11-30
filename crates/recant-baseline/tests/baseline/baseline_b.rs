//! Baseline B (#49, #1027): the committed `data/baseline_b.tsv` (schema,
//! provenance, closure, SIMD vs scalar), the table writer on recorded tool
//! outputs, and CV32E40P's place-and-route constraints.

use recant_baseline::core::{Core, SCALAR, SIMD, SIMD_WORKLOADS};
use recant_baseline::design::{self, Gating};
use recant_baseline::energy::Run;
use recant_baseline::netlist::ClockTree;
use recant_baseline::provenance::Keys;
use recant_baseline::report_b::DesignB;
use recant_baseline::report_b_energy::{COLUMNS, EnergyB, GateB, label, tsv};
use recant_baseline::reports::{Power, Slack};
use recant_baseline::sample::HashLine;
use recant_baseline::sim::SimRun;
use recant_baseline::spef::Parasitics;
use std::collections::HashMap;
use std::path::Path;

const BASELINE_B: &str = include_str!("../../data/baseline_b.tsv");

/// The workloads of [`SIMD_WORKLOADS`] whose RTL runs on both images are
/// short enough for gate-level simulation (`mix::GATE_MAX_CYCLES`).
const SHORT: [&str; 3] = ["fir", "fft", "qgemm"];

/// A table of [`tsv`]: its comment lines, its `name value` rows and its
/// rows by column name.
struct Table {
    comments: Vec<String>,
    facts: HashMap<String, String>,
    rows: Vec<HashMap<String, String>>,
}

fn parse(text: &str) -> Table {
    let mut t = Table {
        comments: Vec::new(),
        facts: HashMap::new(),
        rows: Vec::new(),
    };
    let mut head: Option<Vec<&str>> = None;
    for l in text.lines() {
        if let Some(c) = l.strip_prefix("# ") {
            t.comments.push(c.to_string());
            continue;
        }
        let cells: Vec<&str> = l.split('\t').collect();
        match &head {
            None if cells[0] == COLUMNS[0] => {
                assert_eq!(cells, COLUMNS, "the column header");
                head = Some(cells);
            }
            None => {
                assert_eq!(cells.len(), 2, "fact row {l:?}");
                t.facts.insert(cells[0].into(), cells[1].into());
            }
            Some(h) => {
                assert_eq!(cells.len(), h.len(), "row {l:?}");
                t.rows.push(
                    h.iter()
                        .zip(&cells)
                        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                        .collect(),
                );
            }
        }
    }
    assert!(head.is_some(), "no column header");
    t
}

fn num(row: &HashMap<String, String>, k: &str) -> f64 {
    row[k]
        .parse()
        .unwrap_or_else(|_| panic!("{k} = {:?} is not a number", row[k]))
}

fn fact(t: &Table, k: &str) -> f64 {
    t.facts[k].parse().unwrap_or_else(|_| panic!("fact {k}"))
}

#[test]
fn committed_table_has_its_provenance_and_closed_design() {
    let t = parse(BASELINE_B);
    let head = t.comments.join("\n");
    for needle in [
        "#1027",
        "CV32E40P v1.8.3 (COREV_PULP=1",
        "not a generated file",
        "report_b_energy.rs",
        "tool: CV32E40P 360d272898d81806be3377193870dbf83a3ea79f",
        "tool: OpenROAD",
        "tool: Icarus Verilog",
        "keys: netlist ",
    ] {
        assert!(head.contains(needle), "header lacks {needle:?}:\n{head}");
    }
    assert_eq!(t.facts["design"], "gated");
    assert_eq!(fact(&t, "clock_hz"), 5e8);
    assert_eq!(fact(&t, "drc"), 0.0);
    assert!(fact(&t, "setup_wns_ps") >= 0.0 && fact(&t, "hold_wns_ps") >= 0.0);
    assert_eq!(fact(&t, "setup_tns_ps"), 0.0);
    assert!(fact(&t, "gated_flops") > 0.0 && fact(&t, "gated_flops") <= fact(&t, "flops"));
    for k in [
        "cells",
        "clock_gates",
        "cell_area_um2",
        "utilization_pct",
        "leakage_uw",
        "wire_cap_data_pf",
        "wire_cap_clock_pf",
    ] {
        assert!(fact(&t, k) > 0.0, "{k}");
    }
}

#[test]
fn committed_table_has_both_images_of_every_short_simd_workload() {
    let t = parse(BASELINE_B);
    assert!(SHORT.iter().all(|w| SIMD_WORKLOADS.contains(w)));
    let mut want = Vec::new();
    for image in ["B-simd", "B-scalar"] {
        for w in SHORT {
            want.push((w.to_string(), image.to_string()));
        }
    }
    let got: Vec<(String, String)> = t
        .rows
        .iter()
        .map(|r| (r["workload"].clone(), r["image"].clone()))
        .collect();
    assert_eq!(got, want);
    for r in &t.rows {
        let at = format!("{} {}", r["workload"], r["image"]);
        let (e, pj, retired) = (
            num(r, "energy_nj"),
            num(r, "pj_per_instr"),
            num(r, "retired"),
        );
        assert!(
            (e * 1e3 / retired - pj).abs() <= 0.006,
            "{at}: energy/instr"
        );
        let groups = num(r, "sequential_nj") + num(r, "combinational_nj") + num(r, "clock_nj");
        assert!(
            (groups - e).abs() <= 1e-3 * e + 0.003,
            "{at}: groups {groups} vs {e}"
        );
        // energy = power × the cycles' time (the VCD window, reset release
        // to the done store, is the counted cycles to within one period)
        let window = num(r, "cycles") * f64::from(design::PERIOD_PS) * 1e-12;
        let from_power = num(r, "power_uw") * 1e-6 * window * 1e9;
        assert!(
            (from_power - e).abs() <= 1e-3 * e,
            "{at}: {from_power} nJ from power vs {e}"
        );
        let alpha = num(r, "alpha_cmos");
        assert!(alpha > 0.0 && alpha < 0.5, "{at}: α {alpha}");
        assert!(
            num(r, "leakage_nj") > 0.0 && num(r, "leakage_nj") < e,
            "{at}"
        );
    }
}

#[test]
fn simd_takes_fewer_cycles_and_less_energy_than_scalar() {
    let t = parse(BASELINE_B);
    let get = |w: &str, i: &str| {
        t.rows
            .iter()
            .find(|r| r["workload"] == w && r["image"] == i)
            .unwrap_or_else(|| panic!("no {w} {i}"))
    };
    for w in SHORT {
        let (simd, scalar) = (get(w, "B-simd"), get(w, "B-scalar"));
        for k in ["cycles", "retired", "energy_nj"] {
            assert!(num(simd, k) < num(scalar, k), "{w}: {k}");
        }
    }
}

/// One run made of recorded tool outputs: a gated-design power report and
/// its toggle counts (#278's window) and an RTL log.
fn recorded_run(workload: usize, image: recant_baseline::core::Image) -> GateB {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let read = |p: &str| std::fs::read_to_string(data.join(p)).unwrap();
    let power = Power::parse(&read("netlist_window/sdf/power.rpt")).unwrap();
    let toggles =
        recant_baseline::activity::parse_toggles(&read("netlist_window/sdf/toggles.txt")).unwrap();
    let sim = SimRun::parse(&read("rtl.log")).unwrap();
    GateB {
        workload,
        image,
        hash: (None, None),
        rtl: sim.clone(),
        image_hash: (None, 0),
        run: Run {
            power,
            toggles,
            cycles: sim.cycles,
            retired: sim.retired,
        },
        messages: Vec::new(),
        sim,
    }
}

#[test]
fn writer_tables_recorded_runs_with_their_design() {
    let fir = recant_baseline::workload::index("fir").unwrap();
    let e = EnergyB {
        gating: Gating::Gated,
        runs: vec![recorded_run(fir, SIMD), recorded_run(fir, SCALAR)],
        long: vec![(
            SIMD,
            recant_baseline::workload::index("qcnn").unwrap(),
            400_000,
        )],
        interconnects: 1,
        sdf_edits: String::new(),
        rc: Parasitics::default(),
        keys: Keys {
            netlist: 0x1c82_7165_5b40_10d9,
            power: 0x17b7_d2bc_fb8c_2250,
        },
    };
    let d = DesignB {
        gating: Gating::Gated,
        synth: (1, 1.0),
        area: (4500.0, 25.0),
        cells: vec![("Total".into(), 40_000, 4500.0)],
        clock: ClockTree {
            flops: 2469,
            gates: 77,
            gated_flops: 2000,
            ..ClockTree::default()
        },
        drc: 0,
        slack: Slack {
            setup: 12.5,
            hold: 8.0,
            tns: 0.0,
        },
    };
    let text = tsv(&e, &d, "Yosys 0.70\nCV32E40P 360d2728\n");
    let t = parse(&text);
    assert!(t.comments.contains(&"tool: CV32E40P 360d2728".to_string()));
    assert!(
        t.comments
            .iter()
            .any(|c| c.starts_with("keys: netlist 1c8271655b4010d9, power 17b7d2bcfb8c2250"))
    );
    assert_eq!(t.facts["cells"], "40000");
    assert_eq!(t.facts["gated_flops"], "2000");
    assert_eq!(t.facts["setup_wns_ps"], "12.500");
    assert_eq!(t.rows.len(), 2);
    let r = &e.runs[0];
    let row = &t.rows[0];
    assert_eq!(row["image"], label(SIMD));
    assert_eq!(t.rows[1]["image"], label(SCALAR));
    assert_eq!(row["workload"], "fir");
    assert_eq!(row["energy_nj"], format!("{:.3}", r.run.energy() * 1e9));
    let seq = r.group_energy("Sequential").unwrap() * 1e9;
    assert_eq!(row["sequential_nj"], format!("{seq:.3}"));
    assert!(e.markdown().contains("| fir | B-simd |"));
    assert!(e.markdown().contains("qcnn B-simd (400000 cycles);"));
}

#[test]
fn cv32e40p_outputs_are_captured_by_the_sram_clock_and_picorv32s_are_not() {
    let libs: [&Path; 0] = [];
    let script = |core| {
        recant_baseline::pnr::script(
            Gating::Gated,
            core,
            Path::new("/p"),
            &libs,
            Path::new("synth.v"),
        )
    };
    let cv = script(Core::Cv32e40p);
    let latency = design::CV32E40P_SRAM_CLOCK_LATENCY_PS;
    assert!(cv.contains(&format!(
        "create_clock -name sram_clk -period 2000\nset_clock_latency -source {latency} [get_clocks sram_clk]\nset_output_delay 400 -clock sram_clk [all_outputs]\n"
    )));
    assert!(cv.contains("set_input_delay 400 -clock clk "));
    assert!(cv.contains("report_clock_latency -clocks clk"));
    // dotted instances renamed before extraction and the written outputs
    let rename = cv.find("$inst rename $new").expect("rename");
    assert!(rename < cv.find("extract_parasitics").unwrap());
    let pico = script(Core::PicoRV32);
    assert!(pico.contains("set_output_delay 400 -clock clk [all_outputs]\n"));
    assert!(!pico.contains("sram_clk") && !pico.contains("report_clock_latency"));
    assert!(!pico.contains("rename"));
    assert!(!pico.contains("set_placement_padding") && !pico.contains("repair_tie_fanout"));
}

#[test]
fn energy_b_failures_flags_each_gate_level_defect() {
    let fir = recant_baseline::workload::index("fir").unwrap();
    let hash = HashLine {
        k: 0,
        start: 1,
        cycles: 9_014,
        fetches: 6_954,
        hash: 0xdead_beef,
    };
    let make = |mutate: &dyn Fn(&mut GateB)| {
        let mut r = recorded_run(fir, SIMD);
        r.sim.results = recant_baseline::workload::golden(fir).to_vec();
        r.sim.workload = Some(fir as u64);
        r.rtl = r.sim.clone();
        r.hash = (Some(hash.clone()), Some(hash.clone()));
        r.image_hash = (Some(0x1234), 0x1234);
        let clocks = r.run.toggles.clock_nets as usize;
        mutate(&mut r);
        let e = EnergyB {
            gating: Gating::Gated,
            runs: vec![r],
            long: Vec::new(),
            interconnects: 100,
            sdf_edits: String::new(),
            rc: Parasitics::default(),
            keys: Keys {
                netlist: 1,
                power: 2,
            },
        };
        let mut f = Vec::new();
        e.failures(clocks, &mut f);
        f
    };

    assert!(make(&|_| {}).is_empty(), "clean run has no failures");
    assert!(
        make(&|r| r.sim.results[0] ^= 1)
            .iter()
            .any(|m| m.contains("!= golden"))
    );
    assert!(
        make(&|r| r.sim.workload = Some(fir as u64 + 1))
            .iter()
            .any(|m| m.contains("selected"))
    );
    assert!(
        make(&|r| r.image_hash.0 = Some(0x9999))
            .iter()
            .any(|m| m.contains("loaded image"))
    );
    assert!(
        make(&|r| r.sim.cycles += 1)
            .iter()
            .any(|m| m.contains("cycles"))
    );
    assert!(
        make(&|r| r.hash.0.as_mut().unwrap().hash ^= 1)
            .iter()
            .any(|m| m.contains("HASH"))
    );
    assert!(
        make(&|r| r.run.toggles.clock_nets += 1)
            .iter()
            .any(|m| m.contains("clock nets"))
    );
    assert!(
        make(&|r| r.run.power.groups.retain(|(g, _)| g != "Sequential"))
            .iter()
            .any(|m| m.contains("no Sequential group"))
    );
    assert!(
        make(&|r| r.run.power.total.total *= 2.0)
            .iter()
            .any(|m| m.contains("reconcile"))
    );
    assert!(
        make(&|r| r.messages.push(("SDF ERROR: bad delay".into(), 1)))
            .iter()
            .any(|m| m.contains("Icarus message not allowed"))
    );
}

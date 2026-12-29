//! Reversible Transformer macros simulated forward and in reverse on ngspice 45.2
//! with the GF180MCU BSIM4 models, and checked with the foundry KLayout DRC and LVS decks.

#[path = "../../recant-netlist/tests/rev_transformer/cases.rs"]
mod cases;
mod silicon_live;

use std::process::Command;

use recant_layout::r4lal::compile::compile_netlist;
use recant_layout::r4lal::library::CellLibrary;
use recant_layout::r4lal::signoff::SignoffSetup;
use recant_netlist::asta_char::ProcessCorner;
use recant_netlist::asta_ingest::{Engine1CharEntry, parse_engine1_char_json};
use recant_netlist::emit_rc::parse_module;
use recant_netlist::r4lal_lower::lower_rc_module_r4lal;
use silicon_live::{Macro, Scratch, check_drc, check_lvs, check_spice};

const MAX_STAR_ERROR: f64 = 0.001;
const MAX_TABLE_ERROR: f64 = 0.02;

fn build(name: &str, width: usize, star: bool, vectors: &[&[u32]]) -> Macro {
    let kernel = cases::kernels().into_iter().find(|k| k.name == name);
    let kernel = kernel.unwrap();
    let m = parse_module(&kernel.path, kernel.source).unwrap();
    let net = lower_rc_module_r4lal(name, &m, width, &[]).unwrap();
    let vectors: Vec<Vec<u32>> = vectors.iter().map(|v| v.to_vec()).collect();
    for v in vectors.iter().chain(&kernel.inputs) {
        let low = |x: &[u32]| -> Vec<u32> { x.iter().map(|w| w & net.mask()).collect() };
        let want = low(&(kernel.reference)(v));
        assert_eq!(net.simulate(&low(v)).unwrap(), want, "{name} {v:?}");
    }
    let lib = CellLibrary::builtin().unwrap();
    let build = compile_netlist(net, lib, &SignoffSetup::measured().unwrap()).unwrap();
    build.verdict().unwrap();
    println!(
        "SIGNOFF {} dC/C={:.3}% Q_breakeven={:.1}",
        build.summary(),
        100.0 * build.asta.balance.raw_delta_c_over_c,
        build.asta.resonant_q.q_breakeven
    );
    Macro {
        build,
        vectors,
        star,
    }
}

fn macros() -> Vec<Macro> {
    vec![
        build("lifting_rotary_mixer", 4, true, &[]),
        build("lifting_rotary_mixer", 8, true, &[]),
        build("bitlinear_ternary_schoolbook", 4, true, &[]),
        build("bitlinear_ternary_schoolbook", 8, true, &[]),
        build("branchless_relu_clamp4", 4, true, &[]),
        build("rev_transformer_microblock4", 4, true, &[]),
    ]
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (ngspice 45.2 + pinned GF180MCU PDK)"]
fn clock_star_and_full_mesh_agree_on_ngspice() {
    for (name, vector) in [
        ("lifting_rotary_mixer", &[3, 5][..]),
        ("bitlinear_ternary_schoolbook", &[3, 5, 9, 12, 6]),
    ] {
        let views = [false, true].map(|star| build(name, 4, star, &[vector]));
        let got = check_spice(&views);
        let ([mesh], [star]) = (&got[0][..], &got[1][..]) else {
            panic!("{name}: {got:?}")
        };
        for (way, k) in [("forward", 0), ("reverse", 1)] {
            let miss = (mesh[k] - star[k]).abs();
            println!("STAR_ERROR {name} {way}: {:.4} pp", 100.0 * miss);
            assert!(miss <= MAX_STAR_ERROR, "{name} {way}: {got:?}");
        }
    }
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (ngspice 45.2 + pinned GF180MCU PDK)"]
fn linear_kernels_run_forward_and_reverse_on_ngspice() {
    check_spice(&[
        build(
            "lifting_rotary_mixer",
            4,
            true,
            &[&[0, 0], &[15, 1], &[10, 7]],
        ),
        build(
            "bitlinear_ternary_schoolbook",
            4,
            true,
            &[&[0, 15, 1, 8, 7], &[10, 5, 15, 3, 12]],
        ),
        build("lifting_rotary_mixer", 8, true, &[&[0xa7, 0x3c]]),
        build(
            "bitlinear_ternary_schoolbook",
            8,
            true,
            &[&[0x5a, 0xc3, 0x7f, 0x91, 0x2e]],
        ),
    ]);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (ngspice 45.2 + pinned GF180MCU PDK)"]
fn relu_clamp_runs_forward_and_reverse_on_ngspice() {
    let vectors: [&[u32]; 4] = [&[1, 3, 6], &[7, 9, 15], &[15, 0, 4], &[8, 5, 1]];
    check_spice(&[build("branchless_relu_clamp4", 4, true, &vectors)]);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (ngspice 45.2 + pinned GF180MCU PDK)"]
fn microblock_runs_forward_and_reverse_on_ngspice() {
    let vectors: [&[u32]; 2] = [&[11, 3, 6, 9, 12], &[4, 14, 1, 10, 7]];
    check_spice(&[build("rev_transformer_microblock4", 4, true, &vectors)]);
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (ngspice 45.2 + pinned GF180MCU PDK)"]
fn committed_cell_tables_reproduce_on_ngspice() {
    let dir = Scratch::new("cell-tables");
    let tool = env!("CARGO_BIN_EXE_recant-rc2gds");
    let run = Command::new(tool)
        .arg("--characterize")
        .arg(&dir.0)
        .output();
    let run = run.unwrap();
    assert!(run.status.success(), "{run:?}");
    let kept = concat!(env!("CARGO_MANIFEST_DIR"), "/rules/r4lal2w");
    for corner in ["tt", "ss", "ff"] {
        let read = |dir: &std::path::Path| {
            let text = std::fs::read_to_string(dir.join(format!("engine1_{corner}.json")));
            parse_engine1_char_json(&text.unwrap()).unwrap()
        };
        let (new, old) = (read(&dir.0), read(kept.as_ref()));
        assert_eq!(new.cells.len(), old.cells.len());
        for (a, b) in new.cells.iter().zip(&old.cells) {
            let sum = |c: &Engine1CharEntry| c.e_adiab_j + c.e_leak_j + c.e_nonadiab_j;
            assert_eq!(a.name, b.name);
            for (x, y) in [
                (sum(a), sum(b)),
                (a.r_on_ohm, b.r_on_ohm),
                (a.c_eff_f, b.c_eff_f),
                (a.c_eff_data0_f, b.c_eff_data0_f),
                (a.c_eff_data1_f, b.c_eff_data1_f),
            ] {
                assert!(
                    (x / y - 1.0).abs() < MAX_TABLE_ERROR,
                    "{corner} {a:?} {b:?}"
                );
            }
        }
    }
}

#[test]
#[ignore = "needs the layout tools (KLayout + the GF180MCU DRC deck)"]
fn foundry_rule_deck_finds_no_violation_in_transformer_macros() {
    check_drc(&macros());
}

#[test]
#[ignore = "needs the layout tools (KLayout + the GF180MCU LVS deck)"]
fn foundry_lvs_deck_matches_transformer_macros_and_their_ballast_ties() {
    check_lvs(&macros());
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: 16-bit measured-cell A-STA signoff"]
fn transformer_16bit_measured_asta_signoff() {
    let lib = CellLibrary::builtin().unwrap();
    let setup = SignoffSetup::measured().unwrap();
    let max_delta_c = 2.0 / 150.0;
    for (name, min_transistors) in [
        ("branchless_relu_clamp", 200_000usize),
        ("rev_transformer_microblock", 600_000usize),
    ] {
        let kernel = cases::kernels()
            .into_iter()
            .find(|k| k.name == name)
            .unwrap();
        let module = parse_module(&kernel.path, kernel.source).unwrap();
        let net = lower_rc_module_r4lal(name, &module, 16, &[]).unwrap();
        let build = compile_netlist(net, lib, &setup).unwrap();
        build.verdict().unwrap();
        assert!(
            build.asta.passed,
            "{name} failed A-STA: {:?}",
            build.asta.violations
        );
        let ss = build
            .asta
            .corners
            .iter()
            .find(|c| c.corner == ProcessCorner::Ss)
            .expect("SS corner present");
        let dc = build.asta.balance.raw_delta_c_over_c;
        let q_min = build.asta.resonant_q.q_breakeven;
        println!(
            "SIGNOFF_16BIT {name}: SS tau_node/T_ramp={:.6} dC/C={:.4}% Q_min={:.2} transistors={} summary=({})",
            ss.worst_rc_to_tramp,
            100.0 * dc,
            q_min,
            build.check.transistors,
            build.summary()
        );
        assert!(
            ss.worst_rc_to_tramp <= 0.1200,
            "{name}: SS tau_node/T_ramp {:.6} > 0.1200",
            ss.worst_rc_to_tramp
        );
        assert!(
            dc <= max_delta_c,
            "{name}: raw_delta_c_over_c {:.6} > {:.6}",
            dc,
            max_delta_c
        );
        assert!(
            build.check.transistors >= min_transistors,
            "{name}: transistors {} < {min_transistors}",
            build.check.transistors
        );
    }
}

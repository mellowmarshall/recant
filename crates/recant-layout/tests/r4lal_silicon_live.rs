//! Small post-route macros simulated forward and in reverse on ngspice 45.2 with
//! the GF180MCU BSIM4 models, and checked with the foundry KLayout DRC and LVS decks.

mod silicon_live;

use recant_layout::r4lal::compile::{Source, compile_rc};
use recant_layout::r4lal::library::CellLibrary;
use recant_layout::r4lal::signoff::SignoffSetup;
use silicon_live::{Macro, check_drc, check_lvs, check_spice};

struct Kernel {
    source: Source<'static>,
    vectors: Vec<Vec<u32>>,
}

fn kernels() -> Vec<Kernel> {
    let source = |name, text, width| Source {
        name,
        text,
        width,
        zero: &[],
    };
    vec![
        Kernel {
            source: source(
                "cuccaro_maj",
                include_str!("../../recant-netlist/kernels/cuccaro_maj.rc"),
                1,
            ),
            vectors: (0..16)
                .map(|v| (0..4).map(|k| (v >> k) & 1).collect())
                .collect(),
        },
        Kernel {
            source: source(
                "rev_accum2",
                include_str!("../../recant-netlist/kernels/rev_accum2.rc"),
                2,
            ),
            vectors: vec![
                vec![0, 0, 0],
                vec![3, 2, 1],
                vec![1, 3, 2],
                vec![3, 3, 3],
                vec![2, 1, 0],
                vec![0, 1, 3],
            ],
        },
        Kernel {
            source: source(
                "adder4",
                include_str!("../../recant-netlist/kernels/adder4.rc"),
                4,
            ),
            vectors: vec![vec![3, 5], vec![15, 9], vec![11, 6], vec![15, 1]],
        },
    ]
}

fn macros() -> Vec<Macro> {
    let lib = CellLibrary::builtin().unwrap();
    let setup = SignoffSetup::analytical();
    let build = |k: Kernel| Macro {
        build: compile_rc(&k.source, lib, &setup).unwrap(),
        vectors: k.vectors,
        star: false,
    };
    kernels().into_iter().map(build).collect()
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools (ngspice 45.2 + pinned GF180MCU PDK)"]
fn post_route_macros_compute_and_uncompute_on_ngspice_with_energy_recovery() {
    check_spice(&macros());
}

#[test]
#[ignore = "needs the layout tools (KLayout + the GF180MCU DRC deck)"]
fn foundry_rule_deck_finds_no_violation_in_any_macro() {
    check_drc(&macros());
}

#[test]
#[ignore = "needs the layout tools (KLayout + the GF180MCU LVS deck)"]
fn foundry_lvs_deck_matches_every_macro_and_its_ballast_ties() {
    check_lvs(&macros());
}

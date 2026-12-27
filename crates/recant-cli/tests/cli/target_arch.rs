#![doc = "Subprocess tests of target selection, extraction, charge and hardware reports."]

use crate::cli_json::{Json, parse};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SWAP: &str =
    "edition \"2026\"\nx y\nprocedure main\n x ^= y; y ^= x; x ^= y\n// run: [1, 2] -> [2, 1]\n";
const MODERN: &str = r#"edition "2027"
v: simd<u32, 4>
a: q16
law identity(x: &mut simd<u32, 4>) {
  rotl_lanes(x, 2)
  rotr_lanes(x, 2)
}
fn main() {
  cant identity(&mut v)
  rotl_lanes(v, 1)
  a += q16::ONE
}
"#;
const BURN: &str = "x y\nprocedure main\n park x; burn y; wake x\n";

fn ok(args: &[&str]) -> String {
    let result = recant(args);
    assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    result.out
}

pub(super) fn json(args: &[&str], exit: Exit) -> (String, Json) {
    let mut cmd = args.to_vec();
    cmd.push("--json");
    let result = recant(&cmd);
    assert_eq!(result.code, exit, "{cmd:?}: {result:?}");
    let doc = parse(&result.out);
    (result.out, doc)
}

fn is_truthy(j: &Json) -> bool {
    match j {
        Json::Null => false,
        Json::Bool(b) => *b,
        Json::Int(n) => *n != 0,
        Json::Float(f) => *f != 0.0,
        Json::Str(s) => !s.is_empty(),
        Json::Arr(a) => !a.is_empty(),
        Json::Obj(o) => !o.is_empty(),
    }
}

fn check_all_models(d: &Json) {
    assert_eq!(d.field("schema").as_str(), "recant.mir.cost_report.v1");
    let prov = d.field("provenance");
    assert!(!prov.field("measured_hardware_energy").as_bool());
    assert_eq!(prov.field("kind").as_str(), "analytical_static_model");
    let projections = d.field("main").field("projections").as_arr();
    let arches: Vec<&str> = projections
        .iter()
        .map(|p| p.field("arch").as_str())
        .collect();
    assert_eq!(
        arches,
        ["pisa-t", "adiabatic-2lal", "optical-mzi", "native-host"]
    );
    assert!(projections.iter().all(|p| {
        p.field("breakdown")
            .field("xor_swap")
            .field("count")
            .as_i64()
            == 3
    }));
    assert_eq!(d.field("main_ranking"), d.field("main").field("ranking"));
    let ranking = d.field("main_ranking").as_arr();
    let ranks: Vec<i64> = ranking.iter().map(|r| r.field("rank").as_i64()).collect();
    assert_eq!(ranks, [1, 2, 3, 4]);
    let mut by_cost: Vec<(f64, &str)> = projections
        .iter()
        .map(|p| (p.field("total_cost").as_f64(), p.field("arch").as_str()))
        .collect();
    by_cost.sort_by(|a, b| a.0.total_cmp(&b.0));
    let want_arches: Vec<&str> = by_cost.into_iter().map(|(_, a)| a).collect();
    let got_arches: Vec<&str> = ranking.iter().map(|r| r.field("arch").as_str()).collect();
    assert_eq!(got_arches, want_arches);
}

#[test]
fn cost_ranks_all_four_models_and_labels_the_units() {
    let file = Temp::with("swap.rc", SWAP);
    let p = file.path().to_str().unwrap();
    let (expected, d) = json(&["cost", p, "--target-arch", "all"], Exit::Ok);
    check_all_models(&d);
    for selector in ["--multi-arch", "--target-arch=all"] {
        let (out, d) = json(&["cost", p, selector], Exit::Ok);
        check_all_models(&d);
        assert_eq!(out, expected);
    }
    let text = ok(&["cost", p, "--target-arch", "all"]);
    assert!(text.contains("measured_hardware_energy: false"));
    assert!(text.contains("#1 pisa-t") && text.contains("xor_swap count=3"));
}

#[test]
fn cost_selects_one_model_across_procedures_and_aliases() {
    let file = Temp::with("modern.rc", MODERN);
    let p = file.path().to_str().unwrap();
    for (short, full, model) in [
        ("pisa", "pisa-t", "pisa-t"),
        ("2lal", "adiabatic-2lal", "adiabatic-2lal"),
        ("s2lal", "adiabatic-s2lal", "adiabatic-2lal"),
        ("optical", "optical-mzi", "optical-mzi"),
        ("native", "native-host", "native-host"),
    ] {
        let one = |v: &str| {
            let (raw, d) = json(&["cost", p, "--target-arch", v], Exit::Ok);
            assert!(
                !d.field("provenance")
                    .field("measured_hardware_energy")
                    .as_bool()
            );
            assert_eq!(d.field("procs").as_arr().len(), 1);
            assert_eq!(d.field("main_ranking"), d.field("main").field("ranking"));
            for proc in std::iter::once(d.field("main")).chain(d.field("procs").as_arr()) {
                let projs: Vec<&str> = proc
                    .field("projections")
                    .as_arr()
                    .iter()
                    .map(|p| p.field("arch").as_str())
                    .collect();
                assert_eq!(projs, [model]);
                let ranks: Vec<(&str, i64)> = proc
                    .field("ranking")
                    .as_arr()
                    .iter()
                    .map(|r| (r.field("arch").as_str(), r.field("rank").as_i64()))
                    .collect();
                assert_eq!(ranks, [(model, 1)]);
            }
            raw
        };
        assert_eq!(one(short), one(full));
    }
}

#[test]
fn markdown_escapes_paths_and_keeps_single_target_ranking() {
    let source = Temp::with("a|b`z\nfile\x1bone\x08two\tthree\x7ffour.rc", SWAP);
    let p = source.path().to_str().unwrap();
    let md = ok(&["cost", p, "--target-arch", "optical", "--markdown"]);
    assert!(!md.contains(['\x1b', '\x08', '\t', '\x7f']));
    assert!(
        md.contains("a\\|b&#96;z file one two three four.rc"),
        "{md}"
    );
    assert!(md.contains("Architecture Ranking") && md.contains("optical-mzi"));
    assert!(!md.contains("native-host"));
    assert!(md.contains("measured_hardware_energy = false"));
}

#[test]
fn charge_inventory_distinguishes_burns_and_faults() {
    let modern = Temp::with("modern.rc", MODERN);
    let clean = modern.path().to_str().unwrap();
    let (_, d) = json(&["cost", clean, "--charge-audit"], Exit::Ok);
    assert_eq!(d.field("classification").as_str(), "ZeroBurn");
    assert!(d.field("sound").as_bool() && d.field("involution").field("holds").as_bool());
    assert!(!is_truthy(d.field("sites")));

    let burn = Temp::with("burn.rc", BURN);
    let p = burn.path().to_str().unwrap();
    let (_, d) = json(&["cost", p, "--charge-audit"], Exit::Ok);
    assert_eq!(d.field("classification").as_str(), "BoundedBurn");
    assert!(d.field("involution").field("holds").as_bool());
    let kinds: Vec<&str> = d
        .field("sites")
        .as_arr()
        .iter()
        .map(|s| s.field("kind").as_str())
        .collect();
    assert_eq!(kinds, ["park", "burn", "wake"]);
    assert_eq!(
        d.field("op_ratios")
            .field("worst_case_erased_bits")
            .as_i64(),
        32
    );

    let text = ok(&["cost", p, "--charge-audit"]);
    assert!(text.contains("BoundedBurn") && text.contains("involution holds: true"));
    assert!(text.contains("park=1 wake=1 burn=1"));
    let (_, d) = json(
        &[
            "cost",
            p,
            "--charge-audit",
            "--target-arch=all",
            "--zero-burn",
        ],
        Exit::Diagnostics,
    );
    assert_eq!(
        d.field("charge_audit").field("classification").as_str(),
        "BoundedBurn"
    );
    assert_eq!(
        d.field("cost_report").field("main_ranking").as_arr().len(),
        4
    );

    let invalid = Temp::with("fault.rc", "x y\nprocedure main\n park x; y ^= x; wake x\n");
    let p = invalid.path().to_str().unwrap();
    let (_, d) = json(&["cost", p, "--charge-audit"], Exit::Diagnostics);
    assert_eq!(d.field("classification").as_str(), "ChargeFault");
    assert!(!d.field("sound").as_bool() && is_truthy(d.field("park_violations")));
    assert_eq!(recant(&["cost", p]).code, Exit::Diagnostics);
}

#[test]
fn target_runs_match_exact_forward_and_backward_stores() {
    for (source, start, end, forward, backward) in [
        (SWAP, "5,7", "7,5", "[7, 5]\n", "[5, 7]\n"),
        (
            MODERN,
            "0,0,0,0,1,2,3,4",
            "65536,0,0,0,2,3,4,1",
            "[65536, 0, 0, 0, 2, 3, 4, 1]\n",
            "[0, 0, 0, 0, 1, 2, 3, 4]\n",
        ),
    ] {
        let file = Temp::with("program.rc", source);
        let p = file.path().to_str().unwrap();
        for (store, want, inverse) in [(start, forward, false), (end, backward, true)] {
            let mut args = vec!["run", p, "--store", store];
            if inverse {
                args.push("--backward");
            }
            assert_eq!(ok(&args), want);
            for target in ["2lal", "s2lal", "optical", "native", "pisa-t"] {
                let mut opt = args.clone();
                opt.extend(["--opt", "--target-arch", target]);
                assert_eq!(ok(&opt), want, "{opt:?}");
            }
        }
    }
}

#[test]
fn target_extraction_changes_cost_cgen_and_netlist() {
    let swap = Temp::with("swap.rc", SWAP);
    let xor = Temp::with(
        "xor.rc",
        "edition \"2026\"\nx y z\nprocedure main\n x ^= y; x ^= z\n",
    );
    for (target, model, swap_depth, swap_cost) in
        [("pisa", "pisa-t", 2, 1), ("optical", "optical-mzi", 0, 37)]
    {
        let opts = ["--opt", "--target-arch", target];
        let check =
            |file: &Temp, (count, depth, total): (i64, i64, i64), (swaps, cnots): (i64, i64)| {
                let p = file.path().to_str().unwrap();
                let (_, d) = json(&[&["cost", p][..], &opts].concat(), Exit::Ok);
                assert_eq!(d.field("main").field("instr_count").as_i64(), count);
                let projs = d.field("main").field("projections").as_arr();
                assert_eq!(projs.len(), 1);
                let row = &projs[0];
                assert_eq!(row.field("arch").as_str(), model);
                assert_eq!(
                    row.field("breakdown")
                        .field("xor_swap")
                        .field("count")
                        .as_i64(),
                    count
                );
                assert_eq!(row.field("depth").as_i64(), depth);
                assert_eq!(row.field("total_cost").as_f64(), total as f64);

                let c = ok(&[&["cgen", p][..], &opts].concat());
                assert_eq!(c, ok(&[&["build", p, "--emit", "c"][..], &opts].concat()));
                let (_, d) = json(
                    &[&["netlist", p, "--signoff", "--width", "2"][..], &opts].concat(),
                    Exit::Ok,
                );
                assert_eq!(d.field("verdict").as_str(), "Pass");
                assert!(d.field("equivalence_passed").as_bool());
                assert_eq!(
                    d.field("resources").field("coverage").as_str(),
                    "exhaustive"
                );
                let gates = d.field("resources").field("structural").field("gates");
                assert_eq!(
                    (gates.field("swap").as_i64(), gates.field("cnot").as_i64()),
                    (swaps, cnots)
                );
                c
            };
        let c = check(&swap, (1, swap_depth, swap_cost), (2, 0));
        assert!(c.contains("v[0] = v[1]; v[1] = rc_w;"));
        assert!(!c.contains("v[0] ^= v[1];"));
        if target == "pisa" {
            let c = check(&xor, (1, 2, 1), (0, 10));
            assert!(c.contains("v[0] ^= (v[1] ^ v[2]);"));
        } else {
            let c = check(&xor, (2, 2, 131), (0, 4));
            assert!(c.contains("v[0] ^= v[1];") && c.contains("v[0] ^= v[2];"));
        }
    }
}

#[test]
fn netlist_backend_and_phase_selection_verify_source_vectors() {
    let file = Temp::with("swap.rc", SWAP);
    let p = file.path().to_str().unwrap();
    let run_arch = |arch: &str| {
        let (_, d) = json(
            &[
                "netlist",
                p,
                "--opt",
                "--target-arch",
                arch,
                "--top",
                "dut",
                "--width",
                "2",
                "--verify",
            ],
            Exit::Ok,
        );
        assert_eq!(d.field("verified_vectors").as_i64(), 1);
        d
    };
    let d = run_arch("2lal");
    assert_eq!(d.field("schema").as_str(), "recant.netlist.v1");
    assert!(d.field("verilog").as_str().contains("module dut"));
    let d = run_arch("optical-mzi");
    assert!(d.field("reverse_verified").as_bool());
    assert_eq!(d.field("gates").field("swap").as_i64(), 2);
    assert_eq!(d.field("gates").field("cnot").as_i64(), 0);
    let d = run_arch("adiabatic-s2lal");
    assert_eq!(d.field("netlist").field("family").as_str(), "S2LAL");
    let phases: Vec<&str> = d
        .field("phases")
        .as_arr()
        .iter()
        .map(|ph| ph.field("phase").as_str())
        .collect();
    assert_eq!(
        phases,
        ["ph1", "ph2", "ph3", "ph4", "ph5", "ph6", "ph7", "ph8"]
    );

    let deck = ok(&[
        "netlist",
        p,
        "--target-arch",
        "s2lal",
        "--top",
        "dut",
        "--width",
        "2",
    ]);
    assert!(deck.contains(".subckt dut ph1 ph2 ph3 ph4 ph5 ph6 ph7 ph8"));
    assert!(deck.contains("Vph8 ph8 0 SIN") && deck.contains("UNCALIBRATED"));
}

#[test]
fn signoff_reports_equivalence_coverage_timing_and_failure() {
    let file = Temp::with("swap.rc", SWAP);
    let p = file.path().to_str().unwrap();
    for flag in ["--multi-arch-report", "--signoff"] {
        let (_, d) = json(&["netlist", p, flag, "--width", "2"], Exit::Ok);
        assert_eq!(d.field("verdict").as_str(), "Pass");
        assert!(d.field("equivalence_passed").as_bool());
        let r = d.field("resources");
        assert_eq!(r.field("coverage").as_str(), "exhaustive");
        assert_eq!(r.field("vectors").as_i64(), 16);
        let s = r.field("structural");
        assert!(s.field("gates").field("verilog_lines").as_i64() > 0);
        assert!(s.field("optical").field("eligible").as_bool());
        assert!(is_truthy(s.field("2LAL_dual_rail")));
        assert!(is_truthy(s.field("S2LAL_quad_rail")));
        let t = d.field("timing");
        assert!(t.field("verilog").field("gate_count").as_i64() > 0);
        assert!(t.field("optical").field("mzi_count").as_i64() > 0);
        assert_eq!(t.field("2LAL").field("phases").as_arr().len(), 4);
        assert_eq!(t.field("S2LAL").field("phases").as_arr().len(), 8);
    }
    let md = ok(&["netlist", p, "--width", "2", "--signoff", "--markdown"]);
    assert!(md.contains("Cross-target equivalence") && md.contains("## Timing"));
    let burn = Temp::with("burn.rc", BURN);
    let (_, d) = json(
        &["netlist", burn.path().to_str().unwrap(), "--signoff"],
        Exit::Diagnostics,
    );
    assert_eq!(d.field("verdict").as_str(), "Fail");
    assert!(!d.field("equivalence_passed").as_bool());
    assert!(is_truthy(d.field("reasons")) && d.field("timing").is_null());
}

#[test]
fn invalid_selectors_fail_before_reading_input() {
    for command in ["cost", "run", "cgen", "build", "netlist"] {
        let result = recant(&[command, "missing.rc", "--opt", "--target-arch", "bogus"]);
        assert_eq!(result.code, Exit::Usage, "{result:?}");
        for value in [
            "--target-arch",
            "bogus",
            "pisa",
            "2lal",
            "s2lal",
            "native",
            "optical",
        ] {
            assert!(result.err.contains(value), "{result:?}");
        }
    }
    for flags in [
        &["run", "x", "--opt", "--target-arch=all"][..],
        &["cost", "x", "--target-arch=bogus"],
        &["run", "x", "--target-arch", "native"],
        &["cost", "x", "--target-arch=2lal", "--multi-arch"],
        &["cost", "x", "--target-arch=all", "--target-arch", "pisa"],
        &["netlist", "x", "--target", "cmos", "--target-arch=optical"],
        &["netlist", "x", "--target-arch", "pisa"],
        &["netlist", "x", "--target-arch", "native"],
        &["netlist", "x", "--signoff", "--markdown", "--json"],
    ] {
        assert_eq!(recant(flags).code, Exit::Usage, "{flags:?}");
    }
    for report in ["--signoff", "--multi-arch-report"] {
        for arch in ["pisa", "native", "2lal", "s2lal", "optical"] {
            let result = recant(&["netlist", "x", "--target-arch", arch, report]);
            assert_eq!(result.code, Exit::Usage, "{arch} {report}: {result:?}");
            assert!(result.err.contains("--opt"), "{result:?}");
        }
        for target in ["cmos", "optical"] {
            let mut flags = vec!["netlist", "x", "--target", target, report];
            assert_eq!(recant(&flags).code, Exit::Usage, "{flags:?}");
            flags.push("--opt");
            assert_eq!(recant(&flags).code, Exit::Usage, "{flags:?}");
        }
    }
}

#[test]
fn agent_docs_and_command_reference_cover_target_flags() {
    let root = crate::support::root();
    recant_cli::agent_docs::check_sync(&root).unwrap();
    let mut docs = vec![
        ok(&["--help"]),
        ok(&["man"]).replace("\\-", "-"),
        std::fs::read_to_string(root.join("SKILL.md")).unwrap(),
        std::fs::read_to_string(root.join("llms.txt")).unwrap(),
    ];
    for shell in ["bash", "zsh", "fish"] {
        docs.push(ok(&["completions", shell]));
    }
    for doc in docs {
        for token in [
            "target-arch",
            "multi-arch",
            "charge-audit",
            "signoff",
            "adiabatic-s2lal",
            "optical-mzi",
            "native-host",
            "pisa-t",
            "cgen",
        ] {
            assert!(doc.contains(token), "{token} absent from {:.80}", doc);
        }
    }
}

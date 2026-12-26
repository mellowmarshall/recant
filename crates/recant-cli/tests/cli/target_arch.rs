#![doc = "Subprocess tests of target selection, extraction, charge and hardware reports."]

use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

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

pub(super) fn json(args: &[&str], exit: Exit, check: &str) -> String {
    let mut cmd = args.to_vec();
    cmd.push("--json");
    let result = recant(&cmd);
    assert_eq!(result.code, exit, "{cmd:?}: {result:?}");
    let script = format!(
        "import json, sys
def reject(value):
    raise ValueError(value)
def unique(pairs):
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ValueError('duplicate JSON key')
    return obj
d = json.load(sys.stdin, parse_constant=reject, object_pairs_hook=unique)
json.dumps(d, allow_nan=False)
{check}"
    );
    let mut child = Command::new("python3")
        .args(["-c", &script])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(result.out.as_bytes())
        .unwrap();
    let validation = child.wait_with_output().unwrap();
    assert!(
        validation.status.success(),
        "{cmd:?}: {}\n{}",
        String::from_utf8_lossy(&validation.stderr),
        result.out
    );
    result.out
}

#[test]
fn cost_ranks_all_four_models_and_labels_the_units() {
    let file = Temp::with("swap.rc", SWAP);
    let p = file.path().to_str().unwrap();
    let check = r#"
assert d['schema'] == 'recant.mir.cost_report.v1'
assert d['provenance']['measured_hardware_energy'] is False
assert d['provenance']['kind'] == 'analytical_static_model'
projections = d['main']['projections']
assert [p['arch'] for p in projections] == ['pisa-t','adiabatic-2lal','optical-mzi','native-host']
assert all(p['breakdown']['xor_swap']['count'] == 3 for p in projections)
assert d['main_ranking'] == d['main']['ranking']
assert [r['rank'] for r in d['main_ranking']] == [1,2,3,4]
assert [r['arch'] for r in d['main_ranking']] == [p['arch'] for p in sorted(projections,key=lambda p:p['total_cost'])]
"#;
    let expected = json(&["cost", p, "--target-arch", "all"], Exit::Ok, check);
    for selector in ["--multi-arch", "--target-arch=all"] {
        assert_eq!(json(&["cost", p, selector], Exit::Ok, check), expected);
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
        let check = format!(
            r#"
assert d['provenance']['measured_hardware_energy'] is False
assert len(d['procs']) == 1
assert d['main_ranking'] == d['main']['ranking']
for proc in [d['main'], *d['procs']]:
    assert [p['arch'] for p in proc['projections']] == ['{model}']
    assert [(r['arch'], r['rank']) for r in proc['ranking']] == [('{model}',1)]
"#
        );
        let one = |v: &str| json(&["cost", p, "--target-arch", v], Exit::Ok, &check);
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
    json(
        &["cost", clean, "--charge-audit"],
        Exit::Ok,
        "assert d['classification']=='ZeroBurn' and d['sound'] and d['involution']['holds'] and not d['sites']",
    );
    let burn = Temp::with("burn.rc", BURN);
    let p = burn.path().to_str().unwrap();
    json(
        &["cost", p, "--charge-audit"],
        Exit::Ok,
        r#"
assert d['classification'] == 'BoundedBurn' and d['involution']['holds']
assert [s['kind'] for s in d['sites']] == ['park','burn','wake']
assert d['op_ratios']['worst_case_erased_bits'] == 32
"#,
    );
    let text = ok(&["cost", p, "--charge-audit"]);
    assert!(text.contains("BoundedBurn") && text.contains("involution holds: true"));
    assert!(text.contains("park=1 wake=1 burn=1"));
    json(
        &[
            "cost",
            p,
            "--charge-audit",
            "--target-arch=all",
            "--zero-burn",
        ],
        Exit::Diagnostics,
        "assert d['charge_audit']['classification']=='BoundedBurn' and len(d['cost_report']['main_ranking'])==4",
    );
    let invalid = Temp::with("fault.rc", "x y\nprocedure main\n park x; y ^= x; wake x\n");
    let p = invalid.path().to_str().unwrap();
    json(
        &["cost", p, "--charge-audit"],
        Exit::Diagnostics,
        "assert d['classification']=='ChargeFault' and not d['sound'] and d['park_violations']",
    );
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
        let check = |file: &Temp, (count, depth, total), (swaps, cnots)| {
            let p = file.path().to_str().unwrap();
            json(
                &[&["cost", p][..], &opts].concat(),
                Exit::Ok,
                &format!(
                    r#"
assert d['main']['instr_count'] == {count}
row, = d['main']['projections']
assert row['arch'] == '{model}'
assert row['breakdown']['xor_swap']['count'] == {count}
assert (row['depth'], row['total_cost']) == ({depth}, {total})
"#
                ),
            );
            let c = ok(&[&["cgen", p][..], &opts].concat());
            assert_eq!(c, ok(&[&["build", p, "--emit", "c"][..], &opts].concat()));
            json(
                &[&["netlist", p, "--signoff", "--width", "2"][..], &opts].concat(),
                Exit::Ok,
                &format!(
                    r#"
assert d['verdict'] == 'Pass' and d['equivalence_passed']
assert d['resources']['coverage'] == 'exhaustive'
gates = d['resources']['structural']['gates']
assert (gates['swap'], gates['cnot']) == ({swaps}, {cnots})
"#
                ),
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
    for (arch, check) in [
        (
            "2lal",
            "assert d['schema']=='recant.netlist.v1' and 'module dut' in d['verilog']",
        ),
        (
            "optical-mzi",
            "assert d['reverse_verified'] and d['gates']['swap']==2 and d['gates']['cnot']==0",
        ),
        (
            "adiabatic-s2lal",
            "assert d['netlist']['family']=='S2LAL' and [p['phase'] for p in d['phases']]==['ph'+str(i) for i in range(1,9)]",
        ),
    ] {
        json(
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
            &format!("assert d['verified_vectors']==1\n{check}"),
        );
    }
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
        json(
            &["netlist", p, flag, "--width", "2"],
            Exit::Ok,
            r#"
assert d['verdict']=='Pass' and d['equivalence_passed'] is True
r = d['resources']
assert r['coverage']=='exhaustive' and r['vectors']==16
s = r['structural']
assert s['gates']['verilog_lines']>0 and s['optical']['eligible']
assert s['2LAL_dual_rail'] and s['S2LAL_quad_rail']
t = d['timing']
assert t['verilog']['gate_count']>0 and t['optical']['mzi_count']>0
assert len(t['2LAL']['phases'])==4 and len(t['S2LAL']['phases'])==8
"#,
        );
    }
    let md = ok(&["netlist", p, "--width", "2", "--signoff", "--markdown"]);
    assert!(md.contains("Cross-target equivalence") && md.contains("## Timing"));
    let burn = Temp::with("burn.rc", BURN);
    json(
        &["netlist", burn.path().to_str().unwrap(), "--signoff"],
        Exit::Diagnostics,
        "assert d['verdict']=='Fail' and not d['equivalence_passed'] and d['reasons'] and d['timing'] is None",
    );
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
    let root = crate::tiers::root();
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

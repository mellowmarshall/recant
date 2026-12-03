use crate::support::{Ran, Temp, example, examples_dir, no_tools, recant, recant_in, recant_tools};
use recant_cli::exit::Exit;
use std::process::Command;

fn kernel() -> String {
    examples_dir()
        .join("scoped/chacha_qr_proc.rc")
        .display()
        .to_string()
}

fn json(r: &Ran, assertions: &str) {
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let script = format!("import sys, json, math\ns=json.loads(sys.argv[1])\n{assertions}");
    let out = Command::new("python3")
        .args(["-I", "-c", &script, &r.out])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{r:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn diff_real_kernel_identity_is_exact_and_deterministic() {
    for file in [
        kernel(),
        examples_dir()
            .join("scoped/with_feistel.rc")
            .display()
            .to_string(),
    ] {
        let r = recant(&["diff", &file, &file, "--json"]);
        assert_eq!(r, recant(&["diff", &file, &file, "--json"]));
        json(
            &r,
            "assert s['schema']=='recant.diff.v1'\nassert s['energy_runs']>0\nfor group in [s['totals'], *s['procedures'].values()]:\n for k,v in group.items():\n  assert v['base']==v['target'], (k,v)\n  if isinstance(v['base'], (float,int)):\n   assert v['delta']==0 and v['percent_change']==0, (k,v)\nfor k in ['pisa_words','pisa_steps','rmir_steps','cost_data','cost_erased_bits','cost_fanouts','cost_parks','cost_memory','cost_control']:\n assert sum(p[k]['base'] for p in s['procedures'].values())==s['totals'][k]['base'], k",
        );
    }
}

#[test]
fn diff_real_kernel_added_operations_in_all_formats() {
    let file = kernel();
    let source = example("scoped/chacha_qr_proc.rc");
    let target = Temp::with("diff-more.rc", &(source + ";\n  out += 1;\n  burn out\n"));
    let target = target.path().to_str().unwrap();
    let r = recant(&["diff", &file, target, "--json"]);
    json(
        &r,
        "t=s['totals']\nassert len(s['vectors'])==2 and s['energy_runs']==2\nfor k,d in [('pisa_words',3),('pisa_steps',6),('rmir_steps',4),('cost_data',1),('cost_erased_bits',32),('cost_fanouts',0),('cost_control',0),('cost_parks',0),('cost_memory',0)]:\n assert t[k]['delta']==d, (k,t[k])\nfor k in ['pisa_words','pisa_steps','rmir_energy_aj_lo','rmir_energy_aj_hi','pisa_energy_aj_lo','pisa_energy_aj_hi']:\n assert t[k]['delta']>0, (k,t[k])\n assert t[k]['delta']==t[k]['target']-t[k]['base']\nfor level in ['rmir','pisa']:\n for end in ['lo','hi']:\n  for side in ['base','target']:\n   assert math.isclose(t[level+'_energy_nj_'+end][side],t[level+'_energy_aj_'+end][side]*1e-9, rel_tol=1e-14)\nfor k,d in [('rmir_energy_aj_lo',30655254.0468),('rmir_energy_aj_hi',91704415.807),('pisa_energy_aj_lo',60955254.0468),('pisa_energy_aj_hi',170084415.807)]:\n assert math.isclose(t[k]['delta'],d, rel_tol=1e-13), (k,t[k])\nassert t['cost_erased_bits']['percent_change'] is None",
    );
    for flags in [
        vec!["diff", &file, target],
        vec!["diff", &file, target, "--markdown"],
    ] {
        let r = recant(&flags);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        for word in [
            "Base",
            "Target",
            "Delta",
            "% Change",
            "cost_erased_bits",
            "pisa_words",
            "rmir_steps",
            "pisa_steps",
            "energy_aj",
            "main",
        ] {
            assert!(r.out.contains(word), "{word}: {}", r.out);
        }
        for (key, base, target, delta) in [
            ("pisa_words", 59.0, 62.0, 3.0),
            ("pisa_steps", 124.0, 130.0, 6.0),
            ("rmir_steps", 88.0, 92.0, 4.0),
            ("cost_data", 61.0, 62.0, 1.0),
            ("cost_erased_bits", 0.0, 32.0, 32.0),
            (
                "rmir_energy_aj_lo",
                204034399.7316,
                234689653.7784,
                30655254.0468,
            ),
            (
                "pisa_energy_aj_hi",
                2452503384.859,
                2622587800.666,
                170084415.807,
            ),
        ] {
            let row: Vec<_> = r
                .out
                .lines()
                .map(|l| {
                    l.split(['|', ' '])
                        .filter(|v| !v.is_empty())
                        .collect::<Vec<_>>()
                })
                .find(|v| v.len() >= 5 && v[0] == "TOTAL" && v[1] == key)
                .unwrap();
            for (cell, want) in row[2..5].iter().zip([base, target, delta]) {
                let got: f64 = cell.parse().unwrap();
                assert!(
                    (got - want).abs() <= want.abs() * 1e-6,
                    "{key}: {got} vs {want}"
                );
            }
        }
        if flags.contains(&"--markdown") {
            assert!(
                r.out
                    .contains("| main | cost_erased_bits | 0 | 32 | 32 | n/a |")
            );
        }
    }
}

#[test]
fn diff_revision_matches_committed_kernel_and_modified_copy() {
    let file = examples_dir().join("scoped/with_feistel.rc");
    let source = std::fs::read_to_string(&file).unwrap();
    let target = Temp::with("diff-revision.rc", &(source + ";\n  b.l += 1\n"));
    let root = examples_dir().join("../../..");
    let r = recant_in(
        &root,
        &[
            "diff",
            "HEAD:spec/lang/examples/scoped/with_feistel.rc",
            target.path().to_str().unwrap(),
            "--json",
        ],
    );
    json(
        &r,
        "assert s['base'].startswith('HEAD:')\nassert s['totals']['cost_data']['delta']==1\nassert s['totals']['pisa_words']['delta']>0\nassert s['energy_runs']==3",
    );
}

#[test]
fn diff_reports_input_and_flag_errors_and_missing_solver() {
    let file = kernel();
    for args in [
        vec!["diff"],
        vec!["diff", &file],
        vec!["diff", &file, &file, "--unknown"],
        vec!["diff", &file, &file, "--json", "--markdown"],
        vec!["diff", &file, &file, "--params"],
        vec!["diff", &file, &file, "--json", "--json"],
    ] {
        assert_eq!(recant(&args).code, Exit::Usage);
    }
    assert_eq!(
        recant(&["diff", &file, "/no-such-recant-diff-input.rc"]).code,
        Exit::Io
    );
    let bad = Temp::with(
        "diff-broken.rc",
        &(example("scoped/chacha_qr_proc.rc") + ";\n  out +=\n"),
    );
    let r = recant(&["diff", &file, bad.path().to_str().unwrap()]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let r = recant_tools(&["diff", &file, &file, "--prove"], &no_tools());
    assert_eq!(r.code, Exit::Diagnostics);
    assert!(r.err.contains("--prove: no Z3"), "{r:?}");
}

#[test]
fn diff_revision_resolves_imports_from_its_own_tree() {
    let root = examples_dir().join("../../..");
    let file = examples_dir().join("scoped/q16_import.rc");
    let r = recant_in(
        &root,
        &[
            "diff",
            "HEAD:spec/lang/examples/scoped/q16_import.rc",
            file.to_str().unwrap(),
            "--json",
        ],
    );
    json(
        &r,
        "for group in [s['totals'], *s['procedures'].values()]:\n for k,v in group.items():\n  assert v['base']==v['target'], (k,v)",
    );
}

#[test]
fn diff_zero_store_fallback_and_custom_parameters() {
    let src = example("scoped/chacha_qr_proc.rc")
        .lines()
        .filter(|l| !l.starts_with("// run:"))
        .collect::<Vec<_>>()
        .join("\n");
    let file = Temp::with("diff-zero.rc", &src);
    let file = file.path().to_str().unwrap();
    let params = examples_dir().join("../../../crates/recant-energy/params/stage2_1mhz.params");
    let r = recant(&[
        "diff",
        file,
        file,
        "--json",
        "--params",
        params.to_str().unwrap(),
    ]);
    json(
        &r,
        "assert len(s['vectors'])==1 and s['vectors'][0]['store'] is None\nassert s['energy_runs']==1\nassert 'UNCALIBRATED' in s['totals']['pisa_calibration']['base']\nassert s['totals']['pisa_words']['delta']==0",
    );
}

#[test]
#[ignore = "needs Z3: live proof transitions on the committed ChaCha quarter round"]
fn diff_live_z3_proved_refuted_unknown_and_no_contracts() {
    let temp = Temp::new("diff-z3");
    let tools = crate::check_gate::fresh_tools(&temp);
    let file = kernel();
    let src = example("scoped/chacha_qr_proc.rc");
    let refuted = Temp::with(
        "diff-refuted.rc",
        &src.replacen("== old(a) + old(b)", "== old(a) + old(b) + 1", 1),
    );
    let unknown = Temp::with(
        "diff-vacuous.rc",
        &src.replacen(
            "\nprocedure qr(a, b, c, d)",
            "\nprocedure qr(a, b, c, d)\n  requires 0",
            1,
        ),
    );
    let start = src.find("  ensures a").unwrap();
    let end = src.find("  a += b;").unwrap();
    let none = Temp::with(
        "diff-no-contract.rc",
        &format!("{}{}", &src[..start], &src[end..]),
    );
    for (target, want) in [
        (&refuted, "Refuted"),
        (&unknown, "Unknown"),
        (&none, "NoContracts"),
    ] {
        let r = recant_tools(
            &[
                "diff",
                &file,
                target.path().to_str().unwrap(),
                "--json",
                "--prove",
            ],
            &tools,
        );
        json(
            &r,
            &format!(
                "v=s['prove']['verdicts']['overall']\nassert v['base']=='Proved', v\nassert v['target']=='{want}', v\nassert v['transition']=='Proved -> {want}'\nassert s['prove']['base']['solver'].startswith('z3 ')"
            ),
        );
    }
    std::fs::remove_dir_all(tools).unwrap();
}

#[test]
fn diff_loop_bounds_and_stopped_vectors_remain_explicit() {
    let base = examples_dir().join("sum_loop.rc");
    let src = example("sum_loop.rc")
        .replace("from x0 == 0", "from x1 == 0")
        .replace("until x0 == x2", "until x0 * x0 == 25");
    let target = Temp::with("diff-loop-bound.rc", &src);
    let r = recant(&[
        "diff",
        base.to_str().unwrap(),
        target.path().to_str().unwrap(),
        "--json",
    ]);
    json(
        &r,
        "t=s['totals']\nassert t['cost_status']['transition']=='bounded -> unbounded', t\nassert t['cost_data']['target'] is None and t['cost_data']['delta'] is None\nassert s['procedures']['main']['cost_status']['target']=='unbounded'\nassert s['energy_runs']==2\nassert t['rmir_stopped_runs']['base']==1 and t['rmir_stopped_runs']['target']==1\nassert t['pisa_stopped_runs']['base']==0 and t['pisa_stopped_runs']['target']==0",
    );
}

#[test]
fn diff_refuses_mismatched_memory_store_widths_empty_and_tree_revs() {
    let m2 = Temp::with(
        "diff-m2.rc",
        "// run: [0, 1] m [5, 6] -> [0, 5] m [1, 6]\ni\nt\nprocedure main\n  t <=> m[i]\n",
    );
    let m3 = Temp::with(
        "diff-m3.rc",
        "// run: [0, 1, 0] m [5, 6] -> [0, 5, 0] m [1, 6]\ni\nt\nu\nprocedure main\n  t <=> m[i]\n",
    );
    let r = recant(&[
        "diff",
        m2.path().to_str().unwrap(),
        m3.path().to_str().unwrap(),
    ]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(r.err.contains("mismatched store widths"), "{r:?}");

    let chacha = examples_dir().join("scoped/chacha_qr_proc.rc");
    let empty_rev = recant(&["diff", "HEAD:", chacha.to_str().unwrap()]);
    assert_eq!(empty_rev.code, Exit::Usage, "{empty_rev:?}");
    assert!(
        empty_rev.err.contains("revision path must name a file"),
        "{empty_rev:?}"
    );

    let tree_rev = recant(&["diff", "HEAD:spec/lang/examples", chacha.to_str().unwrap()]);
    assert_eq!(tree_rev.code, Exit::Usage, "{tree_rev:?}");
    assert!(
        tree_rev.err.contains("expected a file blob"),
        "{tree_rev:?}"
    );
}

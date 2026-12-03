use crate::support::{Ran, Temp, csv, example, examples_dir, recant, recant_in};
use recant_cli::exit::Exit;
use recant_energy::{WORD_BITS, calibrate::PICKS};
use recant_engine::prices::{Prices, Tables};
use recant_syntax::runs::{Outcome, Run, runs};
use std::fs;
use std::path::Path;
use std::process::Command;

fn json(r: &Ran, assertions: &str) {
    let code = format!("import sys,json\ns=json.loads(sys.stdin.read())\n{assertions}");
    let file = Temp::with("lint.json", &r.out);
    let out = Command::new("python3")
        .args(["-I", "-c", &code])
        .stdin(fs::File::open(file.path()).unwrap())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{r:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn lint(path: &Path, flags: &[&str]) -> Ran {
    let mut args = vec!["lint", path.to_str().unwrap()];
    args.extend_from_slice(flags);
    recant(&args)
}

fn mir(path: &Path) -> String {
    let r = recant(&["mir", path.to_str().unwrap()]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    r.out
}

fn run(path: &Path, v: &Run, start: &[u32], backward: bool) -> Ran {
    let store = csv(start);
    let fuel = v.fuel.to_string();
    let budget = v.budget.to_string();
    let mut args = vec![
        "run",
        path.to_str().unwrap(),
        "--store",
        &store,
        "--fuel",
        &fuel,
        "--budget",
        &budget,
    ];
    if backward {
        args.push("--backward");
    }
    recant(&args)
}

fn assert_runs(before: &Path, after: &Path, src: &str) {
    for v in runs(src).unwrap() {
        let original = run(before, &v, &v.start, false);
        assert_eq!(original.out.trim(), v.want.to_string(), "{original:?}");
        assert_eq!(original, run(after, &v, &v.start, false));
        if let Outcome::Ok(ref end) = v.want {
            let backwards = run(before, &v, end, true);
            assert_eq!(backwards.code, Exit::Ok, "{backwards:?}");
            assert_eq!(
                backwards.out.trim(),
                Outcome::Ok(v.start.clone()).to_string()
            );
            assert_eq!(backwards, run(after, &v, end, true));
        }
    }
}

fn file_count(dir: &Path) -> usize {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            if path.is_dir() {
                file_count(&path)
            } else {
                usize::from(path.extension().is_some_and(|e| e == "rc"))
            }
        })
        .sum()
}

#[test]
fn entire_example_tree_is_deterministic_in_both_formats() {
    let dir = examples_dir();
    let count = file_count(&dir);
    let human = recant_in(&dir, &["lint", "."]);
    assert_eq!(human.code, Exit::Diagnostics, "{human:?}");
    assert!(human.err.contains("memory/park_stops.rc:"), "{human:?}");
    assert!(
        human
            .out
            .lines()
            .last()
            .unwrap()
            .starts_with(&format!("{count} files,")),
        "{human:?}"
    );
    assert_eq!(human, recant_in(&dir, &["lint", "."]));
    let result = recant_in(&dir, &["lint", "--json", "."]);
    assert_eq!(result.code, human.code, "{result:?}");
    assert_eq!(result.err, human.err);
    assert_eq!(result, recant_in(&dir, &["lint", "--json", "."]));
    json(
        &result,
        &format!(
            r#"
assert set(s) == {{'ok', 'files', 'lints', 'fixed_count'}}
assert s['ok'] is False and s['files'] == {count} and s['fixed_count'] == 0
assert s['lints']
site = lambda item: tuple(item[k] for k in ('file', 'line', 'col', 'end_line', 'end_col', 'code'))
assert [site(i) for i in s['lints']] == sorted(site(i) for i in s['lints'])
for i in s['lints']:
    assert set(i) == {{'file', 'line', 'col', 'end_line', 'end_col', 'code', 'name', 'law',
                       'severity', 'message', 'fixable', 'fixed', 'suggestion'}}
    assert i['file'].endswith('.rc') and i['severity'] == 'warning' and i['fixed'] is False
    assert (i['line'], i['col']) <= (i['end_line'], i['end_col'])
"#
        ),
    );
}

fn manual_feistel(body: &str) -> String {
    example("scoped/with_feistel.rc").replace(
        "with let p = t * MUL do f ^= p end;",
        &format!("local u32 p = 0 do\n      p ^= t * MUL;\n      {body};\n      p ^= t * MUL\n    delocal p = 0;"),
    )
}

#[test]
fn manual_feistel_uncompute_keeps_types_mir_and_runs() {
    let src = manual_feistel("f ^= p");
    let edited = Temp::with("manual-feistel.rc", &src);
    let before = Temp::with("original-feistel.rc", &src);
    let r = lint(edited.path(), &["--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    json(
        &r,
        "assert [(i['code'], i['name'], i['law'], i['fixable']) for i in s['lints']] == [('LINT-001', 'manual-uncompute', 'L6', True)]",
    );
    let fixed = lint(edited.path(), &["--fix", "--json"]);
    assert_eq!(fixed.code, Exit::Ok, "{fixed:?}");
    json(
        &fixed,
        "assert s['ok'] and s['fixed_count'] == 1 and s['lints'][0]['fixed']",
    );
    let after = fs::read_to_string(edited.path()).unwrap();
    assert!(
        after.contains("with let p: u32 = t * MUL do\n      f ^= p\n    end;"),
        "{after}"
    );
    assert_eq!(mir(before.path()), mir(edited.path()));
    assert_runs(before.path(), edited.path(), &src);
    let original = examples_dir().join("scoped/with_feistel.rc");
    assert_runs(&original, edited.path(), &src);
    let again = lint(edited.path(), &["--fix", "--json"]);
    assert_eq!(again.code, Exit::Ok, "{again:?}");
    json(
        &again,
        "assert s['ok'] and s['fixed_count'] == 0 and s['lints'] == []",
    );
}

#[test]
fn manual_uncompute_refuses_writes_to_the_local_or_setup_words() {
    for body in ["p ^= k; f ^= p", "t ^= k; f ^= p"] {
        let src = manual_feistel(body);
        let file = Temp::with("writes-feistel.rc", &src);
        let r = lint(file.path(), &["--fix", "--json"]);
        assert!(matches!(r.code, Exit::Ok | Exit::Diagnostics), "{r:?}");
        assert!(r.err.is_empty(), "{r:?}");
        json(
            &r,
            "assert all(i['code'] != 'LINT-001' for i in s['lints'])",
        );
        assert_eq!(fs::read_to_string(file.path()).unwrap(), src);
    }
}

#[test]
fn fi_rewrite_checks_call_and_field_writes_and_keeps_the_mir() {
    let src = example("scoped/clamp_if.rc")
        .replace(
            "call mark_clipped(r)\n  fi;",
            "call mark_clipped(r)\n  fi r.excess;",
        )
        .replace(
            "y += (r.val + ROUND) >>$ SHIFT\n  fi",
            "y += (r.val + ROUND) >>$ SHIFT\n  fi r.clipped",
        );
    let before = Temp::with("clamp-explicit-fi.rc", &src);
    let edited = Temp::with("clamp-omitted-fi.rc", &src);
    let checked = lint(edited.path(), &["--json"]);
    assert_eq!(checked.code, Exit::Diagnostics, "{checked:?}");
    json(
        &checked,
        "assert len(s['lints']) == 2 and all(i['code'] == 'LINT-004' and i['law'] == 'L1' for i in s['lints'])",
    );
    let fixed = lint(edited.path(), &["--fix", "--json"]);
    assert_eq!(fixed.code, Exit::Ok, "{fixed:?}");
    json(
        &fixed,
        "assert s['fixed_count'] == 2 and all(i['fixed'] for i in s['lints'])",
    );
    assert_eq!(mir(before.path()), mir(edited.path()));
    assert_runs(before.path(), edited.path(), &src);
    let writes = example("scoped/clamp_if.rc").replace("fi r.excess;", "fi r.val >$ HI;");
    let bad = Temp::with("fi-condition-written.rc", &writes);
    let r = lint(bad.path(), &["--fix", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    json(&r, "assert s['lints'] == []");
    assert_eq!(fs::read_to_string(bad.path()).unwrap(), writes);
}

fn recoverable_burn(op: &str) -> String {
    example("memory/burn.rc")
        .replace("a b\n", "a b v\n")
        .replace("[3, 0] -> [0, 3] with horizon", "[3, 0, 0] -> [3, 3, 0]")
        .replace("[0, 0] -> [0, 0]", "[0, 0, 0] -> [0, 0, 0]")
        .replace(
            "b += a;\n    burn a",
            &format!("assert v == 0;\n    v {op} a;\n    b += a;\n    burn v"),
        )
}

#[test]
fn burn_rewrites_recover_the_input_after_the_original_horizon() {
    for (op, inverse) in [("^=", "^="), ("+=", "-="), ("-=", "+=")] {
        let src = recoverable_burn(op);
        let original = Temp::with("recoverable-original.rc", &src);
        let file = Temp::with("recoverable-burn.rc", &src);
        let r = lint(file.path(), &["--fix", "--json"]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        json(
            &r,
            "i, = s['lints']; assert s['fixed_count'] == 1 and i['code'] == 'LINT-002' and i['law'] == 'L2/L4' and i['fixed']",
        );
        assert!(
            fs::read_to_string(file.path())
                .unwrap()
                .contains(&format!("b += a;\n    v {inverse} a"))
        );
        assert!(mir(original.path()).contains("burn"));
        assert!(!mir(file.path()).contains("burn"));
        for v in runs(&src).unwrap() {
            let Outcome::Ok(ref end) = v.want else {
                panic!("unexpected stopped run")
            };
            let forward = run(original.path(), &v, &v.start, false);
            assert_eq!(forward.out.trim(), v.want.to_string());
            assert_eq!(forward, run(file.path(), &v, &v.start, false));
            let backward = run(original.path(), &v, end, true);
            if v.start[0] != 0 {
                assert_eq!(backward.out.trim(), "stop SHorizon");
            }
            let recovered = run(file.path(), &v, end, true);
            assert_eq!(recovered.code, Exit::Ok, "{recovered:?}");
            assert_eq!(
                recovered.out.trim(),
                Outcome::Ok(v.start.clone()).to_string()
            );
        }
    }
}

#[test]
fn zero_burns_and_verification_refusals() {
    let src = recoverable_burn("+=").replace(
        "v += a;\n    b += a;\n    burn v",
        "v += a;\n    b += a;\n    v -= a;\n    burn v // Keep this note",
    );
    let f = Temp::with("zero-known-burn.rc", &src);
    let r = lint(f.path(), &["--fix", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    json(
        &r,
        "assert sum(i['code'] == 'LINT-002' and i['fixed'] for i in s['lints']) == 1",
    );
    let fixed = fs::read_to_string(f.path()).unwrap();
    assert!(
        fixed.contains("// Keep this note") && !fixed.contains("burn v"),
        "{fixed}"
    );
    let sole = example("memory/burn.rc").replace("    skip\n", "    burn a\n");
    let f = Temp::with("sole-burn.rc", &sole);
    let r = lint(f.path(), &["--fix", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert_eq!(
        fs::read_to_string(f.path()).unwrap(),
        example("memory/burn.rc")
    );
    let adverse =
        recoverable_burn("+=").replace("b += a;\n    burn v", "b += a;\n    a ^= 1;\n    burn v");
    for src in [example("memory/burn.rc"), adverse] {
        let f = Temp::with("unrecoverable-burn.rc", &src);
        let r = lint(f.path(), &["--fix", "--json"]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        json(
            &r,
            "assert all(i['code'] != 'LINT-002' for i in s['lints'])",
        );
        assert_eq!(fs::read_to_string(f.path()).unwrap(), src);
    }
    for src in [
        recoverable_burn("+=").replace("[3, 3, 0]", "[3, 4, 0]"),
        recoverable_burn("+=").replace("[3, 3, 0]", "[3, 3, 0] with horizon"),
    ] {
        let f = Temp::with("burn-verify-refused.rc", &src);
        let r = lint(f.path(), &["--fix", "--json"]);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        json(
            &r,
            "i, = s['lints']; assert i['code'] == 'LINT-002' and i['fixable'] and not i['fixed']",
        );
        assert_eq!(fs::read_to_string(f.path()).unwrap(), src);
    }
}

#[test]
fn idle_park_uses_measured_break_even_and_ignores_parked_words() {
    for (hz, name, params) in PICKS {
        let p = Prices::at(&Tables::committed().unwrap(), hz, name).unwrap();
        let eta = p.params.eta.1.hi;
        let hold = p.at_eta(p.hold, eta);
        let per_cycle = hold.0.min(hold.1) - p.restart.stopped;
        let pair = p.restart.restart + p.restart.switches;
        let threshold = pair / per_cycle;
        let params_path = examples_dir()
            .join("../../../crates/recant-energy")
            .join(params);
        let flags = ["--fix", "--json", "--params", params_path.to_str().unwrap()];
        for already_parked in [false, true] {
            for length in [threshold.floor() as usize, threshold.floor() as usize + 1] {
                let steps = vec!["a += 5"; length].join(";\n  ");
                let mut src = example("memory/park_wake.rc").replace("a += 5", &steps);
                if !already_parked {
                    src = src.replace("  park b;\n", "  park b;\n  wakez c;\n");
                    src = src.replace("  wake b;\n", "  parkz c;\n  wake b;\n");
                }
                let file = Temp::with("hold.rc", &src);
                let r = lint(file.path(), &flags);
                if already_parked || length as f64 <= threshold {
                    assert_eq!(r.code, Exit::Ok, "{r:?}");
                    json(&r, "assert s['lints'] == []");
                } else {
                    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
                    let reported_steps = length;
                    let saving =
                        WORD_BITS as f64 * (reported_steps as f64 * per_cycle - pair) / 1e-18;
                    let message = format!(
                        "c holds zero and is idle for {reported_steps} R-MIR steps (break-even {threshold:.6} cycles, estimated saving {saving:.3} aJ per word,"
                    );
                    assert!(r.out.contains(&message), "{r:?}");
                    json(
                        &r,
                        "i, = s['lints']; assert i['code'] == 'LINT-003' and i['law'] == 'L7' and not i['fixable'] and not i['fixed']",
                    );
                }
                assert_eq!(fs::read_to_string(file.path()).unwrap(), src);
            }
        }
    }
}

#[test]
fn idle_park_counts_loop_body_activity() {
    let src = example("sum_loop.rc");
    let steps = vec!["x1 += x0"; 256].join(";\n    ");
    let src = src.replace("    call add", &format!("    {steps}"));
    let src = src.replace(
        "  from x0 == 0 do",
        "  local u32 idle = 0 do\n  from x0 == 0 do",
    );
    let src = src.replace("  until x0 == x2", "  until x0 == x2\n  delocal idle = 0");
    let file = Temp::with("hold-loop.rc", &src);
    let r = lint(file.path(), &["--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    json(
        &r,
        "assert any(i['code'] == 'LINT-003' and 'idle holds zero and is idle for 257 R-MIR steps' in i['message'] for i in s['lints'])",
    );
}

#[test]
fn cli_errors_and_broken_sources_leave_files_untouched() {
    for args in [
        vec!["lint"],
        vec!["lint", "--bogus"],
        vec!["lint", "--params", "--json", "."],
        vec!["lint", "missing.rc"],
        vec!["lint", "README.md"],
        vec!["lint", "--json", "--json", "."],
    ] {
        let r = recant_in(&examples_dir(), &args);
        assert_eq!(r.code, Exit::Usage, "{r:?}");
        assert!(r.err.contains("recant:"), "{r:?}");
    }
    let broken = example("scoped/clamp_if.rc").replace("call clamp_step(s, out)", "call");
    let bad = Temp::with("broken.rc", &broken);
    let park = Temp::with("park-stops.rc", &example("memory/park_stops.rc"));
    let r = recant(&[
        "lint",
        "--fix",
        "--json",
        bad.path().to_str().unwrap(),
        park.path().to_str().unwrap(),
    ]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(
        r.err.contains("R-SYN-") && r.err.contains("R-CHG-"),
        "{r:?}"
    );
    json(
        &r,
        "assert s['ok'] is False and s['files'] == 2 and s['fixed_count'] == 0",
    );
    assert_eq!(fs::read_to_string(bad.path()).unwrap(), broken);
    assert_eq!(
        fs::read_to_string(park.path()).unwrap(),
        example("memory/park_stops.rc")
    );
}

#[cfg(unix)]
#[test]
fn symlinks_and_generated_directories_are_excluded() {
    use std::os::unix::fs::symlink;
    let target = Temp::with("link-target.rc", &manual_feistel("f ^= p"));
    let dir = Temp::new("lint-discovery");
    fs::create_dir(dir.path()).unwrap();
    for excluded in ["target", ".git"] {
        let sub = dir.path().join(excluded);
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("skipped.rc"), manual_feistel("f ^= p")).unwrap();
    }
    let visible = dir.path().join("visible.rc");
    let link = dir.path().join("linked.rc");
    fs::write(&visible, example("scoped/clamp_if.rc")).unwrap();
    symlink(target.path(), &link).unwrap();
    let r = lint(dir.path(), &["--fix", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    json(
        &r,
        "assert s['ok'] and s['files'] == 1 and s['lints'] == []",
    );
    let r = lint(&link, &["--fix"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(r.err.contains("symbolic links"), "{r:?}");
    assert_eq!(
        fs::read_to_string(target.path()).unwrap(),
        manual_feistel("f ^= p")
    );
    let sym_dir = Temp::new("lint-sym-ancestor");
    symlink(dir.path(), sym_dir.path()).unwrap();
    let through_ancestor = sym_dir.path().join("visible.rc");
    let ok = lint(&through_ancestor, &["--json"]);
    assert_eq!(ok.code, Exit::Ok, "{ok:?}");
    json(
        &ok,
        "assert s['ok'] and s['files'] == 1 and s['lints'] == []",
    );
    fs::remove_file(sym_dir.path()).unwrap();
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn fixes_preserve_mir_and_in_source_budgets() {
    for name in ["scoped/ekf_1d_q16.rc", "scoped/fft8_q15.rc"] {
        let src = example(name);
        let original = Temp::with("budget-orig.rc", &src);
        let edited = Temp::with("budget-edit.rc", &src);
        let r = lint(edited.path(), &["--fix", "--json"]);
        assert!(matches!(r.code, Exit::Ok | Exit::Diagnostics), "{r:?}");
        assert!(r.err.is_empty(), "{r:?}");
        assert_eq!(mir(original.path()), mir(edited.path()), "{name}");
        let check = recant(&["check", edited.path().to_str().unwrap()]);
        assert_eq!(check.code, Exit::Ok, "{name}: {check:?}");
    }
    let tight =
        "a v\n#[budget(data <= 1)]\nprocedure main\n  assert v == 0;\n  v += a;\n  burn v\n";
    let f = Temp::with("tight-budget-burn.rc", tight);
    assert_eq!(
        recant(&["check", f.path().to_str().unwrap()]).code,
        Exit::Ok
    );
    let r = lint(f.path(), &["--fix", "--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    json(
        &r,
        "i, = s['lints']; assert i['code'] == 'LINT-002' and not i['fixed']",
    );
    assert_eq!(fs::read_to_string(f.path()).unwrap(), tight);
    assert_eq!(
        recant(&["check", f.path().to_str().unwrap()]).code,
        Exit::Ok
    );
}

#[test]
fn library_modules_without_main_lint_and_fix_cleanly() {
    let dir = Temp::new("lint-library");
    fs::create_dir(dir.path()).unwrap();
    let consts = dir.path().join("consts.rc");
    let helper = dir.path().join("helper.rc");
    let main = dir.path().join("main.rc");
    fs::write(&consts, "const K = 7\n").unwrap();
    fs::write(
        &helper,
        "import \"consts.rc\"\nprocedure addk(c, x)\n  if c then\n    x += K\n  fi c\n",
    )
    .unwrap();
    fs::write(
        &main,
        "import \"helper.rc\"\nc x\nprocedure main\n  call addk(c, x)\n",
    )
    .unwrap();
    let r = lint(dir.path(), &["--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.err.is_empty(), "{r:?}");
    json(
        &r,
        "i, = s['lints']; assert s['files'] == 3 and i['code'] == 'LINT-004' and i['file'].endswith('helper.rc')",
    );
    let fixed = lint(dir.path(), &["--fix", "--json"]);
    assert_eq!(fixed.code, Exit::Ok, "{fixed:?}");
    assert!(fixed.err.is_empty(), "{fixed:?}");
    json(
        &fixed,
        "assert s['ok'] and s['files'] == 3 and s['fixed_count'] == 1",
    );
    let after = fs::read_to_string(&helper).unwrap();
    assert!(!after.contains("procedure main"), "{after}");
    assert!(after.contains("fi\n") && !after.contains("fi c"), "{after}");
    assert_eq!(recant(&["check", main.to_str().unwrap()]).code, Exit::Ok);
    fs::remove_dir_all(dir.path()).unwrap();
}

#[test]
fn idle_park_span_handles_reverse_order_with_uncompute() {
    let steps = vec!["a += 1"; 260].join(";\n    ");
    let src = format!(
        "a b\nprocedure main\n  local u32 z = 0 do\n    with\n      {steps}\n    do\n      b ^= a\n    end\n  delocal z = 0\n"
    );
    let f = Temp::with("with-idle-span.rc", &src);
    let r = lint(f.path(), &["--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    json(
        &r,
        "idle = [i for i in s['lints'] if i['code'] == 'LINT-003']; assert idle and all(i['end_line'] > i['line'] for i in idle)",
    );
}

#[test]
fn idle_park_ignores_synthesized_branch_token_slots() {
    let steps = vec!["y += 1"; 120].join(";\n  ");
    let src = format!(
        "x y out\nprocedure main\n  with\n    if x then x += 1 fi\n  do\n    out ^= x\n  end;\n  {steps}\n"
    );
    let f = Temp::with("branch-token-idle.rc", &src);
    let r = lint(f.path(), &["--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    json(&r, "assert s['ok'] and not s['lints']");
}

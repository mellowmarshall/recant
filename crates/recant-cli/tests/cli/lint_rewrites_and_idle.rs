use crate::lint_cli_and_gates::{lint, manual_feistel, mir, run_vec, write_tree};
use crate::lint_json::parse_json;
use crate::support::{Temp, example, examples_dir, recant};
use recant_ast::runs::{Outcome, runs};
use recant_cli::exit::Exit;
use recant_energy::WORD_BITS;
use recant_energy::calibrate::PICKS;
use recant_engine::prices::{Prices, Tables};
use std::fs;
use std::path::Path;

fn assert_runs(before: &Path, after: &Path, src: &str) {
    for v in runs(src).unwrap() {
        let original = run_vec(before, &v, &v.start, false);
        assert_eq!(original.out.trim(), v.want.to_string(), "{original:?}");
        assert_eq!(original, run_vec(after, &v, &v.start, false));
        if let Outcome::Ok(ref end) = v.want {
            let backwards = run_vec(before, &v, end, true);
            assert_eq!(backwards.code, Exit::Ok, "{backwards:?}");
            assert_eq!(
                backwards.out.trim(),
                Outcome::Ok(v.start.clone()).to_string()
            );
            assert_eq!(backwards, run_vec(after, &v, end, true));
        }
    }
}

fn fix_modern(source: &str, rule: &str, before: &[u32], after: &[u32]) -> String {
    let file = Temp::with("modern-lint.rc", source);
    let program = recant_syntax::parse_file_checked(file.path(), source).unwrap();
    let mut b = before.to_vec();
    let mut a = after.to_vec();
    b.resize(program.vars.len(), 0);
    a.resize(program.vars.len(), 0);
    let full = format!("{source}\n// run: {b:?} -> {a:?} with fuel 1024 with budget 1024\n");
    fs::write(file.path(), &full).unwrap();
    let orig_mir = mir(file.path());
    let p = file.path().to_str().unwrap();
    let run_before = recant(&["test", p, "--engine", "both"]);
    assert_eq!(run_before.code, Exit::Ok, "{run_before:?}");
    let checked = lint(file.path(), &["--json"]);
    assert_eq!(checked.code, Exit::Diagnostics, "{checked:?}");
    assert!(checked.out.contains(rule), "{checked:?}");
    let s = parse_json(&checked.out);
    assert!(
        s.field("lints")
            .as_arr()
            .iter()
            .all(|i| i.field("fixable").as_bool() && !i.field("fixed").as_bool())
    );
    let fixed = lint(file.path(), &["--fix", "--json"]);
    assert_eq!(fixed.code, Exit::Ok, "{fixed:?}");
    let s = parse_json(&fixed.out);
    assert!(s.field("ok").as_bool() && s.field("fixed_count").as_i64() > 0);
    assert_eq!(mir(file.path()), orig_mir);
    assert_eq!(recant(&["test", p, "--engine", "both"]), run_before);
    let text = fs::read_to_string(file.path()).unwrap();
    let again = lint(file.path(), &["--fix", "--json"]);
    assert_eq!(again.code, Exit::Ok, "{again:?}");
    let s = parse_json(&again.out);
    assert!(s.field("lints").as_arr().is_empty() && s.field("fixed_count").as_i64() == 0);
    text
}

#[test]
fn lint_manual_uncompute_fi_and_library_modules() {
    let src = manual_feistel("f ^= p");
    let before = Temp::with("orig-feistel.rc", &src);
    let edited = Temp::with("edit-feistel.rc", &src);
    let r = lint(edited.path(), &["--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let s = parse_json(&r.out);
    let item = &s.field("lints").as_arr()[0];
    assert_eq!(
        (
            item.field("code").as_str(),
            item.field("name").as_str(),
            item.field("law").as_str(),
            item.field("fixable").as_bool(),
        ),
        ("LINT-001", "manual-uncompute", "L6", true)
    );
    let fixed = lint(edited.path(), &["--fix", "--json"]);
    assert_eq!(fixed.code, Exit::Ok, "{fixed:?}");
    assert_eq!(parse_json(&fixed.out).field("fixed_count").as_i64(), 1);
    let after = fs::read_to_string(edited.path()).unwrap();
    assert!(after.contains("with let p: u32 = t * MUL do\n      f ^= p\n    end;"));
    assert_eq!(mir(before.path()), mir(edited.path()));
    assert_runs(before.path(), edited.path(), &src);
    for body in ["p ^= k; f ^= p", "t ^= k; f ^= p"] {
        let src = manual_feistel(body);
        let file = Temp::with("writes-feistel.rc", &src);
        let r = lint(file.path(), &["--fix", "--json"]);
        assert!(matches!(r.code, Exit::Ok | Exit::Diagnostics) && r.err.is_empty());
        let parsed = parse_json(&r.out);
        let none_l1 = parsed
            .field("lints")
            .as_arr()
            .iter()
            .all(|i| i.field("code").as_str() != "LINT-001");
        assert!(none_l1, "{r:?}");
        assert_eq!(fs::read_to_string(file.path()).unwrap(), src);
    }

    let secret_src = "edition \"2027\"\nsecret x: u32\nsecret out: u32\nfn main() {\n  local // open\n    secret temp: u32 = 0 // initial\n  {\n    temp ^= x\n    out += temp // body\n    temp ^= x\n  } delocal // close\n    temp = 0 // done\n}\n";
    let text = fix_modern(secret_src, "manual-uncompute", &[7, 0], &[7, 7]);
    assert!(text.contains("secret temp: u32 = x") && !text.contains("delocal"));
    for c in ["// open", "// initial", "// body", "// close", "// done"] {
        assert_eq!(text.matches(c).count(), 1, "{text}");
    }

    let fi_src = example("scoped/clamp_if.rc")
        .replace(
            "call mark_clipped(r)\n  fi;",
            "call mark_clipped(r)\n  fi r.excess;",
        )
        .replace(
            "y += (r.val + ROUND) >>$ SHIFT\n  fi",
            "y += (r.val + ROUND) >>$ SHIFT\n  fi r.clipped",
        );
    let fi_before = Temp::with("clamp-before.rc", &fi_src);
    let fi_edit = Temp::with("clamp-edit.rc", &fi_src);
    let fi_fixed = lint(fi_edit.path(), &["--fix", "--json"]);
    assert_eq!(fi_fixed.code, Exit::Ok, "{fi_fixed:?}");
    let s = parse_json(&fi_fixed.out);
    assert_eq!(s.field("fixed_count").as_i64(), 2);
    let all_fi = s
        .field("lints")
        .as_arr()
        .iter()
        .all(|i| i.field("code").as_str() == "LINT-004" && i.field("fixed").as_bool());
    assert!(all_fi, "{fi_fixed:?}");
    assert_eq!(mir(fi_before.path()), mir(fi_edit.path()));
    assert_runs(fi_before.path(), fi_edit.path(), &fi_src);
    let fi_written = example("scoped/clamp_if.rc").replace("fi r.excess;", "fi r.val >$ HI;");
    let fi_bad = Temp::with("fi-written.rc", &fi_written);
    let r = lint(fi_bad.path(), &["--fix", "--json"]);
    assert_eq!(r.code, Exit::Ok);
    assert!(parse_json(&r.out).field("lints").as_arr().is_empty());

    let lib_dir = write_tree(
        "lint-library",
        &[
            ("consts.rc", "const K = 7\n"),
            (
                "helper.rc",
                "import \"consts.rc\"\nprocedure addk(c, x)\n  if c then\n    x += K\n  fi c\n",
            ),
            (
                "main.rc",
                "import \"helper.rc\"\nc x\nprocedure main\n  call addk(c, x)\n",
            ),
        ],
    );
    let fixed = lint(lib_dir.path(), &["--fix", "--json"]);
    assert_eq!(fixed.code, Exit::Ok, "{fixed:?}");
    let s = parse_json(&fixed.out);
    assert_eq!(
        (s.field("files").as_i64(), s.field("fixed_count").as_i64()),
        (3, 1)
    );
    let after = fs::read_to_string(lib_dir.path().join("helper.rc")).unwrap();
    assert!(!after.contains("procedure main") && after.contains("fi\n") && !after.contains("fi c"));
    let main_p = lib_dir.path().join("main.rc");
    assert_eq!(recant(&["check", main_p.to_str().unwrap()]).code, Exit::Ok);
}

#[test]
fn lint_idle_park_break_even_loops_and_spans() {
    for &(hz, name, params) in &PICKS[..1] {
        let p = Prices::at(&Tables::committed().unwrap(), hz, name).unwrap();
        let eta = p.params.eta.1.hi;
        let hold = p.at_eta(p.hold, eta);
        let per_cycle = hold.0.min(hold.1) - p.restart.stopped;
        let pair = p.restart.restart + p.restart.switches;
        let threshold = pair / per_cycle;
        let params_path = examples_dir()
            .join("../../../crates/recant-energy")
            .join(params);
        let pp = params_path.to_str().unwrap();
        let flags = ["--fix", "--json", "--params", pp];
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
                let s = parse_json(&r.out);
                if already_parked || length as f64 <= threshold {
                    assert_eq!(r.code, Exit::Ok, "{r:?}");
                    assert!(s.field("lints").as_arr().is_empty());
                } else {
                    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
                    let saving = WORD_BITS as f64 * (length as f64 * per_cycle - pair) / 1e-18;
                    let msg = format!(
                        "c holds zero and is idle for {length} R-MIR steps (break-even {threshold:.6} cycles, estimated saving {saving:.3} aJ per word,"
                    );
                    assert!(r.out.contains(&msg), "{r:?}");
                    let item = &s.field("lints").as_arr()[0];
                    assert_eq!(
                        (
                            item.field("code").as_str(),
                            item.field("law").as_str(),
                            item.field("fixable").as_bool(),
                            item.field("fixed").as_bool(),
                        ),
                        ("LINT-003", "L7", false, false)
                    );
                }
                assert_eq!(fs::read_to_string(file.path()).unwrap(), src);
            }
        }
    }
    let body_steps = format!("    {}", ["x1 += x0"; 256].join(";\n    "));
    let loop_src = example("sum_loop.rc")
        .replace("    call add", &body_steps)
        .replace(
            "  from x0 == 0 do",
            "  local u32 idle = 0 do\n  from x0 == 0 do",
        )
        .replace("  until x0 == x2", "  until x0 == x2\n  delocal idle = 0");
    let f = Temp::with("hold-loop.rc", &loop_src);
    let r = lint(f.path(), &["--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let parsed = parse_json(&r.out);
    let has_loop = parsed.field("lints").as_arr().iter().any(|i| {
        i.field("code").as_str() == "LINT-003"
            && i.field("message")
                .as_str()
                .contains("idle holds zero and is idle for 257 R-MIR steps")
    });
    assert!(has_loop, "{r:?}");
    let with_src = format!(
        "a b\nprocedure main\n  local u32 z = 0 do\n    with\n      {}\n    do\n      b ^= a\n    end\n  delocal z = 0\n",
        ["a += 1"; 260].join(";\n    ")
    );
    let f = Temp::with("with-span.rc", &with_src);
    let r = lint(f.path(), &["--json"]);
    let parsed = parse_json(&r.out);
    let has_span = parsed.field("lints").as_arr().iter().any(|i| {
        i.field("code").as_str() == "LINT-003"
            && i.field("end_line").as_i64() > i.field("line").as_i64()
    });
    assert!(has_span, "{r:?}");
    let tok_src = format!(
        "x y out\nprocedure main\n  with\n    if x then x += 1 fi\n  do\n    out ^= x\n  end;\n  {}\n",
        ["y += 1"; 120].join(";\n  ")
    );
    let f = Temp::with("branch-tok.rc", &tok_src);
    let r = lint(f.path(), &["--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(parse_json(&r.out).field("lints").as_arr().is_empty());
}

#[test]
fn lint_modern_skips_identity_casts_and_kept_locals() {
    let skip_src = "edition \"2027\"\nx: u32\nfn idle() { skip }\nfn main() {\n  skip; // first\n  x += 1; skip; // middle\n  cant idle()\n  skip // last\n}\n";
    let fixed = fix_modern(skip_src, "redundant-skip", &[3], &[4]);
    assert!(!fixed.contains("skip"), "{fixed}");
    for c in ["// first", "// middle", "// last"] {
        assert_eq!(fixed.matches(c).count(), 1, "{fixed}");
    }
    let cast_src = "edition \"2027\"\ntype Word = u32\ntype Alias = Word\nx: Alias\ny: i32\nwide: u64\nsigned_wide: i64\nout: u32\nsigned_out: i32\nwide_out: u64\nsigned_wide_out: i64\nfn add(value: &Alias, dest: &mut u32) { dest += value as Word }\nfn main() {\n  out += (x as u32) as Alias\n  out += (x + 1) as Word\n  out += x as // cast comment\n    u32\n  signed_out += y as i32\n  wide_out += wide as u64\n  signed_wide_out += signed_wide as i64\n  cant add(&x, &mut out)\n}\n";
    let fixed = fix_modern(
        cast_src,
        "identity-cast",
        &[3, 4, 5, 1, 6, 2, 0, 0, 0, 0, 0, 0],
        &[3, 4, 5, 1, 6, 2, 13, 4, 5, 1, 6, 2],
    );
    assert!(!fixed.contains(" as ") && fixed.matches("// cast comment").count() == 1);
    let kept_casts = "edition \"2027\"\na: u8\nb: i8\nc: u16\nd: i16\nf: bool\nx: u32\ny: i32\nwide: u64\na_out: u8\nb_out: i8\nc_out: u16\nd_out: i16\nf_out: bool\nfn main() {\n  a_out ^= a as u8\n  b_out ^= b as i8\n  c_out ^= c as u16\n  d_out ^= d as i16\n  f_out ^= f as bool\n  x += 1 as u32\n  y += -1 as i32\n  wide += 0 as u64\n  x += y as u32\n  y += x as i32\n}\n";
    let f = Temp::with("kept-casts.rc", kept_casts);
    let r = lint(f.path(), &["--fix", "--json", "--rule", "identity-cast"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(parse_json(&r.out).field("lints").as_arr().is_empty());
    assert_eq!(fs::read_to_string(f.path()).unwrap(), kept_casts);
    for kept in [
        "procedure main\n skip\n",
        "edition \"2027\"\nx: u32\nout: u32\nfn main() { local temp: u32 = x { out += temp } delocal temp = x }\n",
        "edition \"2027\"\nstruct Point { x: u32 }\nfn main() {\n local buf: [u32; 4] {} delocal buf\n local p: Point {} delocal p\n}\n",
    ] {
        let f = Temp::with("kept-locals.rc", kept);
        let r = lint(f.path(), &["--fix", "--json", "--exclude", "unused-local"]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        assert!(parse_json(&r.out).field("lints").as_arr().is_empty());
        assert_eq!(fs::read_to_string(f.path()).unwrap(), kept);
    }
}

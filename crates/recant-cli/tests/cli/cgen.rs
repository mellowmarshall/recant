use crate::support::{Ran, Temp, csv, recant};
use recant_ast::runs::{IoRun, Outcome, runs_with_io};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};
use std::process::Command;

const CFLAGS: [&str; 5] = ["-std=c99", "-Wall", "-Wextra", "-Werror", "-pedantic"];

fn spec() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang")
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("read spec/lang") {
        let p = e.expect("directory entry").path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rc") {
            out.push(p);
        }
    }
}

fn line(want: &Outcome, output: &[u32]) -> String {
    match output {
        [] => want.to_string(),
        out => format!("{want} out {out:?}"),
    }
}

pub(crate) fn native(bin: &Path, args: &[&str]) -> (Option<i32>, String) {
    let o = Command::new(bin)
        .args(args)
        .output()
        .expect("run the native program");
    let out = String::from_utf8(o.stdout).expect("utf-8 output");
    (o.status.code(), out.trim_end().to_owned())
}

fn build(file: &Path, args: &[&str]) -> Ran {
    let mut all = vec!["build", file.to_str().expect("utf-8 path")];
    all.extend(args);
    recant(&all)
}

pub(crate) fn compile(file: &Path) -> Option<(Temp, Temp)> {
    compile_at(file, "-O2")
}

fn compile_at(file: &Path, opt: &str) -> Option<(Temp, Temp)> {
    compile_with(file, "cc", &[opt])
}

fn compile_with(file: &Path, cc: &str, flags: &[&str]) -> Option<(Temp, Temp)> {
    let (c, bin) = (Temp::new("cgen.c"), Temp::new("cgen.bin"));
    let r = build(
        file,
        &["--emit", "c", "-o", c.path().to_str().expect("path")],
    );
    if r.code == Exit::Diagnostics {
        assert_eq!(
            build(file, &[]).code,
            Exit::Diagnostics,
            "{}: {r:?}",
            file.display()
        );
        return None;
    }
    assert_eq!(r.code, Exit::Ok, "{}: {r:?}", file.display());
    let cc = Command::new(cc)
        .args(CFLAGS)
        .args(flags)
        .arg(c.path())
        .arg("-o")
        .arg(bin.path())
        .output()
        .expect("run cc");
    let why = String::from_utf8_lossy(&cc.stderr);
    assert!(cc.status.success(), "{}: {why}", file.display());
    Some((c, bin))
}

/// The width of the store the native program prints: its variables and,
/// when it uses the memory, the declared memory (#2012).
pub(crate) fn width(c: &str) -> usize {
    let define = |name: &str| {
        let line = c
            .lines()
            .find_map(|l| l.strip_prefix(&format!("#define {name} ")));
        let digits = line
            .expect("defined")
            .trim_matches(|ch: char| !ch.is_ascii_digit());
        digits.parse::<usize>().expect("a size")
    };
    define("RC_NVARS") + define("RC_MEMORY") * define("RC_MSIZE")
}

/// `o` with a store's left-out trailing words as 0, to `width` words.
pub(crate) fn padded(o: &Outcome, width: usize) -> Outcome {
    match o {
        Outcome::Ok(ws) => {
            let mut ws = ws.clone();
            ws.resize(ws.len().max(width), 0);
            Outcome::Ok(ws)
        }
        stop => stop.clone(),
    }
}

fn check(file: &Path) -> usize {
    check_with(file, "cc", &["-O2"])
}

pub(crate) fn check_with(file: &Path, cc: &str, flags: &[&str]) -> usize {
    let src = std::fs::read_to_string(file).expect("read the source");
    let io = runs_with_io(&src).expect("run lines");
    if io.is_empty() {
        return 0;
    }
    let Some((c, bin)) = compile_with(file, cc, flags) else {
        return 0;
    };
    let width = width(&std::fs::read_to_string(c.path()).expect("read the C"));
    let mut checked = 0;
    for IoRun { run, input, output } in io {
        if run.want == Outcome::Stop("SFuel".into()) {
            continue;
        }
        let (start, words) = (csv(&run.start), csv(&input));
        let mut args = Vec::new();
        if !run.start.is_empty() {
            args.extend(["--store", start.as_str()]);
        }
        if !input.is_empty() {
            args.extend(["--input", words.as_str()]);
        }
        let code = Some(if matches!(run.want, Outcome::Ok(_)) {
            0
        } else {
            3
        });
        let got = native(bin.path(), &args);
        assert_eq!(
            got,
            (code, line(&padded(&run.want, width), &output)),
            "{}: {args:?}",
            file.display()
        );
        checked += 1;
        let Outcome::Ok(end) = &run.want else {
            continue;
        };
        if run.horizon || !input.is_empty() || !output.is_empty() {
            continue;
        }
        let end = csv(end);
        let mut back = vec!["--backward"];
        if !end.is_empty() {
            back.extend(["--store", end.as_str()]);
        }
        let want = padded(&Outcome::Ok(run.start.clone()), width).to_string();
        assert_eq!(
            native(bin.path(), &back),
            (Some(0), want),
            "{}: {back:?}",
            file.display()
        );
    }
    checked
}

#[test]
fn native_c_matches_the_run_lines_of_each_kind_of_program() {
    let kinds = [
        "examples/called_loop.rc",
        "examples/dot_product.rc",
        "examples/memory/memory_xor.rc",
        "examples/scoped/crc32_byte.rc",
        "arithmetic/words.rc",
        "io/stream.rc",
        "ed2027/narrow_wrap.rc",
    ];
    for k in kinds {
        assert!(check(&spec().join(k)) > 0, "{k}: no run line checked");
    }
}

#[test]
fn native_c_reads_64_bit_lane_pairs_as_uint64_t() {
    let file = spec().join("ed2027/wide_ops.rc");
    assert_eq!(check(&file), 3);
    let (c, _) = compile(&file).expect("the C of a valid program");
    let c = std::fs::read_to_string(c.path()).expect("read the C");
    for form in [
        "rc_rotl64(rc_get64",
        "rc_rotr64(rc_get64",
        "rc_shl64(rc_get64",
        "rc_shr64(rc_get64",
        "rc_sar64(rc_get64",
        "(int64_t)rc_get64(",
        "(uint64_t)v[",
        ") * rc_get64(",
        "rc_put64(v + ",
    ] {
        assert!(
            c.contains(form),
            "no `{form}` in the C of {}",
            file.display()
        );
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_native_c_matches_every_run_line_of_spec_lang() {
    let _budget = recant_meter_budgets::budget!();
    let mut files = Vec::new();
    sources(&spec(), &mut files);
    files.sort();
    let checked: usize = files.iter().map(|f| check(f)).sum();
    assert!(checked >= 200, "only {checked} run lines checked");
}

#[test]
fn emit_c_refuses_the_assembly_only_flags_and_an_unknown_form() {
    let file = spec().join("examples/called_loop.rc");
    for flag in ["--stats", "--json", "--zero-burn"] {
        let r = build(&file, &["--emit", "c", flag]);
        assert_eq!(r.code, Exit::Usage, "{flag}: {r:?}");
        assert!(r.err.contains("cannot go with --emit c"), "{flag}: {r:?}");
    }
    let r = build(&file, &["--emit", "c", "--msize", "4"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    let r = build(&file, &["--emit", "wasm"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
}

pub(crate) fn interpreted(file: &Path, args: &[&str]) -> (Option<i32>, String) {
    let mut all = vec!["run", file.to_str().expect("utf-8 path")];
    all.extend(args);
    let r = recant(&all);
    (Some(r.code as i32), r.out.trim_end().to_owned())
}

#[test]
fn native_c_sizes_memory_from_the_declared_arrays_without_a_store() {
    let file = spec().join("ed2027/array_expr_reads.rc");
    let (_c, bin) = compile(&file).expect("it builds");
    let want = interpreted(&file, &["--fuel", "4096", "--budget", "4096"]);
    assert_eq!(want.0, Some(0), "{want:?}");
    assert_eq!(native(bin.path(), &[]), want);
}

#[test]
fn native_c_builds_a_program_without_variables() {
    let file = Temp::with("novars.rc", "procedure main\n  skip\n");
    let (_c, bin) = compile(file.path()).expect("it builds");
    assert_eq!(native(bin.path(), &[]), (Some(0), "[]".to_owned()));
}

#[test]
fn native_c_stops_a_deep_recursion_with_sfuel_and_matches_a_shallow_one() {
    let src = "n acc\nprocedure main\n  call down\nprocedure down\n  if n == 0 then skip else\n    n -= 1;\n    acc += 2;\n    call down;\n    n += 1\n  fi n == 0\n";
    let file = Temp::with("down.rc", src);
    let (_c, bin) = compile(file.path()).expect("it builds");
    let want = interpreted(file.path(), &["--store", "5,0", "--fuel", "100"]);
    assert_eq!(want, (Some(0), "[5, 10]".to_owned()));
    assert_eq!(native(bin.path(), &["--store", "5,0"]), want);
    let deep = native(bin.path(), &["--store", "300000,0"]);
    assert_eq!(deep, (Some(3), "stop SFuel".to_owned()));
}

#[test]
fn native_c_stops_a_tail_recursion_and_compiles_with_the_strict_flags() {
    let cases = [
        (
            "self_only.rc",
            "procedure self\n  call self\nprocedure main\n  call self\n",
        ),
        (
            "ping_pong.rc",
            "procedure ping\n  call pong\nprocedure pong\n  call ping\nprocedure main\n  call ping\n",
        ),
    ];
    for (tag, src) in cases {
        let file = Temp::with(tag, src);
        for opt in ["-O2", "-O3"] {
            let (c, bin) = compile_at(file.path(), opt).expect("it builds");
            let text = std::fs::read_to_string(c.path()).expect("read the C");
            assert!(text.contains("RC_LEAVE();\n}"), "{tag}");
            for args in [&[][..], &["--backward"][..]] {
                assert_eq!(
                    native(bin.path(), args),
                    (Some(3), "stop SFuel".to_owned()),
                    "{tag} {opt} {args:?}"
                );
            }
        }
    }
}

#[test]
fn native_c_refuses_a_malformed_word_list() {
    let file = spec().join("io/stream.rc");
    let (_c, bin) = compile(&file).expect("it builds");
    for args in [
        ["--input", "5,"],
        ["--store", "1,,2"],
        ["--store", "[0, 0]"],
    ] {
        assert_eq!(native(bin.path(), &args).0, Some(2), "{args:?}");
    }
}

#[test]
fn native_c_stops_a_deep_recursion_with_large_frames_at_o0() {
    let arms: String = (0..40)
        .map(|k| format!("    if acc == {k} then acc += 0 else acc += 0 fi acc == {k};\n"))
        .collect();
    let src = format!(
        "n acc\nprocedure main\n  call down\nprocedure down\n  if n == 0 then skip else\n{arms}    n -= 1;\n    acc += 2;\n    call down;\n    n += 1\n  fi n == 0\n"
    );
    let file = Temp::with("wide.rc", &src);
    let (_c, bin) = compile_at(file.path(), "-O0").expect("it builds");
    let want = interpreted(file.path(), &["--store", "50,100", "--fuel", "100"]);
    assert_eq!(want, (Some(0), "[50, 200]".to_owned()));
    assert_eq!(native(bin.path(), &["--store", "50,100"]), want);
    let deep = native(bin.path(), &["--store", "66000,100"]);
    assert_eq!(deep, (Some(3), "stop SFuel".to_owned()));
}

pub(crate) fn main_body(c: &Path, dir: char) -> String {
    let text = std::fs::read_to_string(c).expect("read the C");
    let head = format!("static RC_UNUSED void rc_main_{dir}(uint32_t *restrict v)\n{{");
    let at = text.find(&head).expect("main's function");
    let rest = &text[at..];
    rest[..rest.find("\n}\n").expect("its end")].to_owned()
}

fn snapshot_case(tag: &str, src: &str, store: &str) -> (bool, bool) {
    let file = Temp::with(tag, src);
    let (c, bin) = compile(file.path()).expect("it builds");
    for back in [false, true] {
        let mut args = vec!["--store", store];
        if back {
            args.push("--backward");
        }
        let mut mir = args.clone();
        mir.extend(["--fuel", "50", "--budget", "50"]);
        assert_eq!(
            native(bin.path(), &args),
            interpreted(file.path(), &mir),
            "{tag} {args:?}"
        );
    }
    let (f, b) = (main_body(c.path(), 'f'), main_body(c.path(), 'b'));
    let kept = |body: &str| body.contains("rc_p0_b(v);");
    (kept(&f), kept(&b))
}

#[test]
fn native_c_restores_a_snapshot_for_an_uncall_whose_footprint_is_untouched() {
    let p = "x y acc\nprocedure p\n  x += 7;\n  x rotl= 3;\n  y ^= x\n";
    let pure = format!("{p}procedure main\n  call p;\n  acc += y;\n  uncall p\n");
    let (f, b) = snapshot_case("pure.rc", &pure, "1,2,0");
    assert_eq!((f, b), (false, false), "the pair keeps a real uncall");
    let written = format!("{p}procedure main\n  call p;\n  x += 1;\n  uncall p\n");
    assert!(
        snapshot_case("written.rc", &written, "1,2,0").0,
        "x is in p's footprint"
    );
    let burn = "x y acc\nprocedure p\n  x += 7;\n  burn y\nprocedure main\n  call p;\n  acc += x;\n  uncall p\n";
    assert!(snapshot_case("burn.rc", burn, "1,2,0").0, "p burns");
    let memory =
        "x y acc\nprocedure p\n  x <=> m[0]\nprocedure main\n  call p;\n  acc += x;\n  uncall p\n";
    assert!(
        snapshot_case("memory.rc", memory, "1,2,0,5").0,
        "p touches memory"
    );
}

#[test]
fn native_c_keeps_the_real_uncall_in_a_recursion_so_its_frames_stay_small() {
    let names: Vec<String> = (0..24).map(|k| format!("v{k}")).collect();
    let bumps: Vec<String> = names.iter().map(|n| format!("  {n} += 1")).collect();
    let src = format!(
        "{} n acc\nprocedure q\n{}\nprocedure p\n  if n == 0 then skip else\n    call q;\n    acc += v0;\n    uncall q;\n    n -= 1;\n    call p;\n    n += 1\n  fi n == 0\nprocedure main\n  call p\n",
        names.join(" "),
        bumps.join(";\n")
    );
    let file = Temp::with("deep_pair.rc", &src);
    let (c, bin) = compile(file.path()).expect("it builds");
    let text = std::fs::read_to_string(c.path()).expect("read the C");
    let at = text
        .find("void rc_p1_f(uint32_t *restrict v)\n{")
        .expect("p");
    let p_body = &text[at..at + text[at..].find("\n}\n").expect("its end")];
    assert!(p_body.contains("rc_p0_b(v);"), "{p_body}");
    let store = format!("{},6000,0", vec!["0"; 24].join(","));
    let want = interpreted(
        file.path(),
        &["--store", &store, "--fuel", "10000", "--budget", "10000"],
    );
    assert_eq!(want.0, Some(0), "{want:?}");
    assert_eq!(native(bin.path(), &["--store", &store]), want);
}

pub(crate) fn has(cc: &str) -> bool {
    Command::new(cc)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

#[test]
fn native_c_selects_restores_and_signed_compares_match_the_run_lines() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native_lowering.rc");
    for cc in ["cc", "clang"].into_iter().filter(|cc| has(cc)) {
        for flags in [&["-O2"][..], &["-O2", "-DRECANT_UNCHECKED"], &["-O0"]] {
            assert_eq!(check_with(&file, cc, flags), 3, "{cc} {flags:?}");
        }
    }
    let (c, _) = compile(&file).expect("the C of a valid program");
    let main = main_body(c.path(), 'f');
    for form in [
        "(int32_t)v[4] < (int32_t)v[5]",
        "(-4-1) < (int32_t)v[4]",
        "(int64_t)rc_get64(v + 12) < (int64_t)rc_get64(v + 8)",
        "v[14] = rc_t2 ? rc_t2n[1] : v[14];",
        "rc_put64(v + 10, rc_t4 ? rc_get64(rc_t4n + 0) : rc_get64(v + 10));",
        "const uint32_t rc_s6[1] = { v[1] };",
        "v[3] = rc_s7[0];",
        "const uint32_t rc_s9[2] = { v[1], v[5] };",
        "v[1] = rc_s8[0];",
        "rc_get64(v + 15) ^ rc_get64(v + 10)",
        "v[3] += 1u;\n            rc_p1_b(v);",
    ] {
        assert!(main.contains(form), "no `{form}` in {main}");
    }
    assert!(!main.contains("rc_p0_b(v);"), "{main}");
    assert!(!main.contains("v[1] -= "), "{main}");
}

#[test]
fn native_c_runs_the_inverse_around_a_callee_that_exchanges_memory() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native_mem_callee.rc");
    for cc in ["cc", "clang"].into_iter().filter(|cc| has(cc)) {
        for flags in [&["-O2"][..], &["-O2", "-DRECANT_UNCHECKED"], &["-O0"]] {
            assert_eq!(check_with(&file, cc, flags), 2, "{cc} {flags:?}");
        }
    }
}

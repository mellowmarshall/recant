use crate::support::{Ran, Temp, examples_dir, recant, recant_in};
use recant_cli::exit::Exit;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) struct TempDir(PathBuf);

impl TempDir {
    pub(super) fn new(tag: &str) -> Self {
        let dir = Temp::new(tag).path().to_path_buf();
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn json(result: &Ran, assertions: &str) {
    let file = Temp::with("lint-uncompute.json", &result.out);
    let parsed = Command::new("python3")
        .args([
            "-I",
            "-c",
            &format!("import json,sys\ns=json.load(sys.stdin)\n{assertions}"),
        ])
        .stdin(fs::File::open(file.path()).unwrap())
        .output()
        .unwrap();
    assert!(
        parsed.status.success(),
        "{result:?}\n{}",
        String::from_utf8_lossy(&parsed.stderr)
    );
}

fn mir_vars(dir: &Path, file: &str) -> String {
    let r = recant_in(dir, &["mir", file]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    r.out.lines().next().unwrap_or_default().to_string()
}

pub(super) fn lint_l1(path: &Path, extra: &[&str]) -> Ran {
    let mut args = vec!["lint", "--rule", "LINT-001"];
    args.extend_from_slice(extra);
    args.push(path.to_str().unwrap());
    recant(&args)
}

fn check_and_test(dir: &Path, rel: &str) {
    let check = recant_in(dir, &["check", rel]);
    assert_eq!(check.code, Exit::Ok, "{rel}: {check:?}");
    let test = recant_in(dir, &["test", "--engine", "both", rel]);
    assert_eq!(test.code, Exit::Ok, "{rel}: {test:?}");
}

fn check_run_engines(dir: &Path, file: &str, start: &str, end: &str, tag: &str) {
    for engine in ["mir", "emu"] {
        let fwd = recant_in(dir, &["run", file, "--engine", engine, "--store", start]);
        assert_eq!(fwd.code, Exit::Ok, "{tag} {engine} fwd: {fwd:?}");
        let bwd = recant_in(
            dir,
            &[
                "run",
                file,
                "--engine",
                engine,
                "--backward",
                "--store",
                end,
            ],
        );
        assert_eq!(bwd.code, Exit::Ok, "{tag} {engine} bwd: {bwd:?}");
        let rt = recant_in(
            dir,
            &[
                "run",
                file,
                "--engine",
                engine,
                "--round-trip",
                "--store",
                start,
            ],
        );
        assert_eq!(rt.code, Exit::Ok, "{tag} {engine} rt: {rt:?}");
        assert!(
            rt.out.contains("roundtrip: ok"),
            "{tag} {engine} rt: {rt:?}"
        );
    }
}

fn copy_scoped_stdlib(dst: &Path) {
    let src = examples_dir().join("scoped");
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "rc") {
            fs::copy(&path, dst.join(path.file_name().unwrap())).unwrap();
        }
    }
}

#[test]
fn lint_001_scoped_transform_and_stdlib_have_no_broken_fixes() {
    let single = lint_l1(&examples_dir().join("scoped/transform.rc"), &["--json"]);
    assert_eq!(single.code, Exit::Ok, "{single:?}");
    assert!(single.err.is_empty(), "{single:?}");
    json(&single, "assert s['ok'] and s['lints'] == []");

    let preview = lint_l1(&examples_dir().join("scoped"), &["--json"]);
    assert_eq!(preview.code, Exit::Diagnostics, "{preview:?}");
    assert!(preview.err.is_empty(), "{preview:?}");
    json(
        &preview,
        "assert s['files'] == 74 and len(s['lints']) == 4 and all(i['file'].endswith('slice.rc') and i['code'] == 'LINT-001' and i['fixable'] for i in s['lints'])",
    );

    let workspace = TempDir::new("lint-001-stdlib-copy");
    let stdlib_copy = workspace.path().join("spec/lang/examples/scoped");
    copy_scoped_stdlib(&stdlib_copy);

    let dsp_dir = workspace.path().join("dsp-proj");
    let init = recant(&["init", "--template", "dsp", dsp_dir.to_str().unwrap()]);
    assert_eq!(init.code, Exit::Ok, "{init:?}");
    fs::copy(
        examples_dir().join("../ed2027/self_and_slices.rc"),
        workspace.path().join("self_and_slices.rc"),
    )
    .unwrap();

    let dsp_before_vars = mir_vars(workspace.path(), "dsp-proj/src/main.rc");
    let slice_before_vars = mir_vars(workspace.path(), "self_and_slices.rc");
    check_and_test(workspace.path(), "dsp-proj/src/main.rc");
    check_and_test(workspace.path(), "self_and_slices.rc");

    let fixed = lint_l1(&stdlib_copy, &["--fix", "--json"]);
    assert_eq!(fixed.code, Exit::Ok, "{fixed:?}");
    json(
        &fixed,
        "assert s['ok'] and s['files'] == 74 and s['fixed_count'] == 4 and all(i['file'].endswith('slice.rc') and i['fixed'] for i in s['lints'])",
    );

    let after = lint_l1(&stdlib_copy, &["--json"]);
    assert_eq!(after.code, Exit::Ok, "{after:?}");
    json(&after, "assert s['ok'] and s['lints'] == []");

    let slice_text = fs::read_to_string(stdlib_copy.join("slice.rc")).unwrap();
    assert!(
        slice_text.contains("with { let hi: u32 = len(a) } do {"),
        "{slice_text}"
    );
    assert!(slice_text.contains("t ^= src[i]"), "{slice_text}");
    assert!(!slice_text.contains("let t: u32 = src[i]"), "{slice_text}");

    check_and_test(workspace.path(), "dsp-proj/src/main.rc");
    check_and_test(workspace.path(), "self_and_slices.rc");
    assert_eq!(
        mir_vars(workspace.path(), "dsp-proj/src/main.rc"),
        dsp_before_vars
    );
    assert_eq!(
        mir_vars(workspace.path(), "self_and_slices.rc"),
        slice_before_vars
    );
}

#[test]
fn lint_001_generic_violations_and_abi_unsafe_reads_are_rejected() {
    let cases = [
        "edition \"2027\"\nfn delta_encode<const N: u32>(arr: &mut [u32; N]) {\n  for i in (1..N).rev() {\n    local prev: u32 = 0 {\n      prev <=> arr[i - 1]\n      arr[i] -= prev\n      prev <=> arr[i - 1]\n    } delocal prev = 0\n  }\n}\n",
        "edition \"2027\"\nfn delta_encode<const N: u32>(arr: &mut [u32; N]) {\n  for i in (1..N).rev() {\n    local prev: u32 = 0 {\n      prev ^= arr[i - 1]\n      arr[i] -= prev\n      prev ^= arr[i - 1]\n    } delocal prev = 0\n  }\n}\n",
        "edition \"2027\"\nfn mutates_init<const N: u32>(a: &mut u32, b: &u32, out: &mut u32) {\n  local t: u32 = a + b {\n    a += 1\n    out += t\n    a -= 1\n  } delocal t = a + b\n}\n",
        "edition \"2027\"\nfn leaf(x: &mut u32) { x += 1 }\nfn mid(y: &mut u32) { cant leaf(y) }\nfn mutates_call<const N: u32>(a: &mut u32, out: &mut u32) {\n  local t: u32 = a {\n    cant mid(&mut a)\n    out += t\n    recant mid(&mut a)\n  } delocal t = a\n}\n",
        "edition \"2027\"\nstruct Pair { x: u32, y: u32 }\ntype AliasPair = Pair\nstruct Outer { inner: AliasPair }\nimpl Pair { fn flip(&mut self) { self.x <=> self.y } }\nfn mutates_method<const N: u32>(o: &mut Outer, out: &mut u32) {\n  local t: u32 = o.inner.x {\n    cant o.inner.flip()\n    out += t\n    recant o.inner.flip()\n  } delocal t = o.inner.x\n}\n",
        "edition \"2027\"\nfn setup_writes_buf<const N: u32>(buf: &mut [u32; N]) {\n  for i in 1..N {\n    local diff: u32 = 0 {\n      diff ^= (buf[i] ^ buf[i - 1]) & 1\n      buf[i] ^= diff\n      buf[i - 1] ^= diff\n      diff ^= (buf[i] ^ buf[i - 1]) & 1\n    } delocal diff = 0\n  }\n}\n",
        "edition \"2027\"\nfn init_array_read<const N: u32>(src: &[u32; N], dst: &mut [u32; N], i: &u32) {\n  local t: u32 = src[i] { dst[i] ^= t } delocal t = src[i]\n}\n",
        "edition \"2027\"\nfn split2_writes_t<const N: u32>(a: &u32, out: &mut u32) {\n  local t: u32 = 0 {\n    t ^= a\n    t += 1\n    out += t\n    t -= 1\n    t ^= a\n  } delocal t = 0\n}\n",
        "edition \"2027\"\nenum State { A, B }\nfn retag_writes_input<const N: u32>(s: &mut State, out: &mut u32) {\n  local t: u32 = s.tag {\n    retag s: State::A -> State::B\n    out += t\n    retag s: State::B -> State::A\n  } delocal t = s.tag\n}\n",
        "edition \"2027\"\nenum Opt { None, Some(u32) }\nfn match_writes_pat<const N: u32>(e: &mut Opt, out: &mut u32) {\n  match e {\n    Opt::Some(v) => {\n      local t: u32 = v { v += 1; out += t; v -= 1 } delocal t = v\n    },\n    Opt::None => {},\n  }\n}\n",
        "edition \"2027\"\nstruct Boxed<const N: u32> { data: [u32; N] }\nimpl<const N: u32> Boxed<N> {\n  fn step(&mut self) {\n    local t: u32 = 0 {\n      t <=> self.data[0]\n      t += 1\n      t <=> self.data[0]\n    } delocal t = 0\n  }\n}\n",
    ];

    for (idx, src) in cases.iter().enumerate() {
        let file = Temp::with(&format!("lint-001-reject-{idx}.rc"), src);
        let r = lint_l1(file.path(), &["--fix", "--json"]);
        assert_eq!(r.code, Exit::Ok, "case {idx}: {r:?}");
        assert!(r.err.is_empty(), "case {idx}: {r:?}");
        json(
            &r,
            "assert s['ok'] and s['lints'] == [] and s['fixed_count'] == 0",
        );
        assert_eq!(fs::read_to_string(file.path()).unwrap(), *src, "case {idx}");
    }
}

#[test]
fn lint_001_generic_safe_locals_fix_and_instantiate_on_both_engines() {
    let cases = [
        (
            "readonly_manual",
            "edition \"2027\"\nfn add_sum<const N: u32>(a: &u32, b: &u32, out: &mut u32) {\n  local t: u32 = a + b {\n    out += t\n  } delocal t = a + b\n}\n",
            "with { let t: u32 = a + b } do {",
            "edition \"2027\"\nimport \"./lib.rc\" as lib\na: u32\nb: u32\nout: u32\nfn main() { cant lib::add_sum::<4>(&a, &b, &mut out) }\n// run: [3, 4, 10, 0] -> [3, 4, 17, 0]\n",
            "3,4,10,0",
            "3,4,17,0",
        ),
        (
            "readonly_with_setup",
            "edition \"2027\"\nfn add_sum<const N: u32>(a: &u32, b: &u32, out: &mut u32) {\n  local t: u32 = 0 {\n    t ^= a + b\n    out += t\n    t ^= a + b\n  } delocal t = 0\n}\n",
            "with { let t: u32 = a + b } do {",
            "edition \"2027\"\nimport \"./lib.rc\" as lib\na: u32\nb: u32\nout: u32\nfn main() { cant lib::add_sum::<4>(&a, &b, &mut out) }\n// run: [3, 4, 10, 0] -> [3, 4, 17, 0]\n",
            "3,4,10,0",
            "3,4,17,0",
        ),
        (
            "disjoint_struct_method",
            "edition \"2027\"\nstruct Pair { x: u32, y: u32 }\nimpl Pair { fn bump_y(&mut self) { self.y += 1 } }\nfn step<const N: u32>(p: &mut Pair, out: &mut u32) {\n  local t: u32 = p.x {\n    cant p.bump_y()\n    out += t\n  } delocal t = p.x\n}\n",
            "with { let t: u32 = p.x } do {",
            "edition \"2027\"\nimport \"./lib.rc\" as lib\np: lib::Pair\nout: u32\nfn main() { cant lib::step::<4>(&mut p, &mut out) }\n// run: [5, 2, 0, 0] -> [5, 3, 5, 0]\n",
            "5,2,0,0",
            "5,3,5,0",
        ),
        (
            "inner_shadow_and_len",
            "edition \"2027\"\nfn bump_len<const N: u32>(arr: &mut [u32; N], out: &mut u32) {\n  local n: u32 = len(arr) {\n    local tmp: u32 = 0 {\n      tmp += n\n      arr[0] += tmp\n      out += tmp\n      tmp -= n\n    } delocal tmp = 0\n  } delocal n = len(arr)\n}\n",
            "with { let n: u32 = len(arr) } do {",
            "edition \"2027\"\nimport \"./lib.rc\" as lib\narr: [u32; 4]\nout: u32\nfn main() { cant lib::bump_len::<4>(&mut arr, &mut out) }\n// run: [1, 0, 0, 0] m [2, 0, 0, 0] -> [5, 0, 0, 0] m [6, 0, 0, 0]\n",
            "1,0,0,0,2,0,0,0",
            "5,0,0,0,6,0,0,0",
        ),
    ];

    for (tag, lib_src, want_text, driver_src, start_store, end_store) in cases {
        let dir = TempDir::new(&format!("lint-001-pos-{tag}"));
        let lib_path = dir.path().join("lib.rc");
        fs::write(&lib_path, lib_src).unwrap();
        fs::write(dir.path().join("driver.rc"), driver_src).unwrap();

        let vars_before = mir_vars(dir.path(), "driver.rc");
        check_and_test(dir.path(), "driver.rc");

        let human = recant_in(dir.path(), &["lint", "--rule", "LINT-001", "lib.rc"]);
        assert_eq!(human.code, Exit::Diagnostics, "{tag}: {human:?}");
        assert!(human.out.contains("LINT-001"), "{tag}: {human:?}");

        let diff = recant_in(
            dir.path(),
            &["lint", "--rule", "LINT-001", "--diff", "lib.rc"],
        );
        assert_eq!(diff.code, Exit::Diagnostics, "{tag}: {diff:?}");
        assert!(diff.out.contains(want_text), "{tag}: {diff:?}");

        let fixed = recant_in(
            dir.path(),
            &["lint", "--rule", "LINT-001", "--fix", "--json", "lib.rc"],
        );
        assert_eq!(fixed.code, Exit::Ok, "{tag}: {fixed:?}");
        json(&fixed, "assert s['ok'] and s['fixed_count'] == 1");
        assert!(
            fs::read_to_string(&lib_path).unwrap().contains(want_text),
            "{tag}"
        );

        let again = recant_in(
            dir.path(),
            &["lint", "--rule", "LINT-001", "--json", "lib.rc"],
        );
        assert_eq!(again.code, Exit::Ok, "{tag}: {again:?}");
        json(&again, "assert s['ok'] and s['lints'] == []");

        assert_eq!(mir_vars(dir.path(), "driver.rc"), vars_before, "{tag}");
        check_and_test(dir.path(), "driver.rc");
        check_run_engines(dir.path(), "driver.rc", start_store, end_store, tag);
    }
}

#[test]
fn lint_001_legacy_edition_parameterized_guards_and_valid_fixes() {
    for src in [
        "procedure step(a, out)\n  local t = 0 do\n    t ^= a;\n    t <=> out;\n    t <=> out;\n    t ^= a\n  delocal t = 0\n",
        "procedure zap(x)\n  burn x\nprocedure step(a, b, out)\n  local t = 0 do\n    t ^= a;\n    call zap(b);\n    out += t;\n    uncall zap(b);\n    t ^= a\n  delocal t = 0\n",
        "procedure step(a, out)\n  local t = 0 do\n    t ^= a;\n    a += 1;\n    out += t;\n    a -= 1;\n    out += 0;\n    t ^= a\n  delocal t = 0\n",
    ] {
        let file = Temp::with("lint-001-legacy-reject.rc", src);
        let r = lint_l1(file.path(), &["--fix", "--json"]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        json(
            &r,
            "assert s['ok'] and s['lints'] == [] and s['fixed_count'] == 0",
        );
        assert_eq!(fs::read_to_string(file.path()).unwrap(), src);
    }

    let dir = TempDir::new("lint-001-legacy-valid");
    let lib = dir.path().join("lib.rc");
    fs::write(
        &lib,
        "procedure step(a, out)\n  local t = 0 do\n    t ^= a;\n    t += 1;\n    out += t;\n    t -= 1;\n    t ^= a\n  delocal t = 0\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("main.rc"),
        "import \"./lib.rc\"\na out\nprocedure main\n  call step(a, out)\n// run: [5, 10, 0] -> [5, 16, 0]\n",
    )
    .unwrap();

    let mir_before = recant_in(dir.path(), &["mir", "main.rc"]);
    assert_eq!(mir_before.code, Exit::Ok, "{mir_before:?}");
    let fixed = recant_in(
        dir.path(),
        &["lint", "--rule", "LINT-001", "--fix", "--json", "lib.rc"],
    );
    assert_eq!(fixed.code, Exit::Ok, "{fixed:?}");
    json(&fixed, "assert s['ok'] and s['fixed_count'] == 1");
    assert!(
        fs::read_to_string(&lib)
            .unwrap()
            .contains("with let t = a;")
    );
    assert_eq!(
        recant_in(dir.path(), &["mir", "main.rc"]).out,
        mir_before.out
    );
    check_and_test(dir.path(), "main.rc");
}

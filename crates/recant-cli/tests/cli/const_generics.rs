use crate::bindgen_native::compile_with_c_flags;
use crate::support::{Temp, recant, recant_native};
use recant_cli::exit::Exit;
use std::path::Path;

const HOST: &str = r#"edition "2027"
struct Record { value: u32 }
enum Mode { Idle, Add(u32) }
r: Record
mode: Mode
a: [u32; 2]
b: [u32; 4]
fn add<const N: u32>(buf: &[u32; N], dst: &mut Record, mval: &Mode) {
  for i in 0..N { dst.value += N }
  match mval { Mode::Idle => {}, Mode::Add(amount) => { dst.value += amount } }
}
fn main() {
  cant add(&a, &mut r, &mode)
  cant add::<4>(&b, &mut r, &mode)
}
"#;

#[test]
fn const_generics_showcase_runs_on_both_engines() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/const_generics.rc");
    let result = recant(&["test", path.to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn const_generics_bindgen_compiles_and_round_trips_records_and_enums() {
    let file = Temp::with("const-generics-host.rc", HOST);
    for lang in ["c", "rust"] {
        let bindings = recant(&[
            "bindgen",
            file.path().to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "kernel",
        ]);
        assert_eq!(bindings.code, Exit::Ok, "{bindings:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; s.r.value = 7; s.a[0] = 3; s.b[3] = 9;\nassert(kernel_forward(&s) == 0); assert(s.r.value == 27);\nassert(kernel_backward(&s) == 0); assert(s.r.value == 7); assert(s.a[0] == 3); assert(s.b[3] == 9);\n"
        } else {
            "let mut s = KernelState::default(); s.r.value = 7; s.a[0] = 3; s.b[3] = 9;\nlet before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.r.value, 27);\nassert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);\n"
        };
        compile_with_c_flags(lang, &bindings.out, body, &["-fsanitize=undefined"]);
    }
}

#[test]
fn const_generics_doc_keeps_source_signatures() {
    let file = Temp::with("const-generics-doc.rc", HOST);
    let json = recant(&["doc", file.path().to_str().unwrap(), "--json"]);
    assert_eq!(json.code, Exit::Ok, "{json:?}");
    assert!(json.out.contains("fn add<const N: u32>"), "{json:?}");
    for (format, signature) in [
        ("md", "fn add<const N: u32>"),
        ("html", "fn add&lt;const N: u32&gt;"),
    ] {
        let result = recant(&["doc", file.path().to_str().unwrap(), "--format", format]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert!(result.out.contains(signature), "{result:?}");
    }
}

#[test]
fn const_generics_flat_and_private_nested_imports() {
    let dir = Temp::new("const-generics-imports");
    std::fs::create_dir_all(dir.path()).unwrap();
    let leaf = dir.path().join("leaf.rc");
    let mid = dir.path().join("mid.rc");
    let main = dir.path().join("main.rc");
    std::fs::write(
        &leaf,
        "edition \"2027\"\nfn sum<const N: u32>(a: &[u32; N], out: &mut u32) { out += N }\n",
    )
    .unwrap();
    std::fs::write(&mid, "edition \"2027\"\nimport \"leaf.rc\" as leaf\nfn pass<const N: u32>(a: &[u32; N], out: &mut u32) { cant leaf::sum(a, out) }\n").unwrap();
    for (import, callee) in [
        ("import \"leaf.rc\"", "sum"),
        ("import \"mid.rc\" as mid", "mid::pass"),
    ] {
        let source = format!(
            "edition \"2027\"\n{import}\na: [u32; 4]\nout: u32\nfn main() {{ cant {callee}(&a, &mut out) }}\n// run: [3] -> [7]\n"
        );
        std::fs::write(&main, &source).unwrap();
        let test = recant(&["test", main.to_str().unwrap(), "--engine", "both"]);
        assert_eq!(test.code, Exit::Ok, "{test:?}");
    }
    for callee in ["leaf::sum", "mid::leaf::sum", "sum"] {
        std::fs::write(&main, format!("edition \"2027\"\nimport \"mid.rc\" as mid\na: [u32; 4]\nout: u32\nfn main() {{ cant {callee}(&a, &mut out) }}")).unwrap();
        let check = recant(&["check", main.to_str().unwrap(), "--json"]);
        assert_eq!(check.code, Exit::Diagnostics, "{check:?}");
        assert!(check.out.contains("unknown-procedure"), "{check:?}");
    }
}

#[test]
fn const_generics_imported_names_cannot_capture_parameters() {
    let dir = Temp::new("const-generics-collisions");
    std::fs::create_dir_all(dir.path()).unwrap();
    let leaf = dir.path().join("leaf.rc");
    let mid = dir.path().join("mid.rc");
    let main = dir.path().join("main.rc");
    for declaration in ["const N = 8", "fn N() {}"] {
        std::fs::write(&leaf, format!("edition \"2027\"\n{declaration}\n")).unwrap();
        std::fs::write(
            &mid,
            "edition \"2027\"\nimport \"leaf.rc\"\nfn sum<const N: u32>() {}\n",
        )
        .unwrap();
        for source in [
            "edition \"2027\"\nimport \"mid.rc\" as mid\nfn main() {}",
            "edition \"2027\"\nimport \"leaf.rc\"\nfn f<const N: u32>() {}\nfn main() {}",
        ] {
            std::fs::write(&main, source).unwrap();
            let checked = recant(&["check", main.to_str().unwrap(), "--json"]);
            assert_eq!(checked.code, Exit::Diagnostics, "{checked:?}");
            assert!(checked.out.contains("duplicate"), "{checked:?}");
        }
    }
}

const GENERIC_RECORD_ARRAYS: &str = r#"edition "2027"
struct Point { x: u32, y: u32 }
struct Mesh { pts: [Point; 2] }
enum Mode { Idle, Step(u32) }
mesh: Mesh
more: [Point; 3]
modes: [Mode; 2]
scratch: Mode
dx: u32
total: u32
fn translate<const N: u32>(pts: &mut [Point; N], delta: &u32) {
  for i in 0..N {
    pts[i].x += delta
    pts[i].y += N
  }
}
fn sum_modes<const N: u32>(ms: &mut [Mode; N], cur: &mut Mode, out: &mut u32) {
  for i in 0..N {
    with {
      cur <=> ms[i]
    } {
      match cur {
        Mode::Idle => {},
        Mode::Step(v) => { out += v },
      }
    }
  }
}
fn main() {
  cant translate(&mut mesh.pts, &dx)
  cant translate::<3>(&mut more, &dx)
  cant sum_modes(&mut modes, &mut scratch, &mut total)
}
"#;

#[test]
fn const_generics_with_record_arrays_mir_emu_and_bindgen() {
    let file = Temp::with("const-generics-record-arrays.rc", GENERIC_RECORD_ARRAYS);
    let checked = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(checked.code, Exit::Ok, "{checked:?}");
    let run_src = format!(
        "{GENERIC_RECORD_ARRAYS}\n// run: [0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0] m [1, 2, 10, 20, 100, 200, 300, 1, 2, 3, 0, 1, 0, 9] -> [0, 0, 5, 9, 0, 0, 0, 0, 0, 0, 0] m [6, 7, 12, 22, 105, 205, 305, 4, 5, 6, 0, 1, 0, 9]\n"
    );
    let run_file = Temp::with("const-generics-record-arrays-run.rc", &run_src);
    let tested = recant(&[
        "test",
        run_file.path().to_str().unwrap(),
        "--engine",
        "both",
    ]);
    assert_eq!(tested.code, Exit::Ok, "{tested:?}");
    for lang in ["c", "rust"] {
        let bindings = recant(&[
            "bindgen",
            file.path().to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "mesh",
        ]);
        assert_eq!(bindings.code, Exit::Ok, "{bindings:?}");
        let body = if lang == "c" {
            "MeshState s = {0}; s.dx = 5; s.mesh.pts[0].x = 1; s.mesh.pts[1].x = 2; s.more[2].x = 30; s.modes[1].tag = 1; s.modes[1].p0 = 9;\nassert(mesh_forward(&s) == 0); assert(s.mesh.pts[0].x == 6); assert(s.mesh.pts[0].y == 2); assert(s.more[2].x == 35); assert(s.more[2].y == 3); assert(s.total == 9);\nassert(mesh_backward(&s) == 0); assert(s.mesh.pts[0].x == 1); assert(s.mesh.pts[0].y == 0); assert(s.more[2].x == 30); assert(s.more[2].y == 0); assert(s.total == 0);\n"
        } else {
            "let mut s = MeshState::default(); s.dx = 5; s.mesh.pts[0].x = 1; s.mesh.pts[1].x = 2; s.more[2].x = 30; s.modes[1].tag = 1; s.modes[1].p0 = 9;\nlet before = s.clone(); assert_eq!(mesh_forward(&mut s), Ok(())); assert_eq!(s.mesh.pts[0].x, 6); assert_eq!(s.mesh.pts[0].y, 2); assert_eq!(s.more[2].x, 35); assert_eq!(s.more[2].y, 3); assert_eq!(s.total, 9);\nassert_eq!(mesh_backward(&mut s), Ok(())); assert_eq!(s, before);\n"
        };
        compile_with_c_flags(lang, &bindings.out, body, &["-fsanitize=undefined"]);
    }
    let bad = "edition \"2027\"\nstruct Point { x: u32 }\nmore: [Point; 3]\ndx: u32\nfn translate<const N: u32>(pts: &mut [Point; N], delta: &u32) { for i in 0..N { pts[i].x += delta } }\nfn main() { cant translate::<4>(&mut more, &dx) }\n";
    let bad_file = Temp::with("const-generics-record-arrays-bad.rc", bad);
    let bad_res = recant(&["check", bad_file.path().to_str().unwrap(), "--json"]);
    assert_eq!(bad_res.code, Exit::Diagnostics, "{bad_res:?}");
    assert!(bad_res.out.contains("array-size"), "{bad_res:?}");
}

#[test]
fn const_generics_anchor_duplicate_imported_procedures_inside_root_file() {
    let dir = Temp::new("const-generics-anchored-dup");
    std::fs::create_dir_all(dir.path()).unwrap();
    let a = dir.path().join("a.rc");
    let b = dir.path().join("b.rc");
    let main = dir.path().join("main.rc");
    std::fs::write(&a, "edition \"2027\"\nfn g<const N: u32>() {}\n").unwrap();
    let pad = "// filler\n".repeat(40);
    std::fs::write(
        &b,
        format!("edition \"2027\"\n{pad}fn g<const N: u32>() {{}}\n"),
    )
    .unwrap();
    let root_src = "edition \"2027\"\nimport \"a.rc\"\nimport \"b.rc\"\nfn main() {}\n";
    std::fs::write(&main, root_src).unwrap();
    let res = recant(&["check", main.to_str().unwrap(), "--json"]);
    assert_eq!(res.code, Exit::Diagnostics, "{res:?}");
    assert!(res.out.contains("in imported file"), "{res:?}");
    assert!(res.out.contains("b.rc"), "{res:?}");
    assert!(res.out.contains("\"line\":3"), "{res:?}");
}

#[test]
fn const_generics_bare_method_receivers_match_parenthesized_on_both_engines() {
    let perm_src = |bound: &str, shift: &str| {
        format!(
            "edition \"2027\"\n\ni: u32\nj: u32\n#[budget(erased_bits <= 0)]\nfn perm<const N: u32>(v: &u32, z: &mut u32) {{\n  assert v < N\n  for b in 0..{bound} {{\n    z ^= ((v >> (b as u32)) & 1) << ({shift} - 1 - (b as u32))\n  }}\n}}\n#[budget(erased_bits <= 0)]\nfn main() {{\n  cant perm::<8>(&i, &mut j)\n}}\n"
        )
    };
    let expected = [0u32, 4, 2, 6, 1, 5, 3, 7];
    let run_lines: String = expected
        .iter()
        .enumerate()
        .map(|(i, o)| format!("// run: [{i}, 0, 0] -> [{i}, {o}, 0]\n"))
        .collect();
    for (bare, parens) in [
        ("N.ilog2()", "(N).ilog2()"),
        ("N.trailing_zeros()", "(N).trailing_zeros()"),
        (
            "N.next_power_of_two().ilog2()",
            "(N).next_power_of_two().ilog2()",
        ),
    ] {
        for (b_bare, s_bare, b_par, s_par) in [
            (bare, "3", parens, "3"),
            ("3", bare, "3", parens),
            (bare, bare, parens, parens),
        ] {
            let f_bare = Temp::with(
                "cg-recv-bare.rc",
                &format!("{}{run_lines}", perm_src(b_bare, s_bare)),
            );
            let f_par = Temp::with(
                "cg-recv-par.rc",
                &format!("{}{run_lines}", perm_src(b_par, s_par)),
            );
            let p_bare = f_bare.path().to_str().unwrap();
            let p_par = f_par.path().to_str().unwrap();
            for opt in [false, true] {
                let mut targs = vec!["test", p_bare, "--engine", "both"];
                if opt {
                    targs.push("--opt");
                }
                let tested = recant(&targs);
                assert_eq!(tested.code, Exit::Ok, "{bare} opt={opt}: {tested:?}");
                assert!(tested.out.contains("8/8 vectors passed"), "{tested:?}");
                let mut bargs_bare = vec!["build", p_bare];
                let mut bargs_par = vec!["build", p_par];
                if opt {
                    bargs_bare.push("--opt");
                    bargs_par.push("--opt");
                }
                let built_bare = recant(&bargs_bare);
                let built_par = recant(&bargs_par);
                assert_eq!(built_bare.code, Exit::Ok, "{built_bare:?}");
                assert_eq!(built_bare.out, built_par.out, "{bare} opt={opt}");
            }
            let cost_bare = recant(&["cost", p_bare, "--zero-burn", "--summary"]);
            let cost_par = recant(&["cost", p_par, "--zero-burn", "--summary"]);
            assert_eq!(cost_bare.code, Exit::Ok, "{cost_bare:?}");
            assert_eq!(cost_par.code, Exit::Ok, "{cost_par:?}");
            fn tail(s: &str) -> Vec<&str> {
                s.lines().skip(1).collect()
            }
            assert_eq!(tail(&cost_bare.out), tail(&cost_par.out), "{bare}");
            let fmt = recant(&["fmt", "--check", p_bare]);
            assert_eq!(fmt.code, Exit::Ok, "{fmt:?}");
        }
    }
}

#[test]
fn const_generics_bare_method_receivers_imports_distinct_sizes_and_qualified_paths() {
    let dir = Temp::new("cg-recv-imports");
    std::fs::create_dir_all(dir.path()).unwrap();
    let lib = dir.path().join("perm_lib.rc");
    let main = dir.path().join("main.rc");
    std::fs::write(
        &lib,
        "edition \"2027\"\nconst N: u32 = 16\n#[budget(erased_bits <= 0)]\nfn perm<const M: u32>(v: &u32, z: &mut u32) {\n  assert v < M\n  for b in 0..M.next_power_of_two().ilog2() {\n    z ^= ((v >> (b as u32)) & 1) << (M.ilog2() - 1 - (b as u32))\n  }\n}\n",
    )
    .unwrap();
    std::fs::write(
        &main,
        "edition \"2027\"\n\nimport \"perm_lib.rc\" as lib\n\na4: [u32; 4]\na8: [u32; 8]\nv: u32\nz: u32\ngout: u32\nfn measure<const N: u32>(a: &[u32; N], out: &mut u32) {\n  out += N.ilog2() + lib::N.ilog2()\n}\n#[budget(erased_bits <= 0)]\nfn main() {\n  cant lib::perm::<8>(&v, &mut z)\n  cant measure(&a4, &mut gout)\n  cant measure(&a8, &mut gout)\n}\n// run: [3, 0, 0, 0] -> [3, 6, 13, 0]\n",
    )
    .unwrap();
    let path = main.to_str().unwrap();
    for args in [
        vec!["test", path, "--engine", "both"],
        vec!["test", path, "--engine", "both", "--opt"],
        vec!["cost", path, "--zero-burn"],
        vec!["fmt", "--check", path],
    ] {
        let res = recant(&args);
        assert_eq!(res.code, Exit::Ok, "{args:?}: {res:?}");
    }
    let bad = dir.path().join("bad.rc");
    std::fs::write(
        &bad,
        "edition \"2027\"\nimport \"perm_lib.rc\" as lib\nv: u32\nz: u32\nfn main() { cant lib::perm::<0>(&v, &mut z) }\n",
    )
    .unwrap();
    let res = recant(&["check", bad.to_str().unwrap(), "--json"]);
    assert_eq!(res.code, Exit::Diagnostics, "{res:?}");
    assert!(res.out.contains("invalid-const"), "{res:?}");
}

const GENERIC_RECORD_LOCALS: &str = r#"edition "2027"
struct Limbs { a: u32, b: u32 }
g: [Limbs; 3]
x: u32
y: u32
fn hist<const H: u32>(v: &mut u32, out: &mut u32) {
  local h: [Limbs; H] {
    h[H - 1].a += v
    out += h[H - 1].a + H
    h[H - 1].a -= v
  } delocal h
}
fn fill<const H: u32>(out: &mut u32) {
  with {
    let h: [Limbs; H] = [Limbs { a: H, b: 1 }; H]
  } do {
    out += h[H - 1].a
  }
}
fn bump<const H: u32>(h: &mut [Limbs; H], v: &u32) {
  h[H - 1].b += v
}
fn main() {
  cant hist::<4>(&mut x, &mut y)
  cant hist::<2>(&mut x, &mut y)
  cant fill::<5>(&mut y)
  cant bump::<3>(&mut g, &x)
}
"#;

#[test]
fn const_generic_record_array_locals_and_lets_run_on_every_engine() {
    let parsed = recant_syntax::contracts::parse(GENERIC_RECORD_LOCALS).unwrap();
    let words = parsed.program.vars.len();
    let memory = parsed.arrays.iter().map(|a| a.base + a.len).max().unwrap() as usize;
    let g = parsed.arrays.iter().find(|a| a.name == "g__b").unwrap();
    let mut start = vec![0; words];
    start[0] = 3;
    let mut end = start.clone();
    end[1] = 17;
    let mut after = vec![0; memory];
    after[g.base as usize + 2] = 3;
    let source = format!(
        "{GENERIC_RECORD_LOCALS}// run: {start:?} m {:?} -> {end:?} m {after:?} with fuel 100000 with budget 100000\n",
        vec![0; memory]
    );
    let file = Temp::with("const-generic-record-locals.rc", &source);
    let tmp = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("native-generic-records");
    std::fs::create_dir_all(&tmp).expect("a temporary directory");
    for engine in ["both", "native"] {
        let path = file.path().to_str().unwrap();
        let r = recant_native(&["test", path, "--engine", engine], &tmp, None);
        assert_eq!(r.code, Exit::Ok, "{engine}: {r:?}");
        assert!(r.out.contains("1/1 vectors"), "{engine}: {r:?}");
    }
}

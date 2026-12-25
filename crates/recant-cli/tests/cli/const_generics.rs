use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};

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

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir = Temp::new(tag).0.clone();
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn const_generics_showcase_and_bare_receivers_on_both_engines() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/const_generics.rc");
    let result = recant(&["test", path.to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");

    let perm = |bound: &str, shift: &str| {
        format!(
            "edition \"2027\"\ni: u32\nj: u32\n#[budget(erased_bits <= 0)]\nfn perm<const N: u32>(v: &u32, z: &mut u32) {{\n  assert v < N\n  for b in 0..{bound} {{\n    z ^= ((v >> (b as u32)) & 1) << ({shift} - 1 - (b as u32))\n  }}\n}}\n#[budget(erased_bits <= 0)]\nfn main() {{ cant perm::<8>(&i, &mut j) }}\n// run: [3, 0, 0] -> [3, 6, 0]\n"
        )
    };
    let bare = Temp::with(
        "cg-recv-bare.rc",
        &perm("N.next_power_of_two().ilog2()", "N.ilog2()"),
    );
    let parens = Temp::with(
        "cg-recv-par.rc",
        &perm("(N).next_power_of_two().ilog2()", "(N).ilog2()"),
    );
    let tested = recant(&["test", bare.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(tested.code, Exit::Ok, "{tested:?}");
    assert_eq!(
        recant(&["build", bare.path().to_str().unwrap()]).out,
        recant(&["build", parens.path().to_str().unwrap()]).out
    );
}

#[test]
fn const_generics_doc_keeps_source_signatures() {
    let file = Temp::with("const-generics-doc.rc", HOST);
    let path = file.path().to_str().unwrap();
    let json = recant(&["doc", path, "--json"]);
    assert_eq!(json.code, Exit::Ok, "{json:?}");
    assert!(json.out.contains("fn add<const N: u32>"), "{json:?}");
    for (format, signature) in [
        ("md", "fn add<const N: u32>"),
        ("html", "fn add&lt;const N: u32&gt;"),
    ] {
        let result = recant(&["doc", path, "--format", format]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert!(result.out.contains(signature), "{result:?}");
    }
}

#[test]
fn const_generics_imports_visibility_and_name_collisions() {
    let dir = Dir::new("const-generics-imports");
    dir.write(
        "leaf.rc",
        "edition \"2027\"\nfn sum<const N: u32>(a: &[u32; N], out: &mut u32) { out += N }\n",
    );
    dir.write(
        "mid.rc",
        "edition \"2027\"\nimport \"leaf.rc\" as leaf\nfn pass<const N: u32>(a: &[u32; N], out: &mut u32) { cant leaf::sum(a, out) }\n",
    );
    for (import, callee) in [
        ("import \"leaf.rc\"", "sum"),
        ("import \"mid.rc\" as mid", "mid::pass"),
    ] {
        let main = dir.write(
            "main.rc",
            &format!(
                "edition \"2027\"\n{import}\na: [u32; 4]\nout: u32\nfn main() {{ cant {callee}(&a, &mut out) }}\n// run: [3] -> [7]\n"
            ),
        );
        let test = recant(&["test", main.to_str().unwrap(), "--engine", "both"]);
        assert_eq!(test.code, Exit::Ok, "{test:?}");
    }
    for callee in ["leaf::sum", "mid::leaf::sum", "sum"] {
        let main = dir.write(
            "main.rc",
            &format!(
                "edition \"2027\"\nimport \"mid.rc\" as mid\na: [u32; 4]\nout: u32\nfn main() {{ cant {callee}(&a, &mut out) }}\n"
            ),
        );
        let check = recant(&["check", main.to_str().unwrap(), "--json"]);
        assert_eq!(check.code, Exit::Diagnostics, "{check:?}");
        assert!(check.out.contains("unknown-procedure"), "{check:?}");
    }
    for declaration in ["const N = 8", "fn N() {}"] {
        dir.write("leaf.rc", &format!("edition \"2027\"\n{declaration}\n"));
        dir.write(
            "mid.rc",
            "edition \"2027\"\nimport \"leaf.rc\"\nfn sum<const N: u32>() {}\n",
        );
        for source in [
            "edition \"2027\"\nimport \"mid.rc\" as mid\nfn main() {}",
            "edition \"2027\"\nimport \"leaf.rc\"\nfn f<const N: u32>() {}\nfn main() {}",
        ] {
            let main = dir.write("main.rc", source);
            let checked = recant(&["check", main.to_str().unwrap(), "--json"]);
            assert_eq!(checked.code, Exit::Diagnostics, "{checked:?}");
            assert!(checked.out.contains("duplicate"), "{checked:?}");
        }
    }
    dir.write("a.rc", "edition \"2027\"\nfn g<const N: u32>() {}\n");
    dir.write(
        "b.rc",
        &format!(
            "edition \"2027\"\n{}fn g<const N: u32>() {{}}\n",
            "// filler\n".repeat(40)
        ),
    );
    let anchored = dir.write(
        "anchored.rc",
        "edition \"2027\"\nimport \"a.rc\"\nimport \"b.rc\"\nfn main() {}\n",
    );
    let res = recant(&["check", anchored.to_str().unwrap(), "--json"]);
    assert_eq!(res.code, Exit::Diagnostics, "{res:?}");
    assert!(
        res.out.contains("in imported file")
            && res.out.contains("b.rc")
            && res.out.contains("\"line\":3"),
        "{res:?}"
    );
}

#[test]
fn const_generics_with_record_arrays_on_both_engines() {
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
    let bad = Temp::with(
        "const-generics-record-arrays-bad.rc",
        "edition \"2027\"\nstruct Point { x: u32 }\nmore: [Point; 3]\ndx: u32\nfn translate<const N: u32>(pts: &mut [Point; N], delta: &u32) { for i in 0..N { pts[i].x += delta } }\nfn main() { cant translate::<4>(&mut more, &dx) }\n",
    );
    let bad_res = recant(&["check", bad.path().to_str().unwrap(), "--json"]);
    assert_eq!(bad_res.code, Exit::Diagnostics, "{bad_res:?}");
    assert!(bad_res.out.contains("array-size"), "{bad_res:?}");
}

#[test]
fn const_generic_record_array_locals_and_lets_run_on_both_engines() {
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
    let r = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.out.contains("1/1 vectors"), "{r:?}");
}

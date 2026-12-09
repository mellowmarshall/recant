use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = r#"edition "2027"

struct Entry { key: u32, taps: [u32; 2] }
const fn table() -> [u32; 4] {
  let mut rows = [([0, 0], 0), ([0, 0], 0)]
  let mut entries = [Entry { key: 0, taps: [0, 0] }, Entry { key: 0, taps: [0, 0] }]
  for i in 0..2 {
    rows[i].1 = i + 1
    for j in 0..2 {
      rows[i].0[j] = i * 2 + j + 1
      rows[i].0[j] *= 3
      entries[i].taps[j] += rows[i].0[j]
      entries[i].taps[j] ^= 1
    }
    entries[i].key = rows[i].1
  }
  assert entries[1].key == 2
  [entries[0].taps[0], entries[0].taps[1], entries[1].taps[0], entries[1].taps[1]]
}
const TABLE: [u32; 4] = table()
const assert TABLE == [2, 7, 8, 13]
out: u32
fn main() {
  out += TABLE[0] + TABLE[1] + TABLE[2] + TABLE[3]
}
// run: [0] -> [30]
"#;

#[test]
fn chained_const_writes_build_a_lookup_table_for_main() {
    let file = Temp::with("const-chained-writes.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["check", path],
        vec!["test", path, "--engine", "both", "--opt"],
        vec!["fmt", "--check", path],
        vec!["lint", path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    for name in ["TABLE", "table", "entries", "rows"] {
        assert!(!mir.out.contains(name), "constant leaked: {name}\n{mir:?}");
    }
}

#[test]
fn rejected_chained_writes_exit_with_their_diagnostic() {
    for (from, to, code) in [
        ("let mut rows", "let rows", "R-WF-017"),
        ("rows[i].0[j] *= 3", "rows[i].0[j + 2] *= 3", "R-WF-017"),
        ("rows[i].0[j] *= 3", "rows[i].9[j] *= 3", "R-WF-017"),
        ("rows[i].0[j] *= 3", "rows[i].0[j] = true", "R-WF-017"),
        ("rows[i].0[j] *= 3", "TABLE[i].0[j] *= 3", "R-WF-017"),
        (
            "  out += TABLE[0]",
            "  TABLE[0].taps[1] += 1\n  out += TABLE[0]",
            "R-SYN-001",
        ),
    ] {
        let source = SHOWCASE.replace(from, to);
        assert_ne!(source, SHOWCASE, "{from}");
        let file = Temp::with("const-chained-writes-bad.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{to}: {result:?}");
        assert!(result.err.contains(code), "{to}: {result:?}");
        assert!(!result.err.contains("panicked"), "{to}: {result:?}");
    }
}

#[test]
fn imported_constants_reject_chained_writes() {
    let root = Temp::new("const-chained-writes-import");
    std::fs::create_dir(root.path()).unwrap();
    std::fs::write(
        root.path().join("lib.rc"),
        "edition \"2027\"\nconst ROWS: [(u32, u32); 2] = [(1, 2), (3, 4)]\nconst ONE: u32 = 1\n",
    )
    .unwrap();
    let main = root.path().join("main.rc");
    for write in [
        "alias::ROWS[0].0 = 1",
        "alias::ROWS[0].0[1] += 1",
        "alias::ONE = 2",
    ] {
        std::fs::write(
            &main,
            format!(
                "edition \"2027\"\nimport \"lib.rc\" as alias\nconst fn f() -> u32 {{\n  {write}\n  alias::ONE\n}}\nconst assert f() == 1\nfn main() {{}}\n"
            ),
        )
        .unwrap();
        let result = recant(&["check", main.to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{write}: {result:?}");
        assert!(result.err.contains("R-WF-017"), "{write}: {result:?}");
        assert!(!result.err.contains("panicked"), "{write}: {result:?}");
    }
    std::fs::remove_dir_all(root.path()).unwrap();
}

use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const KERNEL: &str = r#"edition "2027"

struct Arr { arr: [u32; 2], n: u8 }

const ROWS: [([u32; 2], u8); 2] = [([1, 2], 3), ([4, 5], 6)]
const PS: [Arr; 2] = [Arr { arr: [1, 2], n: 3 }, Arr { arr: [4, 5], n: 6 }]
const DEEP: [([[u32; 3]; 2], u8); 1] = [([[1, 2, 3], [4, 5, 6]], 7)]
const PAIR = (b"hi", 42 as u32)
const WORDS = [(b"add", 1), (b"sub", 2), (b"xor", 3)]
const CELL = ROWS[0].0[1]
const SIZES: [u32; ROWS[0].0[1]] = [PS[0].arr[1], DEEP[0].0[1][2]]
const fn opcode(name: u32) -> u32 {
  let mut found = 0
  for (word, code) in WORDS {
    if word[0] == name {
      found = code + word.len()
    }
  }
  found
}
const fn header(k: u32) -> u32 {
  let (first, rest) = b"abc".split_first()
  let ((x, y), n) = ((b"a", b"bc"), k)
  let mut entry = (b"hi", k)
  if (first, rest) == ('a', b"bc") {
    entry = (b"wide", entry.1 + n)
  }
  entry.0.len() + x.len() + y.len() + entry.1
}
const fn cell(i: u32, j: u32) -> u32 {
  let rows = ROWS
  let ps = PS
  match rows[i].0[j] {
    ROWS[1].0[1] => ps[i].arr[j] + rows[i].0[j],
    _ => rows[i].0[j],
  }
}
const assert b"abc".split_first() == ('a', b"bc") && b"abc".split_last() == (b"ab", 'c')
const assert b"ab".split_at::<1>() == (b"a", b"b") && b"x".split_first() == ('x', b"")
const assert (b"hi", 1) == (b"hi", 1) && (b"hi", 1) != (b"ho", 1) && PAIR == (b"hi", 42)
const assert PAIR.0.len() == 2 && PAIR.0.is_ascii_lowercase() && (b"hi", 1).0[1] == 'i'
const assert CELL == 2 && SIZES == [2, 6] && ROWS[1].0[0] + PS[1].arr[1] == 9
const assert opcode('x') == 6 && header(3) == 13 && cell(1, 1) == 10 && cell(0, 0) == 1

out: u32
total: u32
fn main() {
  out += ROWS[0].0[1] + PS[1].arr[0] + DEEP[0].0[1][2] + PAIR.1 + opcode('s')
  total += header(3) + cell(1, 1) + SIZES[1] + (b"hi", CELL).1 + WORDS[2].0.len()
}
// run: [0, 0] -> [59, 34]
"#;

#[test]
fn const_builtins_v12_kernel_runs_forward_and_backward_on_both_engines() {
    let file = Temp::with("const-builtins-v12.rc", KERNEL);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["check", path],
        vec!["test", path, "--engine", "both", "--opt"],
        vec!["fmt", "--check", path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let named = recant(&["run", path, "--named"]);
    assert_eq!(named.code, Exit::Ok, "{named:?}");
    assert_eq!(named.out.trim(), "[59, 34]\nout = 59\ntotal = 34");
    let both = recant(&["run", path, "--engine", "both", "--round-trip"]);
    assert_eq!(both.code, Exit::Ok, "{both:?}");
    assert_eq!(
        both.out.trim(),
        "mir: [59, 34]\nroundtrip: ok\nemu: [59, 34]\nroundtrip: ok\nengines: match"
    );
}

#[test]
fn const_builtins_v12_imports_rewrite_chained_reads() {
    let library = Temp::with(
        "const-builtins-v12-lib.rc",
        "edition \"2027\"\nstruct Arr { arr: [u32; 2], n: u8 }\nconst ROWS: [([u32; 2], u8); 2] = [([1, 2], 3), ([4, 5], 6)]\nconst PS: [Arr; 2] = [Arr { arr: [1, 2], n: 3 }, Arr { arr: [4, 5], n: 6 }]\nconst DEEP: [([[u32; 3]; 2], u8); 1] = [([[1, 2, 3], [4, 5, 6]], 7)]\nconst PAIR = (b\"hi\", 42 as u32)\n",
    );
    let name = library.path().file_name().unwrap().to_str().unwrap();
    let source = format!(
        "edition \"2027\"\nimport \"{name}\" as lib\nconst K = lib::ROWS[0].0[1]\nconst L: [u32; lib::PS[0].arr[1]] = [lib::DEEP[0].0[1][2], lib::ROWS[1].0[0]]\nconst assert K == 2 && L == [6, 4] && lib::ROWS[1].0[1].count_ones() == 2\nconst assert lib::PAIR == (b\"hi\", 42) && lib::PAIR.0.len() == 2 && (lib::PAIR.0, K) == (b\"hi\", 2)\nconst fn pick(i: u32) -> u32 {{\n  let rows = lib::ROWS\n  rows[i].0[1] + lib::PS[i].arr[0]\n}}\nout: u32\nfn main() {{\n  out += lib::ROWS[0].0[1] + lib::PS[1].arr[0] + pick(1) + L[0]\n}}\n// run: [0] -> [21]\n"
    );
    let file = Temp::with("const-builtins-v12-import.rc", &source);
    let path = file.path().to_str().unwrap();
    for args in [vec!["check", path], vec!["test", path, "--opt"]] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let run = recant(&["run", path]);
    assert_eq!(run.out.trim(), "[21]", "{run:?}");
}

#[test]
fn const_builtins_v12_reports_invalid_const_diagnostics() {
    for (declaration, message) in [
        (
            "const K = (b\"hi\", 1) < (b\"hi\", 1)",
            "aggregate values support only `==` and `!=`",
        ),
        (
            "const K = (b\"hi\", 1) + (b\"hi\", 1)",
            "aggregate values support only `==` and `!=`",
        ),
        (
            "const fn k(n: u32) -> bool { (b\"hi\", n) >= (b\"hi\", 1) }",
            "aggregate values support only `==` and `!=`",
        ),
        (
            "const K = (b\"hi\", 1).0 < b\"hi\"",
            "byte strings support only `==` and `!=`",
        ),
        (
            "const K = (b\"hi\", 1) == (1, 1)",
            "constant structural type mismatch",
        ),
        (
            "const K = (b\"hi\", 1) == ([1 as u8, 2 as u8], 1)",
            "constant structural type mismatch",
        ),
        (
            "const fn k(n: u32) -> bool { (b\"hi\", n) == (n, 1) }",
            "constant structural type mismatch",
        ),
        (
            "const fn k(n: u32) -> bool { (b\"hi\", n) == ([1 as u8, 2 as u8], 1) }",
            "constant structural type mismatch",
        ),
        (
            "const K = (b\"hi\", 1) == (b\"hi\", 1, 2)",
            "constant structural type mismatch",
        ),
        (
            "const P: ([u8; 2], u32) = (b\"hi\", 1)",
            "constant structural type mismatch",
        ),
        (
            "const P: (u32, u32) = (b\"hi\", 1)",
            "expected a constant scalar",
        ),
        (
            "const fn k(n: u32) -> ([u8; 2], u32) { (b\"hi\", n) }",
            "constant structural type mismatch",
        ),
        ("const K = (b\"hi\", 1).2", "unknown constant field"),
        (
            "const R: [([u32; 2], u8); 1] = [([1, 2], 3)]\nconst K = R[0].0[2]",
            "constant index out of bounds",
        ),
        (
            "const R: [([u32; 2], u8); 1] = [([1, 2], 3)]\nconst K = R[0].2[0]",
            "unknown constant field `2`",
        ),
        (
            "const R: [([u32; 2], u8); 1] = [([1, 2], 3)]\nconst K = R[0].1[0]",
            "constant index",
        ),
        (
            "const fn k(n: u32) -> u32 {\n  let r = [([1, n], 3)]\n  r[0].0[2]\n}",
            "constant index out of bounds",
        ),
    ] {
        let source =
            format!("edition \"2027\"\n{declaration}\nout: u32\nfn main() {{\n  out += 1\n}}\n");
        let file = Temp::with("const-builtins-v12-invalid.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{declaration}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains("R-WF-017"), "{declaration}: {text}");
        assert!(text.contains(message), "{declaration}: {text}");
        assert!(!text.contains("panicked"), "{declaration}: {text}");
    }
}

#[test]
fn const_builtins_v12_keeps_call_targets_and_line_boundaries() {
    for body in [
        "cant ps[0].arr[1].bump()",
        "recant ps[0].arr[1].bump()",
        "cant grid[0][1].bump()",
        "out += ROWS[0].0\n    [1]",
    ] {
        let source = format!(
            "edition \"2027\"\nstruct Cell {{ n: u32 }}\nconst ROWS: [([u32; 2], u8); 1] = [([1, 2], 3)]\nps: [Cell; 2]\ngrid: [[u32; 2]; 2]\nout: u32\nimpl Cell {{ fn bump(&mut self) {{ self.n += 1 }} }}\nfn main() {{\n  {body}\n}}\n"
        );
        let file = Temp::with("const-builtins-v12-syntax.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{body}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains("R-SYN-001"), "{body}: {text}");
        assert!(text.contains("found `[`"), "{body}: {text}");
    }
}

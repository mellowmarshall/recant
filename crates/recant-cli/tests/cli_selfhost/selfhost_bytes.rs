use crate::cgen_helpers::{padded, width};
use crate::selfhost::{Main, root, run, stage1};
use crate::selfhost_emit::{emitted, exec, native};
use crate::support::{Temp, csv, recant};
use recant_ast::runs::{IoRun, Outcome, runs_with_io};
use recant_cli::exit::Exit;

const E: &str = "edition \"2027\"\n";

fn mir_nvars(path: &std::path::Path) -> usize {
    let r = recant(&["mir".as_ref(), path.as_os_str()]);
    assert_eq!(r.code, Exit::Ok, "{}", r.err);
    let first = r.out.lines().next().expect("vars line");
    assert!(first.starts_with("vars "), "{first}");
    first.split_whitespace().count() - 1
}

fn c_nvars(c: &str) -> usize {
    let line = c
        .lines()
        .find(|l| l.starts_with("#define RC_NVARS "))
        .expect("RC_NVARS");
    line.strip_prefix("#define RC_NVARS ((size_t)")
        .expect("RC_NVARS format")
        .strip_suffix(')')
        .expect("RC_NVARS end")
        .parse()
        .expect("nvars usize")
}

fn check_ok(src: &str, stores: &[&[u32]]) {
    let f = Temp::with("bytes_ok.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{src}\n{}", chk.err);
    let want_nvars = mir_nvars(f.path());
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refused:\n{src}"));
    assert_eq!(
        c_nvars(&part),
        want_nvars,
        "RC_NVARS mismatch:\n{src}\n{part}"
    );
    let n = native(&part);
    let w = width(&part);
    let path = f.path().to_str().expect("path");
    for ws in stores {
        let mut s = ws.to_vec();
        s.resize(w, 0);
        let c = csv(&s);
        let r = recant(&[
            "run", path, "--fuel", "2000", "--budget", "2000", "--store", &c,
        ]);
        let want = r.out.trim_end().to_owned();
        let (code, got) = exec(n.bin.path(), &["--store", &c]);
        assert_eq!(
            (code == Some(0), got.clone()),
            (r.code == Exit::Ok, want),
            "{src}\nstore={c}"
        );
        if code == Some(0) {
            let end = got.replace("] m [", ",").replace(['[', ']', ' '], "");
            let back = recant(&[
                "run",
                path,
                "--backward",
                "--fuel",
                "2000",
                "--budget",
                "2000",
                "--store",
                &end,
            ]);
            assert_eq!(
                exec(n.bin.path(), &["--backward", "--store", &end]),
                (Some(0), back.out.trim_end().to_owned()),
                "{src}\nback={end}"
            );
        }
    }
}

fn assert_refused_cleanly(path: &std::path::Path, src: &str) {
    let o = run(stage1(Main::Emit), path);
    assert_ne!(o.status.code(), Some(0), "stage 1 accepted:\n{src}");
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(
        out.starts_with("refused "),
        "missing refused line:\n{src}\nstdout={out:?}\nstderr={:?}",
        String::from_utf8_lossy(&o.stderr)
    );
}

fn check_refuse_both(src: &str, expected_code: &str) {
    let f = Temp::with("bytes_err.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Diagnostics, "check accepted:\n{src}");
    assert!(
        chk.err.contains(expected_code),
        "expected {expected_code}, got:\n{}\nfor:\n{src}",
        chk.err
    );
    assert_refused_cleanly(f.path(), src);
}

fn check_fail_closed(src: &str) {
    let f = Temp::with("bytes_fc.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "check refused:\n{src}\n{}", chk.err);
    assert_refused_cleanly(f.path(), src);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_compiles_tagged_state_spec_unmodified() {
    let path = root().join("spec/lang/examples/scoped/tagged_state.rc");
    let src = std::fs::read_to_string(&path).expect("read tagged_state.rc");
    let chk = recant(&["check".as_ref(), path.as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{}", chk.err);
    let want_nvars = mir_nvars(&path);
    let part = emitted(&path).expect("stage 1 compiles tagged_state.rc");
    assert_eq!(c_nvars(&part), want_nvars);
    let n = native(&part);
    let w = width(&part);
    let runs = runs_with_io(&src).expect("runs");
    assert_eq!(runs.len(), 4);
    for IoRun { run, .. } in runs {
        let mut s = run.start.clone();
        s.resize(w, 0);
        let sc = csv(&s);
        let (code, got) = exec(n.bin.path(), &["--store", &sc]);
        let want = padded(&run.want, w);
        assert_eq!(
            (code == Some(0), got),
            (matches!(run.want, Outcome::Ok(_)), want.to_string())
        );
        if let Outcome::Ok(mut end) = run.want {
            end.resize(w, 0);
            let ec = csv(&end);
            let (bcode, bgot) = exec(n.bin.path(), &["--backward", "--store", &ec]);
            assert_eq!((bcode, bgot), (Some(0), Outcome::Ok(s).to_string()));
        }
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_compiles_ed26_and_ed27_bytes_and_chars() {
    let ed26_escapes = r#"const ESC = b"\n\r\t\0\\\"\x00\x7f\xff'"
const EMPTY = b""
const ALIAS = ESC
const W0 = len(EMPTY)
const W1 = len(ALIAS)
const W2 = len(b"OK")
const B0 = ESC[0]
const B1 = ESC[1]
const B2 = ESC[2]
const B3 = ESC[3]
const B4 = ESC[4]
const B5 = ESC[5]
const B6 = ESC[6]
const B7 = ESC[7]
const B8 = ESC[8]
const B9 = ESC[9]
u32 a
u8 b
i8 c
u64 d
i64 e
procedure main
  a += W0 + W1 + W2 + B0 + B1 + B2 + B3 + B4 + B5 + B6 + B7 + B8 + B9;
  a ^= b"OK"[1] + len(b"abc") + ALIAS[8];
  b += '\x7f';
  b ^= '\n';
  b += '\r' - '\t' + '\0' + '\\' + '\'' + '"';
  c += '\x7f';
  c -= '\x01';
  d += b"\xff"[0] + '!';
  e += -9223372036854775808;
  e ^= ALIAS[7]
"#;
    check_ok(
        ed26_escapes,
        &[
            &[0, 0, 0, 0, 0, 0, 0],
            &[11, 2, 3, 5, 7, 13, 19],
            &[0xFFFFFFFF, 200, 100, 0x80000000, 1, 0x7FFFFFFF, 0x80000000],
        ],
    );

    let ed27_escapes = format!(
        "{E}const ESC = b\"\\n\\r\\t\\0\\\\\\\"\\x00\\x7f\\xFf'\"\n\
         const EMPTY = b\"\"\n\
         const ALIAS = ESC\n\
         const W0 = len(EMPTY)\n\
         const W1 = len(ALIAS)\n\
         const W2 = len(b\"OK\")\n\
         const MIX = len(ALIAS) + ALIAS[8]\n\
         const B0 = b\"OK\"[0] + ALIAS[5]\n\
         a: u32\n\
         b: u8\n\
         c: i8\n\
         d: u64\n\
         e: i64\n\
         fn main() {{\n\
           a += W0 + W1 + W2 + MIX + B0 + len(b\"\") + len(ALIAS) + b\"OK\"[1] + ALIAS[9]\n\
           b += '\\xff'\n\
           b ^= '\\'' + '\"'\n\
           c += '\\x7f'\n\
           d += ALIAS[8] + '!'\n\
           e += -9223372036854775808\n\
           e ^= b\"\\x0a\"[0]\n\
         }}\n"
    );
    check_ok(
        &ed27_escapes,
        &[
            &[0, 0, 0, 0, 0, 0, 0],
            &[9, 1, 4, 17, 23, 31, 41],
            &[0x12345678, 250, 255, 0xFFFFFFFF, 0x100, 12, 0x80000000],
        ],
    );

    let ed26_array_xor = "const LABEL = b\"OK\"\n\
        array a[2]\n\
        struct S { f }\n\
        struct S s\n\
        x\n\
        procedure main\n\
          a[0] ^= LABEL[1];\n\
          a[0] ^= b\"OK\"[1];\n\
          x ^= (LABEL[0]);\n\
          x ^= a[1];\n\
          s.f ^= a[1]\n";
    check_ok(
        ed26_array_xor,
        &[
            &[0, 0, 0, 0],
            &[3, 5, 11, 17],
            &[0x12345678, 0x9abcdef0, 0xffffffff, 42],
        ],
    );

    let ed26_print = "const LABEL = b\"OK\"\n\
        const WIDTH = len(LABEL)\n\
        u64 total\n\
        procedure main\n\
          total += LABEL[0] + b\"hi\"[1] + len(b\"abc\") + '!'\n";
    let pf = Temp::with("bytes_print.rc", ed26_print);
    let po = run(stage1(Main::Print), pf.path());
    assert_eq!(po.status.code(), Some(0));
    let printed_src = String::from_utf8(po.stdout).expect("utf8");
    let pf2 = Temp::with("bytes_printed.rc", &printed_src);
    let m1 = recant(&["mir".as_ref(), pf.path().as_os_str()]);
    let m2 = recant(&["mir".as_ref(), pf2.path().as_os_str()]);
    assert_eq!(m1.code, Exit::Ok, "{}", m1.err);
    assert_eq!(m2.code, Exit::Ok, "{}", m2.err);
    assert_eq!(m1.out, m2.out, "printed:\n{printed_src}");
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_matches_recant_check_on_byte_and_char_errors() {
    let cases: &[(&str, &str)] = &[
        ("const X = b\"\\'\"\nprocedure main\n  skip\n", "R-SYN-001"),
        ("u32 x\nprocedure main\n  x += '\\\"'\n", "R-SYN-001"),
        ("const X = b\"\\a\"\nprocedure main\n  skip\n", "R-SYN-001"),
        (
            "const X = b\"\\u{41}\"\nprocedure main\n  skip\n",
            "R-SYN-001",
        ),
        ("const X = b\"\\x1\"\nprocedure main\n  skip\n", "R-SYN-001"),
        (
            "const X = b\"\\xzz\"\nprocedure main\n  skip\n",
            "R-SYN-001",
        ),
        ("u32 x\nprocedure main\n  x += '\\q'\n", "R-SYN-001"),
        (
            "const X = b\"\u{00e9}\"\nprocedure main\n  skip\n",
            "R-SYN-001",
        ),
        ("u32 x\nprocedure main\n  x += '\u{00e9}'\n", "R-SYN-001"),
        ("const X = b\"abc\nprocedure main\n  skip\n", "R-SYN-001"),
        ("u32 x\nprocedure main\n  x += 'a\n", "R-SYN-001"),
        ("u32 x\nprocedure main\n  x += ''\n", "R-SYN-001"),
        ("u32 x\nprocedure main\n  x += 'ab'\n", "R-SYN-001"),
        ("const X = b\"OK\"[2]\nprocedure main\n  skip\n", "R-WF-017"),
        (
            "const LABEL = b\"OK\"\nconst X = LABEL[2]\nprocedure main\n  skip\n",
            "R-WF-017",
        ),
        ("const X = b\"\"[0]\nprocedure main\n  skip\n", "R-WF-017"),
        (
            "const X = b\"OK\"[-1]\nprocedure main\n  skip\n",
            "R-WF-017",
        ),
        (
            "const LABEL = b\"OK\"\nconst X = LABEL[0 - 1]\nprocedure main\n  skip\n",
            "R-WF-017",
        ),
        (
            "const LABEL = b\"OK\"\nu32 x\nprocedure main\n  x += LABEL[x]\n",
            "R-WF-017",
        ),
        (
            "const LABEL = b\"OK\"\nu32 x\nprocedure main\n  x += LABEL\n",
            "R-WF-027",
        ),
        ("u32 x\nprocedure main\n  x += b\"OK\"\n", "R-WF-027"),
        (
            "const LABEL = b\"OK\"\nconst X = LABEL + 1\nprocedure main\n  skip\n",
            "R-WF-017",
        ),
        (
            "const LABEL = b\"OK\"\nu32 x\nprocedure main\n  if LABEL == 0 then x += 1 fi\n",
            "R-WF-027",
        ),
        ("const X = \"OK\"\nprocedure main\n  skip\n", "R-SYN-001"),
        (
            "const X: u32 = b\"OK\"\nprocedure main\n  skip\n",
            "R-SYN-001",
        ),
        (
            "const X: i8 = '\\xff'\nprocedure main\n  skip\n",
            "R-SYN-001",
        ),
        (
            "const X: i8 = b\"\\xff\"[0]\nprocedure main\n  skip\n",
            "R-SYN-001",
        ),
        ("i8 x\nprocedure main\n  x += '\\xff'\n", "R-WF-027"),
        ("i8 x\nprocedure main\n  x += b\"\\xff\"[0]\n", "R-WF-027"),
        (
            "const X = b\"OK\"[0][1]\nprocedure main\n  skip\n",
            "R-SYN-001",
        ),
        (
            "const LABEL = b\"OK\"\nu32 x\nprocedure main\n  x += LABEL[0][1]\n",
            "R-WF-017",
        ),
        (
            "array a[2]\nu32 x\nprocedure main\n  x += a[1]\n",
            "R-WF-024",
        ),
        ("array a[2]\nprocedure main\n  a[0] ^= a[1]\n", "R-WF-024"),
        ("array a[2]\nprocedure main\n  a[1] ^= a[0]\n", "R-WF-024"),
        (
            "array a[2]\nu32 x\nprocedure main\n  a[x] ^= a[1]\n",
            "R-WF-024",
        ),
        ("array a[2]\nprocedure main\n  a[0] ^= (a[1])\n", "R-WF-024"),
        ("array a[2]\nprocedure main\n  a[0] ^= a[0]\n", "R-WF-024"),
        (
            "array a[2]\nprocedure f(array p[2])\n  p[0] ^= p[1]\nprocedure main\n  call f(a)\n",
            "R-WF-024",
        ),
        (
            "array a[2]\narray b[2]\nprocedure main\n  a[0] ^= b[1]\n",
            "R-WF-024",
        ),
        ("array a[2]\nx\nprocedure main\n  x ^= (a[1])\n", "R-WF-024"),
        (
            "array a[2]\nu32 x\nprocedure main\n  x ^= (a[1])\n",
            "R-WF-024",
        ),
        (
            "struct S { array a[2] }\nstruct S s\narray b[2]\nprocedure main\n  s.a[0] ^= b[1]\n",
            "R-WF-024",
        ),
        (
            "struct S { array a[2] }\nstruct S s\nprocedure main\n  s.a[0] ^= s.a[1]\n",
            "R-WF-024",
        ),
    ];
    for (src, code) in cases {
        check_refuse_both(src, code);
    }

    let ed27_nl = format!("{E}x: u32\nfn main() {{\n  x += b\"OK\"\n[0]\n}}\n");
    check_refuse_both(&ed27_nl, "R-SYN-001");
    let ed27_typed_scalar = format!("{E}const X: u32 = b\"OK\"\nfn main() {{}}\n");
    check_refuse_both(&ed27_typed_scalar, "R-WF-027");
    let ed27_alias_typed =
        format!("{E}const LABEL = b\"OK\"\nconst X: u32 = LABEL\nfn main() {{}}\n");
    check_refuse_both(&ed27_alias_typed, "R-WF-027");
    let ed27_i8_char = format!("{E}const X: i8 = '\\xff'\nfn main() {{}}\n");
    check_refuse_both(&ed27_i8_char, "R-WF-027");
    let ed27_i8_byte = format!("{E}const X: i8 = b\"\\xff\"[0]\nfn main() {{}}\n");
    check_refuse_both(&ed27_i8_byte, "R-WF-027");
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_fails_closed_on_deferred_byte_forms() {
    let cases = [
        "array a[2]\nprocedure main\n  a += b\"OK\"\n".to_string(),
        "const LABEL = b\"OK\"\narray a[2]\nprocedure main\n  a ^= LABEL\n".to_string(),
        format!("{E}a: [u8; 2]\nfn main() {{ a -= b\"OK\" }}\n"),
        format!("{E}const X: [u8; 2] = b\"OK\"\nfn main() {{}}\n"),
        format!("{E}const EQ = b\"a\" == b\"a\"\nfn main() {{}}\n"),
        format!("{E}const A: [u8; 1] = [97]\nconst EQ = b\"a\" == A\nfn main() {{}}\n"),
        format!("{E}const P = (b\"hi\", 1)\nfn main() {{}}\n"),
    ];
    for src in &cases {
        check_fail_closed(src);
    }
}

use crate::cgen_helpers::{padded, width};
use crate::selfhost::root;
use crate::selfhost_emit::{emitted, exec, native};
use crate::support::{Temp, csv, recant};
use recant_ast::runs::{IoRun, Outcome, runs_with_io};
use recant_cli::exit::Exit;

const E: &str = "edition \"2027\"\n";

fn mir_nvars(path: &std::path::Path) -> usize {
    let m = recant(&["mir".as_ref(), path.as_os_str()]);
    assert_eq!(m.code, Exit::Ok, "{}", m.err);
    let line = m.out.lines().next().expect("vars line");
    line.split_whitespace().count() - 1
}

fn c_nvars(c: &str) -> usize {
    for line in c.lines() {
        if let Some(rest) = line.strip_prefix("#define RC_NVARS ") {
            let trimmed = rest.trim();
            let digits = trimmed
                .strip_prefix("((size_t)")
                .and_then(|s| s.strip_suffix(')'))
                .unwrap_or(trimmed);
            return digits.parse().expect("nvars");
        }
    }
    panic!("missing RC_NVARS:\n{c}");
}

fn first_code(err: &str) -> Option<String> {
    err.lines().find_map(|line| {
        let pos = line.find("R-")?;
        let tok = line[pos..].split_whitespace().next()?;
        Some(tok.trim_end_matches(':').to_owned())
    })
}

fn check_ok(src: &str, stores: &[&[u32]]) {
    let f = Temp::with("em_ok.rc", src);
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
            "run", path, "--fuel", "8000", "--budget", "8000", "--store", &c,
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
                "8000",
                "--budget",
                "8000",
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
    let stage1 = crate::selfhost::run(crate::selfhost::stage1(crate::selfhost::Main::Emit), path);
    assert_ne!(stage1.status.code(), Some(0), "stage 1 accepted:\n{src}");
    assert!(
        stage1.stdout.starts_with(b"refused "),
        "stage 1 did not refuse cleanly:\n{src}\nstdout={:?}\nstderr={}",
        String::from_utf8_lossy(&stage1.stdout),
        String::from_utf8_lossy(&stage1.stderr)
    );
}

fn check_refuse_both(src: &str, expected_code: &str) {
    let f = Temp::with("em_err.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Diagnostics, "recant check accepted:\n{src}");
    assert_eq!(
        first_code(&chk.err).as_deref(),
        Some(expected_code),
        "unexpected diagnostic for:\n{src}\n{}",
        chk.err
    );
    assert_refused_cleanly(f.path(), src);
}

fn check_fail_closed(src: &str) {
    let f = Temp::with("em_defer.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(
        chk.code,
        Exit::Ok,
        "expected check Ok for deferred form:\n{src}\n{}",
        chk.err
    );
    assert_refused_cleanly(f.path(), src);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_compiles_expr_match_showcase_unmodified() {
    let path = root().join("spec/lang/ed2027/expr_match_showcase.rc");
    let src = std::fs::read_to_string(&path).expect("read spec");
    let want_nvars = mir_nvars(&path);
    assert_eq!(want_nvars, 18);
    let part = emitted(&path).expect("stage 1 emits expr_match_showcase.rc");
    assert_eq!(c_nvars(&part), want_nvars);
    let n = native(&part);
    let w = width(&part);
    for IoRun { run, .. } in runs_with_io(&src).expect("runs") {
        let mut s = run.start.clone();
        s.resize(w, 0);
        let store = csv(&s);
        let (code, out) = exec(n.bin.path(), &["--store", &store]);
        match run.want {
            Outcome::Ok(ref want) => {
                assert_eq!(code, Some(0), "store={store} out={out}");
                assert_eq!(out, padded(&Outcome::Ok(want.clone()), w).to_string());
                let end = out.replace("] m [", ",").replace(['[', ']', ' '], "");
                let (bc, bout) = exec(n.bin.path(), &["--backward", "--store", &end]);
                assert_eq!(bc, Some(0), "back={end} out={bout}");
                assert_eq!(bout, padded(&Outcome::Ok(run.start.clone()), w).to_string());
            }
            Outcome::Stop(ref tag) => {
                assert_ne!(code, Some(0), "store={store} out={out}");
                assert_eq!(out, Outcome::Stop(tag.clone()).to_string());
            }
        }
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_compiles_expr_match_types_wraps_and_arrays() {
    let wrap_and_pred = format!(
        "{E}\
         n: u8\n\
         s: i8\n\
         x: u32\n\
         y: u32\n\
         flag: bool\n\
         out: u32\n\
         #[budget(erased_bits <= 0)]\n\
         fn main() {{\n\
           match n + 1 {{\n\
             u8::MIN => {{ out += 1 }},\n\
             '0'..='9' => {{ out += 2 }},\n\
             _ => {{ out += 4 }},\n\
           }}\n\
           match s + 1 {{\n\
             i8::MIN => {{ out += 8 }},\n\
             0..=i8::MAX => {{ out += 16 }},\n\
             _ => {{ out += 32 }},\n\
           }}\n\
           match x == 0 {{\n\
             0 => {{ out += 64 }},\n\
             1 => {{ out += 128 }},\n\
           }}\n\
           match x < y {{\n\
             0 => {{ out += 256 }},\n\
             1 => {{ out += 512 }},\n\
           }}\n\
           match !flag {{\n\
             0 => {{ out += 1024 }},\n\
             1 => {{ out += 2048 }},\n\
           }}\n\
           match 1 {{\n\
             1 => {{ out += 4096 }},\n\
             _ => {{}},\n\
           }}\n\
           match (x) {{\n\
             5 => {{ out += 8192 }},\n\
             _ => {{}},\n\
           }}\n\
         }}\n"
    );
    check_ok(
        &wrap_and_pred,
        &[
            &[255, 127, 0, 1, 0, 0],
            &[47, 5, 5, 3, 1, 0],
            &[10, 250, 1, 1, 0, 0],
        ],
    );

    let wide_and_casts = format!(
        "{E}\
         n: u8\n\
         w: u64\n\
         sw: i64\n\
         out: u32\n\
         fn main() {{\n\
           match n as u64 {{\n\
             0 => {{ out += 1 }},\n\
             255 => {{ out += 2 }},\n\
             _ => {{ out += 4 }},\n\
           }}\n\
           match w & 7 {{\n\
             0 => {{ out += 8 }},\n\
             7 => {{ out += 16 }},\n\
             _ => {{}},\n\
           }}\n\
           match sw - 1 {{\n\
             i64::MIN => {{ out += 32 }},\n\
             -10..=-1 => {{ out += 64 }},\n\
             _ => {{}},\n\
           }}\n\
         }}\n"
    );
    check_ok(
        &wide_and_casts,
        &[
            &[0, 0, 0, 0, 0, 0],
            &[255, 7, 0, 1, 0x80000000, 0],
            &[12, 3, 1, 0, 0, 0],
        ],
    );

    let array_exprs = format!(
        "{E}\
         small: [u8; 2]\n\
         wide: [u64; 2]\n\
         vals: [u32; 2]\n\
         i: u32\n\
         out: u32\n\
         fn rd_narrow(a: &[u8; 2], k: &u32, dst: &mut u32) {{\n\
           match a[k] + 1 {{\n\
             u8::MIN => {{ dst += 1 }},\n\
             _ => {{ dst += 2 }},\n\
           }}\n\
         }}\n\
         fn rd_wide(a: &mut [u64; 2], k: &u32, dst: &mut u32) {{\n\
           match a[k] & 7 {{\n\
             7 => {{ dst += 4 }},\n\
             _ => {{ dst += 8 }},\n\
           }}\n\
         }}\n\
         fn main() {{\n\
           match small[i] + 1 {{\n\
             0 => {{ out += 16 }},\n\
             _ => {{ out += 32 }},\n\
           }}\n\
           match wide[i] & 7 {{\n\
             7 => {{ out += 64 }},\n\
             _ => {{ out += 128 }},\n\
           }}\n\
           match vals[i] & 1 {{\n\
             0 => {{ out ^= vals[0] }},\n\
             _ => {{ out += i }},\n\
           }}\n\
           cant rd_narrow(&small, &i, &mut out)\n\
           recant rd_narrow(&small, &i, &mut out)\n\
           cant rd_wide(&mut wide, &i, &mut out)\n\
         }}\n"
    );
    check_ok(
        &array_exprs,
        &[
            &[
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 1, 7, 0, 0, 0, 4, 9,
            ],
            &[
                1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255, 0, 0, 7, 0, 4, 9,
            ],
            &[
                2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
        ],
    );

    let div_zero = format!(
        "{E}\
         x: u32\n\
         fn main() {{\n\
           match x / 0 {{\n\
             0 => {{}},\n\
             _ => {{}},\n\
           }}\n\
         }}\n"
    );
    check_ok(&div_zero, &[&[5, 0]]);

    let len_ok = format!(
        "{E}\
         a: [u8; 4]\n\
         out: u32\n\
         fn main() {{\n\
           match len(b\"abcd\") {{\n\
             4 => {{ out += 1 }},\n\
             _ => {{}},\n\
           }}\n\
           match len(b\"abcd\") + 1 {{\n\
             5 => {{ out += 2 }},\n\
             _ => {{}},\n\
           }}\n\
           match a[len(a) - 1] {{\n\
             9 => {{ out += 4 }},\n\
             _ => {{ out += 8 }},\n\
           }}\n\
         }}\n"
    );
    check_ok(&len_ok, &[&[1, 2, 3, 9, 0], &[1, 2, 3, 0, 0]]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_matches_recant_check_on_expr_match_errors() {
    let cases: &[(&str, &str)] = &[
        (
            "x: u32\nfn main() {\n  match x & 3 {\n    0 => { x += 1 },\n    _ => {},\n  }\n}\n",
            "R-WF-026",
        ),
        (
            "x: u32\ny: u32\nfn main() {\n  match x & 0 {\n    _ => { x += 1 },\n  }\n}\n",
            "R-WF-026",
        ),
        (
            "x: u32\nfn main() {\n  match x ^ x {\n    _ => { x += 1 },\n  }\n}\n",
            "R-WF-026",
        ),
        (
            "x: u32\ny: u32\nfn main() {\n  match x + y {\n    0 => { y <=> x },\n    _ => {},\n  }\n}\n",
            "R-WF-026",
        ),
        (
            "x: u32\nfn bump(v: &mut u32) {\n  v += 1\n}\nfn main() {\n  match x + 1 {\n    1 => { cant bump(&mut x) },\n    _ => {},\n  }\n}\n",
            "R-WF-026",
        ),
        (
            "n: u8\nfn main() {\n  match n as u32 {\n    0 => { n += 1 },\n    _ => {},\n  }\n}\n",
            "R-WF-026",
        ),
        (
            "a: [u8; 2]\ni: u32\nfn main() {\n  match a[i] & 1 {\n    0 => { a[0] += 1 },\n    _ => {},\n  }\n}\n",
            "R-WF-026",
        ),
        (
            "a: [u8; 2]\ni: u32\nfn main() {\n  match a[i] & 1 {\n    0 => { i += 1 },\n    _ => {},\n  }\n}\n",
            "R-WF-026",
        ),
        (
            "secret x: u32\nfn main() {\n  match x & 3 {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-SEC-001",
        ),
        (
            "secret a: u64\nfn main() {\n  match a & 7 {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-SEC-001",
        ),
        (
            "secret x: u8\nfn main() {\n  match x as u32 {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-SEC-001",
        ),
        (
            "secret a: [u8; 2]\ni: u32\nfn main() {\n  match a[i] & 1 {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-SEC-001",
        ),
        (
            "a: [u8; 2]\nsecret i: u32\nfn main() {\n  match a[i] & 1 {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-SEC-002",
        ),
        (
            "const K: u32 = 3\nfn main() {\n  match K {\n    3 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-017",
        ),
        (
            "a: u32\nw: u64\nfn main() {\n  match a + w {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-027",
        ),
        (
            "f: bool\nfn main() {\n  match f + 1 {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: u32\nfn main() {\n  match (x + ) {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-SYN-001",
        ),
        (
            "x: u32\nfn main() {\n  match x & {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-SYN-001",
        ),
        (
            "fn main() {\n  match () {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-SYN-001",
        ),
        (
            "a: [u32; 2]\nfn main() {\n  match a[] & 1 {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-SYN-001",
        ),
        ("x: u32\nfn main() {\n  match x\n}\n", "R-SYN-001"),
        (
            "a: [u8; 4]\nfn main() {\n  match len(a) {\n    4 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-016",
        ),
        (
            "a: [u8; 4]\nx: u32\nfn main() {\n  match x + len(a) {\n    4 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-016",
        ),
        (
            "fn f(s: &[u8]) {\n  match len(s) {\n    0 => {},\n    _ => {},\n  }\n}\nfn main() {}\n",
            "R-WF-016",
        ),
        (
            "struct S { d: [u8; 4] }\ns: S\nfn main() {\n  match len(s.d) {\n    4 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-016",
        ),
        (
            "a: [u8; 4]\nfn main() {\n  match a[len(a) - 1] & 1 {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-016",
        ),
        (
            "const K: [u8; 4] = [1, 2, 3, 4]\nfn main() {\n  match len(K) {\n    4 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-027",
        ),
        (
            "const L = b\"abcd\"\nfn main() {\n  match len(L) {\n    4 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-027",
        ),
    ];
    for (body, code) in cases {
        let src = format!("{E}{body}");
        check_refuse_both(&src, code);
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_fails_closed_on_deferred_expr_match_forms() {
    let cases = [
        format!(
            "{E}struct S {{ a: [u8; 2] }}\ns: S\ni: u32\nfn main() {{\n  match s.a[i] & 1 {{\n    0 => {{}},\n    _ => {{}},\n  }}\n}}\n"
        ),
        format!(
            "{E}struct P {{ x: u8 }}\npts: [P; 2]\ni: u32\nfn main() {{\n  match pts[i].x & 1 {{\n    0 => {{}},\n    _ => {{}},\n  }}\n}}\n"
        ),
        format!(
            "{E}a: [[u8; 2]; 2]\ni: u32\nfn main() {{\n  match a[i][0] & 1 {{\n    0 => {{}},\n    _ => {{}},\n  }}\n}}\n"
        ),
        format!(
            "{E}a: [u8; 2]\nb: [u32; 2]\ni: u32\nfn main() {{\n  match a[b[i]] & 1 {{\n    0 => {{}},\n    _ => {{}},\n  }}\n}}\n"
        ),
        format!(
            "{E}const K: [u8; 2] = [1, 2]\ni: u32\nfn main() {{\n  match K[i] & 1 {{\n    0 => {{}},\n    _ => {{}},\n  }}\n}}\n"
        ),
        format!(
            "{E}x: u32\nout: u32\n#[budget(control <= 128)]\nfn main() {{\n  match x & 3 {{\n    0 => {{ out += 1 }},\n    _ => {{}},\n  }}\n}}\n"
        ),
    ];
    for src in &cases {
        check_fail_closed(src);
    }
}

use crate::cgen::{padded, width};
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
    let f = Temp::with("sm_ok.rc", src);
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
    let f = Temp::with("sm_err.rc", src);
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
    let f = Temp::with("sm_defer.rc", src);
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
fn stage1_compiles_scalar_match_spec_unmodified() {
    let path = root().join("spec/lang/ed2027/scalar_match.rc");
    let src = std::fs::read_to_string(&path).expect("read spec");
    let want_nvars = mir_nvars(&path);
    assert_eq!(want_nvars, 11);
    let part = emitted(&path).expect("stage 1 emits scalar_match.rc");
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
fn stage1_compiles_char_atoms_scalar_limits_and_indexed_arrays() {
    let chars_and_limits = format!(
        "{E}\
         a: u8\n\
         b: u16\n\
         c: u32\n\
         d: u64\n\
         e: i8\n\
         f: i16\n\
         g: i32\n\
         h: i64\n\
         out: u32\n\
         fn main() {{\n\
           match a {{\n\
             u8::MIN..='\\x0f' => {{ out += 1 }},\n\
             '0'..='9' | '!' => {{ out += 2 }},\n\
             'a'..'z' => {{ out += 4 }},\n\
             'z'..=u8::MAX => {{ out += 8 }},\n\
             _ => {{}},\n\
           }}\n\
           match b {{\n\
             u16::MIN => {{ out += 16 }},\n\
             u16::MAX => {{ out += 32 }},\n\
             _ => {{}},\n\
           }}\n\
           match c {{\n\
             u8::BYTES => {{ out += 64 }},\n\
             u8::BITS => {{ out += 128 }},\n\
             u16::BITS => {{ out += 256 }},\n\
             u32::BITS => {{ out += 512 }},\n\
             u64::BITS => {{ out += 1024 }},\n\
             u16::BYTES => {{ out += 2048 }},\n\
             u32::MAX => {{ out += 4096 }},\n\
             _ => {{}},\n\
           }}\n\
           match d {{\n\
             u64::MIN => {{ out += 8192 }},\n\
             u64::MAX => {{ out += 16384 }},\n\
             _ => {{}},\n\
           }}\n\
           match e {{\n\
             i8::MIN..=-1 => {{ out += 1 }},\n\
             0..=i8::MAX => {{ out += 2 }},\n\
           }}\n\
           match f {{\n\
             i16::MIN..=i16::MAX => {{ out += 4 }},\n\
           }}\n\
           match g {{\n\
             i32::MIN => {{ out += 8 }},\n\
             i32::MAX => {{ out += 16 }},\n\
             _ => {{}},\n\
           }}\n\
           match h {{\n\
             i64::MIN..=-1 => {{ out += 32 }},\n\
             0..=i64::MAX => {{ out += 64 }},\n\
           }}\n\
         }}\n"
    );
    check_ok(
        &chars_and_limits,
        &[
            &[0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0],
            &[
                b'5' as u32,
                65535,
                64,
                0xffffffff,
                0xffffffff,
                128,
                32768,
                0x80000000,
                0,
                0x80000000,
                0,
            ],
            &[
                b'a' as u32,
                0,
                1,
                0,
                0,
                127,
                0,
                0x7fffffff,
                0xffffffff,
                0x7fffffff,
                0,
            ],
            &[b'z' as u32, 1, 0xffffffff, 5, 0, 5, 5, 5, 1, 0, 0],
        ],
    );

    let indexed = format!(
        "{E}\
         small: [u8; 3]\n\
         wide: [u64; 2]\n\
         swide: [i64; 2]\n\
         i: u32\n\
         j: u32\n\
         out: u32\n\
         fn read_shared(arr: &[u8; 3], idx: &u32, dst: &mut u32) {{\n\
           match arr[idx] {{\n\
             u8::MIN..='9' => {{ dst += idx }},\n\
             'a'..=u8::MAX => {{ dst += 100 }},\n\
             _ => {{ dst += 1 }},\n\
           }}\n\
         }}\n\
         fn touch_mut(arr: &mut [u64; 2], idx: &u32, dst: &mut u32) {{\n\
           match arr[idx] {{\n\
             u64::MAX => {{ dst += 7 }},\n\
             0 => {{ dst += 3 }},\n\
             _ => {{ dst += 1 }},\n\
           }}\n\
         }}\n\
         #[budget(erased_bits <= 0)]\n\
         fn main() {{\n\
           match small[i] {{\n\
             'A' | 'B' => {{ out += i }},\n\
             _ => {{ out += 2 }},\n\
           }}\n\
           cant read_shared(&small, &i, &mut out)\n\
           recant read_shared(&small, &i, &mut out)\n\
           cant read_shared(&small, &j, &mut out)\n\
           cant touch_mut(&mut wide, &j, &mut out)\n\
           match swide[j] {{\n\
             i64::MIN..=-1 => {{ out += 11 }},\n\
             0..=i64::MAX => {{ out += 13 }},\n\
           }}\n\
         }}\n"
    );
    check_ok(
        &indexed,
        &[
            &[
                1, 0, 0, 0, 0, 0, 0, 0, 0, 97, 65, 0, 0xffffffff, 0xffffffff, 0, 0, 0, 0x80000000,
                0, 0,
            ],
            &[
                2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 120, 48, 0, 0, 0, 0, 0, 0, 5, 0,
            ],
            &[
                0, 1, 0, 0, 0, 0, 0, 0, 0, 66, 65, 0, 0, 0, 0xffffffff, 0xffffffff, 0, 0, 0,
                0x80000000,
            ],
        ],
    );

    let wide_oob = format!(
        "{E}\
         wide: [u64; 2]\n\
         i: u32\n\
         out: u32\n\
         fn main() {{\n\
           match wide[i] {{\n\
             u64::MAX => {{ out += 1 }},\n\
             _ => {{}},\n\
           }}\n\
         }}\n"
    );
    check_ok(
        &wide_oob,
        &[
            &[0, 0, 0, 0, 0xffffffff, 0xffffffff, 0, 0],
            &[1, 0, 0, 0, 0, 0, 0xffffffff, 0xffffffff],
            &[1, 0, 0, 0, 0, 0, 5, 0],
            &[2, 0, 0, 0, 0, 0, 0, 0],
        ],
    );

    let bool_idx = format!(
        "{E}\
         flags: [bool; 2]\n\
         i: u32\n\
         out: u32\n\
         fn main() {{\n\
           match flags[i] {{\n\
             0 => {{ out += 1 }},\n\
             1 => {{ out += 2 }},\n\
           }}\n\
         }}\n"
    );
    check_ok(
        &bool_idx,
        &[
            &[0, 0, 0, 0, 1],
            &[1, 0, 0, 0, 1],
            &[0, 0, 0, 2, 0],
            &[2, 0, 0, 0, 0],
        ],
    );

    let narrow_idx = format!(
        "{E}\
         ops: [u8; 2]\n\
         i: u8\n\
         out: u32\n\
         fn main() {{\n\
           match ops[i] {{\n\
             'A' => {{ out += 1 }},\n\
             _ => {{ out += 2 }},\n\
           }}\n\
         }}\n"
    );
    check_ok(&narrow_idx, &[&[0, 0, 0, 65, 0], &[1, 0, 0, 0, 7]]);

    let same_arr_read = format!(
        "{E}\
         vals: [u32; 2]\n\
         i: u32\n\
         out: u32\n\
         fn main() {{\n\
           match vals[i] {{\n\
             0..=9 => {{ out ^= vals[0] }},\n\
             _ => {{ out += 1 }},\n\
           }}\n\
         }}\n"
    );
    check_ok(
        &same_arr_read,
        &[&[0, 0, 0, 5, 2], &[1, 0, 0, 5, 7], &[1, 0, 0, 5, 20]],
    );
}

#[test]
fn stage1_matches_recant_check_on_scalar_match_errors() {
    let cases: &[(&str, &str)] = &[
        (
            "a: [u32; 2]\nfn main() {\n  match a[] {\n    1 => {},\n    _ => {},\n  }\n}\n",
            "R-SYN-001",
        ),
        (
            "x: u8\nfn main() {\n  match x {\n    -'0' => {},\n    _ => {},\n  }\n}\n",
            "R-SYN-001",
        ),
        (
            "x: u8\nfn main() {\n  match x {\n    -u8::MAX => {},\n    _ => {},\n  }\n}\n",
            "R-SYN-001",
        ),
        (
            "x: i8\nfn main() {\n  match x {\n    -i8::MIN => {},\n    _ => {},\n  }\n}\n",
            "R-SYN-001",
        ),
        (
            "x: bool\nfn main() {\n  match x {\n    bool::MIN => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: u8\nfn main() {\n  match x {\n    u8::FOO => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: u64\nfn main() {\n  match x {\n    u32::MAX => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: u8\nfn main() {\n  match x {\n    u8::BITS => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: i8\nfn main() {\n  match x {\n    '\\xff' => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: bool\nfn main() {\n  match x {\n    'a' => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: u8\nfn main() {\n  match x {\n    'z'..='a' => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: u8\nfn main() {\n  match x {\n    'a'..'a' => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: u8\nfn main() {\n  match x {\n    'a'..='f' => {},\n    'c' => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "ops: [u8; 2]\ni: u32\nfn main() {\n  match ops[i] {\n    0 => { ops[0] += 1 },\n    _ => {},\n  }\n}\n",
            "R-WF-004",
        ),
        (
            "ops: [u8; 2]\ni: u32\nfn main() {\n  match ops[i] {\n    0 => { i += 1 },\n    _ => {},\n  }\n}\n",
            "R-WF-004",
        ),
        (
            "ops: [u8; 2]\ni: u32\nfn bump(a: &mut [u8; 2]) {\n  a[0] += 1\n}\nfn main() {\n  match ops[i] {\n    0 => { cant bump(&mut ops) },\n    _ => {},\n  }\n}\n",
            "R-WF-004",
        ),
        (
            "ops: [u8; 2]\ni: u32\nfn bump(k: &mut u32) {\n  k += 1\n}\nfn main() {\n  match ops[i] {\n    0 => { cant bump(&mut i) },\n    _ => {},\n  }\n}\n",
            "R-WF-004",
        ),
        (
            "ops: [u8; 2]\ni: bool\nfn main() {\n  match ops[i] {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-027",
        ),
        (
            "ops: [u8; 2]\ni: i32\nfn main() {\n  match ops[i] {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-027",
        ),
        (
            "ops: [u8; 2]\ni: u64\nfn main() {\n  match ops[i] {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-027",
        ),
        (
            "ops: [u8; 2]\nsecret i: u32\nfn main() {\n  match ops[i] {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-SEC-002",
        ),
        (
            "secret ops: [u8; 2]\ni: u32\nfn main() {\n  match ops[i] {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-SEC-001",
        ),
        (
            "const A: [u8; 2] = [1, 2]\ni: u32\nfn main() {\n  match A[i] {\n    1 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-016",
        ),
        (
            "const L = b\"ab\"\nfn main() {\n  match L[0] {\n    97 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-016",
        ),
        (
            "a: [u8; 2]\ni: u32\nfn f(s: &[u8], k: &u32) {\n  match s[k] {\n    0 => {},\n    _ => {},\n  }\n}\nfn main() {\n  cant f(&a, &i)\n}\n",
            "R-WF-016",
        ),
    ];
    for (body, code) in cases {
        let src = format!("{E}{body}");
        check_refuse_both(&src, code);
    }
}

#[test]
fn stage1_fails_closed_on_deferred_scalar_match_forms() {
    let cases = [
        format!(
            "{E}struct S {{ a: [u8; 2] }}\ns: S\ni: u32\nfn main() {{\n  match s.a[i] {{\n    0 => {{}},\n    _ => {{}},\n  }}\n}}\n"
        ),
        format!(
            "{E}struct P {{ x: u8 }}\npts: [P; 2]\ni: u32\nfn main() {{\n  match pts[i].x {{\n    0 => {{}},\n    _ => {{}},\n  }}\n}}\n"
        ),
        format!(
            "{E}a: [[u8; 2]; 2]\ni: u32\nfn main() {{\n  match a[i][0] {{\n    0 => {{}},\n    _ => {{}},\n  }}\n}}\n"
        ),
        format!(
            "{E}a: [u8; 2]\nb: [u32; 2]\ni: u32\nfn main() {{\n  match a[b[i]] {{\n    0 => {{}},\n    _ => {{}},\n  }}\n}}\n"
        ),
        format!(
            "{E}a: [u8; 2]\ni: u32\nfn main() {{\n  match a[i] & 1 {{\n    0 => {{}},\n    _ => {{}},\n  }}\n}}\n"
        ),
        format!("{E}x: u32\nfn main() {{\n  x += u8::MAX as u32\n}}\n"),
        format!("{E}const M: u8 = u8::MAX\nx: u8\nfn main() {{\n  x += M\n}}\n"),
        format!(
            "{E}enum E {{ A, B }}\nms: [E; 2]\ni: u32\nfn main() {{\n  match ms[i] {{\n    E::A => {{}},\n    E::B => {{}},\n  }}\n}}\n"
        ),
        format!(
            "{E}a: [u32; 2]\ni: u32\nout: u32\n#[budget(control <= 128)]\nfn main() {{\n  match a[i] {{\n    1 => {{ out += 1 }},\n    _ => {{}},\n  }}\n}}\n"
        ),
    ];
    for src in &cases {
        check_fail_closed(src);
    }
}

use crate::cgen::width;
use crate::selfhost::{Main, run, stage1};
use crate::selfhost_emit::{emitted, exec, native};
use crate::support::{Temp, csv, recant};
use recant_cli::exit::Exit;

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

fn check_ok_runs(src: &str, stores: &[&[u32]]) -> usize {
    let f = Temp::with("stride_ok.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{src}\n{}", chk.err);
    let want_nvars = mir_nvars(f.path());
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refused:\n{src}"));
    let got_nvars = c_nvars(&part);
    assert_eq!(got_nvars, want_nvars, "RC_NVARS mismatch:\n{src}\n{part}");
    assert_eq!(width(&part), want_nvars, "unexpected memory:\n{src}");
    let n = native(&part);
    let path = f.path().to_str().expect("path");
    for ws in stores {
        let mut s = ws.to_vec();
        s.resize(want_nvars, 0);
        let c = csv(&s);
        let r = recant(&[
            "run", path, "--fuel", "8192", "--budget", "8192", "--store", &c,
        ]);
        let want = r.out.trim_end().to_owned();
        let (code, got) = exec(n.bin.path(), &["--store", &c]);
        assert_eq!(
            (code == Some(0), got.clone()),
            (r.code == Exit::Ok, want),
            "{src}\nstore={c}"
        );
        if code == Some(0) {
            let end = got.replace(['[', ']', ' '], "");
            let back = recant(&[
                "run",
                path,
                "--backward",
                "--fuel",
                "8192",
                "--budget",
                "8192",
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
    want_nvars
}

fn check_refuse_both(src: &str, code: Option<&str>) {
    let f = Temp::with("stride_bad.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(
        chk.code,
        Exit::Diagnostics,
        "expected refuse:\n{src}\n{}",
        chk.err
    );
    if let Some(c) = code {
        assert!(
            chk.err.contains(c) || chk.out.contains(c),
            "expected {c} for:\n{src}\ngot:\n{}\n{}",
            chk.err,
            chk.out
        );
    }
    let o = run(stage1(Main::Emit), f.path());
    assert_ne!(o.status.code(), Some(0), "stage 1 accepted:\n{src}");
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(
        out.starts_with("refused "),
        "missing refused line for:\n{src}\nstdout={out:?}\nstderr={:?}",
        String::from_utf8_lossy(&o.stderr)
    );
}

#[test]
fn stage1_matches_strided_loops_spec_and_variants() {
    let spec_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/strided_loops.rc");
    let spec_src = std::fs::read_to_string(&spec_path).expect("read strided_loops.rc");
    assert_eq!(check_ok_runs(&spec_src, &[&[]]), 13);

    let variants = "\
edition \"2027\"
const S: u32 = 3
const Z0: u32 = 0
const Z10: u32 = 10
const T: [u32; 8] = [11, 22, 33, 44, 55, 66, 77, 88]
const fn csum(n: u32) -> u32 {
  let mut a: u32 = 0
  for i in (0..n).rev().step_by(S) {
    a += i
  }
  for i in (0..=n).step_by(2).rev() {
    a += i
  }
  for i in (0..n).rev() {
    a += i
  }
  a
}
const A: [u32; 4] = [i for i in (0..11).step_by(S).rev()]
const B: [u32; 4] = [i for i in (0..11).rev().step_by(S)]
const C: [u32; 5] = [i for i in (0..5).rev()]
const D: [u32; 4] = [i for i in (0..=6).step_by(2)]
n: u32
lo: u32
hi: u32
acc: u32
fn run_const() {
  for i in (Z0..Z10).rev() {
    acc rotl= 2
    acc ^= i
  }
  for i in (0..=6).step_by(2).rev() {
    acc rotl= 3
    acc ^= i
  }
  for i in (0..=6).rev().step_by(2) {
    acc rotl= 3
    acc ^= i
  }
  for i in (0..8).step_by(2) {
    acc ^= T[i]
  }
  for i in (0..8).step_by(2).rev() {
    acc ^= T[i]
  }
  for i in (0..8).rev() {
    acc ^= T[i]
  }
  for i in (5..5).step_by(2) {
    acc += i
  }
  for i in (5..3).step_by(2) {
    acc += i
  }
  for i in (5..3).step_by(2).rev() {
    acc += i
  }
  for i in (5..5).step_by(3) {
    acc ^= T[0]
  }
  acc += csum(11) + A[1] + B[1] + C[0] + D[3]
}
fn run_rt() {
  for i in (0..n).step_by(4) {
    acc rotl= 2
    acc ^= i
  }
  for i in (0..n).step_by(3).rev() {
    acc rotl= 2
    acc ^= i
  }
  for i in (0..n).rev().step_by(3) {
    acc rotl= 2
    acc ^= i
  }
  for i in (0..n).rev() {
    acc rotl= 2
    acc ^= i
  }
  for i in (lo..=hi).step_by(4).rev() {
    acc += i & 15
  }
  for i in (lo..hi).rev().step_by(5) {
    acc += i & 15
  }
  for i in (lo..=hi).rev() {
    acc rotl= 1
    acc ^= i & 7
  }
}
fn main() {
  cant run_const()
  cant run_rt()
  recant run_rt()
  cant run_rt()
}
";
    check_ok_runs(
        variants,
        &[
            &[0, 0, 0, 0],
            &[1, 0, 0, 0],
            &[11, 2, 10, 0],
            &[5, 8, 2, 0],
            &[0, 4294967290, 4294967295, 0],
            &[0, 4294967295, 4294967295, 0],
        ],
    );

    let step1_rt = "\
edition \"2027\"
n: u32
acc: u32
fn main() {
  for i in (0..n).step_by(1) {
    acc += i
  }
  for i in (0..n).step_by(1).rev() {
    acc rotl= 1
    acc ^= i
  }
}
";
    assert_eq!(check_ok_runs(step1_rt, &[&[0, 0], &[1, 0], &[7, 0]]), 4);

    let narrow_deferred = "\
edition \"2027\"
n: u8
lo: u16
hi: u16
acc: u32
fn main() {
  for i in (0..n).step_by(3).rev() {
    acc rotl= 2
    acc ^= i as u32
  }
  for i in (lo..=hi).rev().step_by(5) {
    acc += i as u32
  }
}
";
    let empty_t5_deferred = "\
edition \"2027\"
const T: [u32; 8] = [1, 2, 3, 4, 5, 6, 7, 8]
acc: u32
fn main() {
  for i in (5..5).step_by(3) {
    acc ^= T[i]
  }
}
";
    for src in [narrow_deferred, empty_t5_deferred] {
        let f = Temp::with("stride_def.rc", src);
        assert_eq!(
            recant(&["check".as_ref(), f.path().as_os_str()]).code,
            Exit::Ok
        );
        let o = run(stage1(Main::Emit), f.path());
        assert_ne!(o.status.code(), Some(0));
        assert!(String::from_utf8_lossy(&o.stdout).starts_with("refused "));
    }

    let const_high = "\
edition \"2027\"
acc: u32
fn main() {
  for i in (0xFFFFFFF0..=0xFFFFFFFF).step_by(3).rev() {
    acc += i & 15
  }
  for i in (0..6).step_by(2) {
    acc ^= i
  }
  for i in (0..0).step_by(2) {
    acc += i
  }
  for i in (0..0xFFFFFFFF).step_by(0xFFFFFFFF) {
    acc += 1
  }
}
";
    check_ok_runs(const_high, &[&[0]]);

    let const_table_edge = "\
edition \"2027\"
const T: [u32; 5] = [10, 20, 30, 40, 50]
const U: [u32; 9] = [1, 2, 3, 4, 5, 6, 7, 8, 9]
acc: u32
fn main() {
  for i in (0..6).step_by(2) {
    acc ^= T[i]
  }
  for i in (0..6).step_by(2).rev() {
    acc ^= T[i]
  }
  for i in (0..6000).step_by(2) {
    acc ^= T[i & 3]
  }
  for i in (1..8).step_by(2).rev() {
    acc rotl= 3
    acc ^= U[i]
  }
  for i in (1..8).rev().step_by(2) {
    acc rotl= 3
    acc ^= U[i]
  }
  for i in (1..9).step_by(3).rev() {
    acc rotl= 3
    acc ^= U[i]
  }
  for i in (1..9).rev().step_by(3) {
    acc rotl= 3
    acc ^= U[i]
  }
}
";
    check_ok_runs(const_table_edge, &[&[0]]);

    let signed_cfn = "\
edition \"2027\"
const LO: i32 = -10
const HI: i32 = 10
const fn seq(k: u32) -> u32 {
  let mut a: u32 = 0
  if k == 0 {
    for i in (LO..HI).step_by(3) {
      a rotl= 3
      a ^= i as u32
    }
  }
  if k == 1 {
    for i in (LO..HI).step_by(3).rev() {
      a rotl= 3
      a ^= i as u32
    }
  }
  if k == 2 {
    for i in (LO..HI).rev().step_by(3) {
      a rotl= 3
      a ^= i as u32
    }
  }
  if k == 3 {
    for i in (LO..=HI).step_by(3).rev() {
      a rotl= 3
      a ^= i as u32
    }
  }
  if k == 4 {
    for i in (-10..=-5).step_by(2).rev() {
      a rotl= 3
      a ^= i as u32
    }
  }
  if k == 5 {
    for i in (5..-10).step_by(3) {
      a += 1
    }
  }
  if k == 6 {
    for i in (-10..-10).step_by(3) {
      a += 1
    }
  }
  a
}
const R0: u32 = seq(0)
const R1: u32 = seq(1)
const R2: u32 = seq(2)
const R3: u32 = seq(3)
const R4: u32 = seq(4)
const R5: u32 = seq(5)
const R6: u32 = seq(6)
acc: u32
fn main() {
  acc ^= R0
  acc rotl= 1
  acc ^= R1
  acc rotl= 1
  acc ^= R2
  acc rotl= 1
  acc ^= R3
  acc rotl= 1
  acc ^= R4
  acc rotl= 1
  acc ^= R5 + R6
}
";
    check_ok_runs(signed_cfn, &[&[0]]);

    let budget_seq_and_const_outer = "\
edition \"2027\"
n: u32
acc: u32
#[budget(erased_bits <= 0)]
fn helper() {
  for j in (0..n).step_by(2) {
    acc += j
  }
}
#[budget(erased_bits <= 0)]
fn main() {
  for i in 0..4 {
    for j in (0..n).rev() {
      acc += j
    }
  }
  for i in (0..n).step_by(3) {
    acc += 1
  }
  cant helper()
}
";
    check_ok_runs(budget_seq_and_const_outer, &[&[0, 0], &[5, 0]]);

    let fail_closed_bodies = [
        "edition \"2027\"\nx: u32\nfn main() {\n  for i in (1..10).step_by(3).rev() {\n    for j in (0..6).rev().step_by(2) {\n      x rotl= 3\n      x ^= i * 16 + j\n    }\n  }\n}\n",
        "edition \"2027\"\nx: u32\nfn main() {\n  for i in (0..6).step_by(2) {\n    local t: u32 = 0 { t += i; x += t } delocal t = i\n  }\n}\n",
    ];
    for src in fail_closed_bodies {
        let f = Temp::with("stride_fc.rc", src);
        assert_eq!(
            recant(&["check".as_ref(), f.path().as_os_str()]).code,
            Exit::Ok
        );
        let o = run(stage1(Main::Emit), f.path());
        assert_ne!(o.status.code(), Some(0));
        assert!(String::from_utf8_lossy(&o.stdout).starts_with("refused "));
    }
}

#[test]
fn stage1_matches_recant_check_on_strided_loop_errors() {
    let cases = [
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).step_by(0) { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).step_by(-1) { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).step_by(true) { acc += i }\n}\n",
        "edition \"2027\"\ns: u32\nacc: u32\nfn main() {\n  for i in (0..10).step_by(s) { acc += i }\n}\n",
        "edition \"2027\"\nconst fn f(s: u32) -> u32 {\n  let mut a: u32 = 0\n  for i in (0..10).step_by(s) { a += i }\n  a\n}\nconst X: u32 = f(2)\nacc: u32\nfn main() {\n  acc += X\n}\n",
        "edition \"2027\"\nconst S: u32 = 2\nconst fn f(S: u32) -> u32 {\n  let mut a: u32 = 0\n  for i in (0..10).step_by(S) { a += i }\n  a\n}\nconst X: u32 = f(3)\nacc: u32\nfn main() {\n  acc += X\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).step_by(0x1_0000_0000) { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..8194).step_by(2) { acc += 1 }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..4000).step_by(1) { acc += 1 }\n  for i in (0..4000).step_by(2) { acc += 1 }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (5..5).rev() { acc += 1 }\n}\n",
        "edition \"2027\"\nn: u32\nacc: u32\nfn main() {\n  for i in (0..n).step_by(2) { n += 1 }\n}\n",
        "edition \"2027\"\nn: u32\nacc: u32\nfn main() {\n  for i in (0..n).step_by(2) { i += 1 }\n}\n",
        "edition \"2027\"\nsecret n: u32\nacc: u32\nfn main() {\n  for i in (0..n).step_by(2) { acc += 1 }\n}\n",
        "edition \"2027\"\nn: i32\nacc: u32\nfn main() {\n  for i in (0..n).step_by(2) { acc += 1 }\n}\n",
        "edition \"2027\"\nn: u64\nacc: u32\nfn main() {\n  for i in (0..n).step_by(2) { acc += 1 }\n}\n",
        "edition \"2027\"\nn: u8\nm: u16\nacc: u32\nfn main() {\n  for i in (n..m).step_by(2) { acc += 1 }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10) { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in 0..10.rev() { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).rev().rev() { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).step_by(2).step_by(3) { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).rev(1) { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).step_by() { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).foo() { acc += i }\n}\n",
        "acc\nprocedure main\n  for i = (0..10).step_by(2) do acc += i rof\n",
        "edition \"2027\"\nconst A: [u32; 3] = [i for i in (0..11).step_by(3).rev()]\nacc: u32\nfn main() {\n  acc += A[0]\n}\n",
        "edition \"2027\"\nconst T: [u32; 4] = [1, 2, 3, 4]\nacc: u32\nfn main() {\n  for i in (0..6).step_by(2) { acc ^= T[i] }\n}\n",
        "edition \"2027\"\nconst T: [u32; 7] = [1, 2, 3, 4, 5, 6, 7]\nacc: u32\nfn main() {\n  for i in (1..8).step_by(2).rev() { acc ^= T[i] }\n}\n",
        "edition \"2027\"\nconst T: [u32; 7] = [1, 2, 3, 4, 5, 6, 7]\nacc: u32\nfn main() {\n  for i in (1..8).rev().step_by(2) { acc ^= T[i] }\n}\n",
        "edition \"2027\"\nx: u32\nfn main() {\n  for i in (0..6).step_by(2) { with { let t = i + 1 } do { x += t } }\n}\n",
        "edition \"2027\"\nx: u32\nfn main() {\n  for i in (0..2).step_by(2) { with { let t = i + 1 } do { x += t } }\n}\n",
        "edition \"2027\"\nx: u32\nfn main() {\n  for i in (5..5).step_by(2) { with { let t = i + 1 } do { x += t } }\n}\n",
        "edition \"2027\"\nx: u32\nfn f(p: &u32) { x += p }\nfn main() {\n  for i in (0..6).step_by(2) { cant f(&i) }\n}\n",
        "edition \"2027\"\nx: u32\nfn main() {\n  for i in (30..40).step_by(2) { x rotl= i }\n}\n",
        "edition \"2027\"\nconst LO: u32 = 30\nconst HI: u32 = 40\nx: u32\nfn main() {\n  for i in (LO..HI).step_by(2) { x rotl= i }\n}\n",
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (0..10).step_by(0) { a += i }\n  a\n}\nx: u32\nfn main() { x += 1 }\n",
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (0..10).step_by(-1) { a += i }\n  a\n}\nx: u32\nfn main() { x += 1 }\n",
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (0..10).step_by(true) { a += i }\n  a\n}\nx: u32\nfn main() { x += 1 }\n",
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (0..10).step_by(NOPE) { a += i }\n  a\n}\nx: u32\nfn main() { x += 1 }\n",
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (0..10).step_by(1 / 0) { a += i }\n  a\n}\nx: u32\nfn main() { x += 1 }\n",
        "edition \"2027\"\nstruct P { a: u32 }\nconst S: P = P { a: 2 }\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (0..10).step_by(S) { a += i }\n  a\n}\nx: u32\nfn main() { x += 1 }\n",
        "edition \"2027\"\nconst fn f(c: bool) -> u32 {\n  let mut a: u32 = 0\n  if c { for i in (0..10).step_by(0) { a += i } }\n  a\n}\nconst X: u32 = f(false)\nx: u32\nfn main() { x += X }\n",
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (false..true).step_by(1) { a += 1 }\n  a\n}\nx: u32\nfn main() { x += 1 }\n",
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (false..true).step_by(1) { a += 1 }\n  a\n}\nconst X: u32 = f()\nx: u32\nfn main() { x += X }\n",
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (false..0).step_by(1) { a += 1 }\n  a\n}\nx: u32\nfn main() { x += 1 }\n",
    ];
    for src in cases {
        check_refuse_both(src, None);
    }
    check_refuse_both(
        "edition \"2027\"\nsecret n: u32\nacc: u32\nfn main() {\n  for i in (0..n).step_by(2) { acc += 1 }\n}\n",
        Some("R-SEC-001"),
    );
    check_refuse_both(
        "edition \"2027\"\nn: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in (0..n).step_by(2) { burn acc }\n}\n",
        None,
    );
    let nested_budget_cases = [
        "edition \"2027\"\nn: u32\nq: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n {\n    for j in 0..q { acc += j }\n  }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nacc: u32\n#[budget(erased_bits <= 8)]\nfn main() {\n  for i in (0..n).step_by(2) {\n    for j in (0..=q).rev() { acc += 1 }\n  }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nr: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n {\n    for j in 0..q {\n      for k in 0..r { acc += 1 }\n    }\n  }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nacc: u32\nfn inner() {\n  for j in 0..q { acc += j }\n}\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n { cant inner() }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nacc: u32\nfn inner() {\n  for j in (0..q).rev() { acc += j }\n}\nfn mid() {\n  cant inner()\n}\n#[budget(erased_bits <= 8)]\nfn main() {\n  for i in (0..n).step_by(2) { cant mid() }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nf: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n {\n    if f != 0 { for j in 0..q { acc += j } } fi f != 0\n  }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n {\n    for k in 0..2 { for j in 0..q { acc += j } }\n  }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n {\n    local t: u32 = 0 { for j in 0..q { acc += j } } delocal t = 0\n  }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nf: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n {\n    with { f += 1 } do { for j in 0..q { acc += j } }\n  }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nf: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n {\n    with { for j in 0..q { acc += j } } do { f += 1 }\n  }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nacc: u32\nfn inner() {\n  for j in 0..q { acc += j }\n}\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n { recant inner() }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n { cant inner() }\n}\nfn inner() {\n  for j in 0..q { acc += j }\n}\n",
        "edition \"2027\"\nq: u32\nacc: u32\nfn inner() {\n  for j in 0..q {\n    for t in 0..4000000 { acc += 1 }\n  }\n}\n#[budget(erased_bits <= 0)]\nfn main() {\n  for k in 0..4000000 { cant inner() }\n}\n",
    ];
    for src in nested_budget_cases {
        check_refuse_both(src, Some("R-NRG-002"));
    }
    let heavy_inner = "edition \"2027\"\nq: u32\nacc: u32\nfn inner() {\n  for j in 0..q {\n    for t in 0..4000000 { acc += 1 }\n  }\n}\n";
    let calls_1024 = "  cant inner()\n".repeat(1024);
    let seq1024 =
        format!("{heavy_inner}#[budget(erased_bits <= 0)]\nfn main() {{\n{calls_1024}}}\n");
    let calls_32_in = "  cant inner()\n".repeat(32);
    let calls_32_mid = "  cant mid()\n".repeat(32);
    let chain32x32 = format!(
        "{heavy_inner}fn mid() {{\n{calls_32_in}}}\n#[budget(erased_bits <= 0)]\nfn main() {{\n{calls_32_mid}}}\n"
    );
    for src in [&seq1024, &chain32x32] {
        check_refuse_both(src, Some("R-NRG-002"));
    }
    let data_bud = "edition \"2027\"\nn: u32\nacc: u32\n#[budget(erased_bits <= 0, data <= 10)]\nfn main() {\n  for i in (0..n).step_by(2) { acc += 1 }\n}\n";
    let f = Temp::with("stride_data_bud.rc", data_bud);
    let o = run(stage1(Main::Emit), f.path());
    assert_ne!(o.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&o.stdout).starts_with("refused "));
}

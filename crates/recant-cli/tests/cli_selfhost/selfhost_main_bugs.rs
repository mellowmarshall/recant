use crate::cgen_helpers::width;
use crate::selfhost::{Main, run, stage1};
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::{first_diagnostic, marked, refused_at};
use crate::support::{Temp, csv, recant};
use recant_cli::exit::Exit;

fn mir_nvars(path: &std::path::Path) -> usize {
    let m = recant(&["mir".as_ref(), path.as_os_str()]);
    assert_eq!(m.code, Exit::Ok, "{}", m.err);
    let line = m.out.lines().next().expect("vars line");
    line.split_whitespace().count() - 1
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
    let f = Temp::with("main_bug_ok.rc", src);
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
            let end = got.replace("] m [", ",").replace(['[', ']', ' '], "");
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
}

fn check_refused_bounded(src: &str) -> usize {
    let f = Temp::with("main_bug_bad.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(
        chk.code,
        Exit::Diagnostics,
        "expected check error:\n{src}\n{}",
        chk.err
    );
    let o = run(stage1(Main::Emit), f.path());
    assert_ne!(o.status.code(), Some(0), "stage 1 accepted:\n{src}");
    let out = String::from_utf8_lossy(&o.stdout);
    let at: usize = out
        .strip_prefix("refused ")
        .unwrap_or_else(|| {
            panic!(
                "expected clean refusal:\n{src}\nstdout={out:?}\nstderr={:?}",
                String::from_utf8_lossy(&o.stderr)
            )
        })
        .trim_end()
        .parse()
        .expect("refusal offset");
    assert!(at <= src.len(), "offset {at} > len {}:\n{src}", src.len());
    at
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_fixes_main_bug_1a_and_1b_wmk_and_oob() {
    let idx_in_if_and_for = "\
edition \"2027\"
x: u32
a: [u32; 4]
fn touch(p: &mut u32) { p += 1 }
fn main() {
  if x == 0 { cant touch(&mut a[0]) }
  for k in 0..x { cant touch(&mut a[0]) }
}
";
    check_ok(idx_in_if_and_for, &[&[0], &[1], &[3]]);

    let nested_idx = "\
edition \"2027\"
x: u32
b: [u32; 4]
a: [u32; 4]
fn touch(p: &mut u32) { p += 1 }
fn outer(q: &mut u32) {
  q += 1
  if x == 0 { cant touch(&mut b[0]) }
}
fn main() { cant outer(&mut a[x]) }
";
    check_ok(nested_idx, &[&[0], &[2]]);

    let arr_slice_rec = "\
edition \"2027\"
x: u32
a: [u32; 4]
struct S { d: [u32; 4] }
s: S
fn touch_arr(p: &mut [u32; 4]) { p[0] += 1 }
fn touch_slice(p: &mut [u32]) { p[0] += 1 }
fn touch_s(p: &mut S) { p.d[0] += 1 }
fn main() {
  for k in 0..x {
    cant touch_arr(&mut a)
    cant touch_slice(&mut a[0..2])
    cant touch_s(&mut s)
  }
}
";
    check_ok(arr_slice_rec, &[&[0], &[3]]);

    let oob_probe = "\
edition \"2027\"
big: [u32; 1115000]
struct S { a: [u32; 4] }
s: S
x: u32
fn touch_s(p: &mut S) { p.a[0] += 1 }
fn main() {
  for k in 0..x { cant touch_s(&mut s) }
}
";
    let f = Temp::with("main_bug_1b_oob.rc", oob_probe);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{oob_probe}\n{}", chk.err);
    let part = emitted(f.path()).expect("stage 1 must not crash with SBounds");
    assert_eq!(c_nvars(&part), mir_nvars(f.path()));
    assert!(part.contains("RC_MSIZE ((size_t)1115004)"), "{part}");
    let _compiled = native(&part);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_fixes_main_bug_2_cloop_cl_ct_clobber() {
    let src = "\
edition \"2027\"
const OFF: u32 = 1
const UOFF = 1
const K32: [u32; 4] = [10, 20, 30, 40]
const K8: [u8; 4] = [1, 2, 3, 4]
const K64: [u64; 4] = [100, 0x1_0000_0001, 200, 0x2_0000_0002]
o32: u32
o8: u8
o64: u64
fn main() {
  for k in 0..3 {
    o32 += K32[k + OFF]
    o32 ^= K32[k + UOFF]
    o8 += K8[k + OFF]
    o8 ^= K8[k + UOFF]
    o64 += K64[k + OFF]
    o64 ^= K64[k + UOFF]
  }
}
";
    check_ok(src, &[&[0], &[5, 7, 9]]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_fixes_main_bug_3_strided_for_s2_clobber() {
    let src = "\
edition \"2027\"
const fn step() -> u32 {
  let mut s: u32 = 0
  for j in 0..2 { s += 1 }
  return s
}
const fn step_rev() -> u32 {
  let mut s: u32 = 0
  for j in (0..6).step_by(2).rev() { s += 1 }
  return s
}
n: u32
out: u32
fn main() {
  for k in (0..n).step_by(step()) { out += k + 1 }
  for k in (0..6).step_by(step()) { out += k + 10 }
  for k in (5..2).step_by(step()) { out += 1000 }
  for k in (0..n).step_by(step_rev()).rev() { out ^= k + 3 }
  for k in (9..4).step_by(step_rev()) { out += 2000 }
}
";
    check_ok(src, &[&[0, 0], &[1, 0], &[7, 5]]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_fixes_main_bug_4_and_7b_cfn_ofncheck_clobbers() {
    let bug4 = "\
edition \"2027\"
const fn f() -> u32 {
  let mut x: u32 = 0
  x = C
  x += U
  x ^= C
  return x
}
const C: u32 = 7
const U = 5
out: u32
fn main() { out += f() }
";
    check_ok(bug4, &[&[0], &[9]]);

    let bug7b = "\
edition \"2027\"
const K: [u32; 2] = [10, 20]
const fn g1() -> u32 { return 1 }
const fn g2() -> u32 {
  let y: u32 = if true { 1 } else { 0 }
  return y
}
const fn f1(c: bool) -> u32 {
  let x: u32 = if c { K[g1()] } else { 0 }
  return x
}
const fn f2(c: bool) -> u32 {
  let x: u32 = if c { K[g2()] } else { 0 }
  return x
}
out: u32
fn main() { out += f1(true) + f2(true) + f2(false) }
";
    check_ok(bug7b, &[&[0], &[3]]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_fixes_main_bug_5_and_7a_cword_and_ematch_span() {
    let bug5 = "\
edition \"2027\"
struct B { a: [u32; 2] }
struct P { x: u32 }
const fn n() -> u32 {
  let p: P = P { x: 2 }
  return p.x
}
struct Q { a: [u32; n()], y: u32 }
buf: B
pts1: [P; len(buf.a)]
pts2: [P; n()]
q: Q
fn f(r: &mut [P; len(buf.a)]) {
  r[0].x += 1
  r[1].x += 2
}
fn main() {
  cant f(&mut pts1)
  pts2[0].x += 3
  pts2[1].x += 4
  q.a[0] += 5
  q.y += 6
}
";
    check_ok(bug5, &[&[0], &[1, 2, 3, 4, 5]]);

    let bug7a = "\
edition \"2027\"
x: u32
a: [u32; 2]
b: [u32; 2]
out: u32
fn main() {
  a[0] += x
  b[1] += x * 2
  match a[0] + 1 {
    1 => { out += 1 },
    _ => { out += 2 },
  }
  match a[0] + b[1] {
    0 => { out += 4 },
    3 => { out += 8 },
    _ => { out += 16 },
  }
}
";
    check_ok(bug7a, &[&[0], &[1], &[2]]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_main_bug_neighbors_with_exact_offsets() {
    let exact_cases = [
        "\
edition \"2027\"
x: u32
fn touch(p: &mut u32) { p += 1 }
fn main() {
  if x == 0 { cant touch(&mut x) @}
}
",
        "\
edition \"2027\"
x: u32
fn touch(p: &mut u32) { p += 1 }
fn main() {
  for k in @0..x { cant touch(&mut x) }
}
",
        "\
edition \"2027\"
x: u32
struct S { a: [u32; 4] }
s: S
fn touch_s(p: &mut S, q: &mut u32) {
  p.a[0] += 1
  q += 1
}
fn main() {
  for k in @0..x { cant touch_s(&mut s, &mut x) }
}
",
        "\
edition \"2027\"
const fn f() -> u32 {
  let mut x: u32 = 0
  @x = C
  return x
}
const C: u8 = 7
out: u32
fn main() { out += f() }
",
        "\
edition \"2027\"
const K: [u32; 2] = [10, 20]
const fn g() -> u32 { return 2 }
const fn f(c: bool) -> u32 {
  let x: u32 = if c { @K[g()] } else { 0 }
  return x
}
out: u32
fn main() { out += f(true) }
",
        "\
edition \"2027\"
a: [u32; 2]
out: u32
fn main() {
  match a[0] + 1 {
    1 => { @missing += 1 },
    _ => {},
  }
}
",
    ];
    for case in exact_cases {
        let (src, at) = marked(case);
        assert_eq!(first_diagnostic(&src), Some(at), "check:\n{src}");
        assert_eq!(refused_at(&src), Some(at), "stage 1:\n{src}");
    }

    let arr_assign = "\
edition \"2027\"
const fn f() -> u32 {
  let mut x: u32 = 0
  x = @ARR
  return x
}
const ARR: [u32; 2] = [1, 2]
out: u32
fn main() { out += f() }
";
    let (src, at) = marked(arr_assign);
    assert_eq!(check_refused_bounded(&src), at, "stage 1:\n{src}");

    let big_off = "\
edition \"2027\"
const BIG_OFF: u32 = 2
const K: [u32; 4] = [10, 20, 30, 40]
out: u32
fn main() {
  for k in 0..3 { out += @K[k + BIG_OFF] }
}
";
    let (src, at) = marked(big_off);
    assert_eq!(check_refused_bounded(&src), at, "stage 1:\n{src}");

    let match_write = "\
edition \"2027\"
a: [u32; 2]
fn main() {
  match a[0] + 1 {
    1 => { a[0] += 1 },
    _ => {},
  }
}
";
    check_refused_bounded(match_write);

    let struct_bound = "\
edition \"2027\"
struct S { x: u32, a: [u32; 4] }
s: S
fn touch_s(p: &mut S) {
  p.x += 1
  p.a[0] += 1
}
fn main() {
  for k in 0..s.x { cant touch_s(&mut s) }
}
";
    check_refused_bounded(struct_bound);
}

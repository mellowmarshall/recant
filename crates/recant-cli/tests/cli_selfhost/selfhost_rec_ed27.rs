use crate::cgen_helpers::width;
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

fn check_ok_runs(src: &str, stores: &[Vec<u32>]) {
    let f = Temp::with("rec_ed27_ok.rc", src);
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
        let mut s = ws.clone();
        s.resize(w, 0);
        let c = csv(&s);
        let r = recant(&[
            "run", path, "--fuel", "1000", "--budget", "1000", "--store", &c,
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
                "1000",
                "--budget",
                "1000",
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
        "missing refused line for:\n{src}\nstdout={out:?}\nstderr={:?}",
        String::from_utf8_lossy(&o.stderr)
    );
}

fn check_refuse_both(src: &str, code: Option<&str>) {
    let f = Temp::with("rec_ed27_bad.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Diagnostics, "{src}\n{}", chk.err);
    if let Some(c) = code {
        assert!(
            chk.err.contains(c) || chk.out.contains(c),
            "expected {c} for:\n{src}\ngot:\n{}\n{}",
            chk.err,
            chk.out
        );
    }
    assert_refused_cleanly(f.path(), src);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_runs_ed2027_homed_recursion_with_wide_secret_and_indexed_args() {
    let wide_scalar = "\
edition \"2027\";
n: u64;
by: u64;
acc: u64;
fn walk(k: &mut u64, step: &u64, out: &mut u64) {
  if k != 0 {
    local j: u64 = k - 1 {
      cant walk(&mut j, step, out)
      out += k * step
    } delocal j = k - 1
  } fi k != 0
}
fn main() {
  cant walk(&mut n, &by, &mut acc)
}
";
    check_ok_runs(
        wide_scalar,
        &[vec![0, 0, 0, 0], vec![3, 0, 7, 0], vec![4, 0, 0, 1]],
    );

    let wide_signed = "\
edition \"2027\";
n: u32;
step: i64;
acc: i64;
fn addn(k: &mut u32, by: &i64, out: &mut i64) {
  if k != 0 {
    k -= 1
    cant addn(k, by, out)
    k += 1
    out += by
  } fi k != 0
}
fn main() {
  cant addn(&mut n, &step, &mut acc)
}
";
    check_ok_runs(
        wide_signed,
        &[vec![0, 0, 0], vec![3, 5, 0], vec![2, u32::MAX, u32::MAX]],
    );

    let wide_record = "\
edition \"2027\";
struct Pair { lo: u32, hi: u64 }
n: u32;
a: Pair;
b: Pair;
fn acc(k: &mut u32, src: &Pair, dst: &mut Pair) {
  if k != 0 {
    dst.lo += src.lo + k
    dst.hi += src.hi + (1 << 32)
    k -= 1
    cant acc(k, src, dst)
    k += 1
  } fi k != 0
}
fn main() {
  cant acc(&mut n, &a, &mut b)
}
";
    check_ok_runs(wide_record, &[vec![0, 1, 2, 0], vec![3, 5, 7, 1]]);

    let indexed_caller = "\
edition \"2027\";
n: u32;
i: u32;
buf: [u32; 4];
buf2: [u32; 4];
wbuf: [u64; 3];
fn bump(k: &mut u32, x: &mut u32, y: &u32, w: &mut u64) {
  if k != 0 {
    x += k + y
    w += 1 << 32
    k -= 1
    cant bump(k, x, y, w)
    k += 1
  } fi k != 0
}
fn helper() {
  local t: u32 = 1 {
    cant bump(&mut n, &mut buf[i], &buf2[2], &mut wbuf[1])
  } delocal t = 1
}
fn main() {
  cant helper()
}
";
    check_ok_runs(
        indexed_caller,
        &[vec![0, 0], vec![3, 0], vec![2, 1], vec![1, 4]],
    );

    let secret_cycle = "\
edition \"2027\";
struct Keys { secret k: u32, p: u32 }
n: u32;
secret key: u32;
secret acc: u32;
secret wkey: u64;
secret wacc: u64;
ks: Keys;
out: u32;
fn mix(c: &mut u32, s: &secret u32, dst: &mut secret u32, ws: &secret u64, wd: &mut secret u64, r: &mut Keys) {
  if c != 0 {
    dst ^= s
    wd ^= ws
    r.k ^= s
    r.p += c
    c -= 1
    cant mix(c, s, dst, ws, wd, r)
    c += 1
  } fi c != 0
}
fn main() {
  cant mix(&mut n, &key, &mut acc, &wkey, &mut wacc, &mut ks)
  out ^= declassify(acc)
}
";
    check_ok_runs(secret_cycle, &[vec![0, 9, 0], vec![3, 5, 0, 11, 2]]);

    let nonrec_slice_interop = "\
edition \"2027\";
n: u32;
acc: u32;
arr: [u32; 3];
fn sum_slice(s: &[u32], out: &mut u32) {
  out += len(s)
}
fn rec(k: &mut u32, out: &mut u32) {
  if k != 0 {
    cant sum_slice(&arr, out)
    k -= 1
    cant rec(k, out)
    k += 1
  } fi k != 0
}
fn main() {
  cant rec(&mut n, &mut acc)
}
";
    check_ok_runs(nonrec_slice_interop, &[vec![0], vec![2]]);

    let rec_slice = "\
edition \"2027\";
n: u32;
acc: u32;
buf: [u32; 4];
fn sum_rec(s: &mut [u32], k: &mut u32, out: &mut u32) {
  if k != 0 {
    s[0] += k
    out += len(s)
    k -= 1
    cant sum_rec(&mut s[1..len(s)], k, out)
    k += 1
  } fi k != 0
}
fn main() {
  cant sum_rec(&mut buf, &mut n, &mut acc)
}
";
    check_ok_runs(rec_slice, &[vec![0, 0], vec![2, 0]]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_ed2027_rchg010_and_recursive_limits() {
    let both: &[(&str, Option<&str>)] = &[
        (
            "edition \"2027\";\nn: u32;\nx: u32;\nfn f(k: &mut u32, a: &u32, b: &u32) {\n  if k != 0 {\n    k -= 1\n    cant f(k, a, b)\n    k += 1\n  } fi k != 0\n}\nfn main() {\n  cant f(&mut n, &x, &x)\n}\n",
            Some("R-CHG-010"),
        ),
        (
            "edition \"2027\";\nstruct P { lo: u32, hi: u64 }\nn: u32;\ng: P;\nfn f(k: &mut u32, a: &P, b: &P) {\n  if k != 0 {\n    k -= 1\n    cant f(k, a, b)\n    k += 1\n  } fi k != 0\n}\nfn main() {\n  cant f(&mut n, &g, &g)\n}\n",
            Some("R-CHG-010"),
        ),
        (
            "edition \"2027\";\nstruct P { lo: u32, hi: u64 }\nn: u32;\ng: P;\nfn f(k: &mut u32, a: &u32, b: &P) {\n  if k != 0 {\n    k -= 1\n    cant f(k, a, b)\n    k += 1\n  } fi k != 0\n}\nfn main() {\n  cant f(&mut n, &g.lo, &g)\n}\n",
            Some("R-CHG-010"),
        ),
        (
            "edition \"2027\";\nstruct P { lo: u32, hi: u64 }\nn: u32;\ng: P;\nfn f(k: &mut u32, a: &P, b: &u32) {\n  if k != 0 {\n    k -= 1\n    cant f(k, a, b)\n    k += 1\n  } fi k != 0\n}\nfn main() {\n  cant f(&mut n, &g, &g.lo)\n}\n",
            Some("R-CHG-010"),
        ),
        (
            "edition \"2027\";\nn: u32;\nbuf: [u32; 4];\nfn f(k: &mut u32, s: &[u32], t: &[u32]) {\n  if k != 0 {\n    k -= 1\n    cant f(k, s, t)\n    k += 1\n  } fi k != 0\n}\nfn main() {\n  cant f(&mut n, &buf[0..2], &buf[2..4])\n}\n",
            Some("R-CHG-010"),
        ),
        (
            "edition \"2027\";\nn: u32;\nstep: u32;\nout: u32;\nfn f(k: &mut u32, s: &u32) {\n  if k != 0 {\n    out += step + s\n    k -= 1\n    cant f(k, s)\n    k += 1\n  } fi k != 0\n}\nfn main() {\n  cant f(&mut n, &step)\n}\n",
            Some("R-CHG-010"),
        ),
        (
            "edition \"2027\";\nn: u32;\nstep: u32;\nout: u32;\nfn rd() {\n  out += step\n}\nfn f(k: &mut u32, s: &u32) {\n  if k != 0 {\n    cant rd()\n    k -= 1\n    cant f(k, s)\n    k += 1\n  } fi k != 0\n}\nfn main() {\n  cant f(&mut n, &step)\n}\n",
            Some("R-CHG-010"),
        ),
        (
            "edition \"2027\";\nn: u32;\nstep: u32;\nout: u64;\nfn f(k: &mut u32, s: &u32) {\n  if k != 0 {\n    out += (step as u64) + (s as u64)\n    k -= 1\n    cant f(k, s)\n    k += 1\n  } fi k != 0\n}\nfn main() {\n  cant f(&mut n, &step)\n}\n",
            Some("R-CHG-010"),
        ),
        (
            "edition \"2027\";\nn: u32;\nbig: u64;\nout: u32;\nfn f(k: &mut u32, s: &u64) {\n  if k != 0 {\n    out += (big as u32)\n    k -= 1\n    cant f(k, s)\n    k += 1\n  } fi k != 0\n}\nfn main() {\n  cant f(&mut n, &big)\n}\n",
            Some("R-CHG-010"),
        ),
        (
            "edition \"2027\";\nn: u32;\na: [u32; 4];\ni: u32;\nout: u32;\nfn f(k: &mut u32, s: &u32) {\n  if k != 0 {\n    out += a[0] + s\n    k -= 1\n    cant f(k, s)\n    k += 1\n  } fi k != 0\n}\nfn main() {\n  cant f(&mut n, &a[i])\n}\n",
            Some("R-CHG-010"),
        ),
        (
            "edition \"2027\";\nn: u32;\na: [u32; 4];\ni: u32;\nout: u32;\nfn rd() {\n  out += a[0]\n}\nfn f(k: &mut u32, s: &u32) {\n  if k != 0 {\n    cant rd()\n    k -= 1\n    cant f(k, s)\n    k += 1\n  } fi k != 0\n}\nfn main() {\n  cant f(&mut n, &a[i])\n}\n",
            Some("R-CHG-010"),
        ),
        (
            "edition \"2027\";\nn: u32;\na: [u32; 4];\nfn f(k: &mut u32, s: &[u32; 4]) {\n  if k != 0 {\n    k -= 1\n    cant f(k, s)\n    k += 1\n  } fi k != 0\n}\nfn main() {\n  cant f(&mut n, &a)\n}\n",
            None,
        ),
        (
            "edition \"2027\";\nn: u32;\n#[budget(time <= 100)]\nfn f(k: &mut u32) {\n  if k != 0 {\n    k -= 1\n    cant f(k)\n    k += 1\n  } fi k != 0\n}\nfn main() {\n  cant f(&mut n)\n}\n",
            None,
        ),
        (
            "edition \"2027\";\nn: u32;\nbuf: [u32; 4];\nfn f(k: &mut u32, a: &mut u32) {\n  if k != 0 {\n    k -= 1\n    cant f(k, &mut buf[0])\n    k += 1\n  } fi k != 0\n}\nfn main() {\n  cant f(&mut n, &mut buf[1])\n}\n",
            Some("R-CHG-010"),
        ),
        (
            "edition \"2027\";\nn: u32;\nbuf: [u32; 4];\nfn p() {\n  if n != 0 {\n    n -= 1\n    cant q(&mut buf[0])\n    n += 1\n  } fi n != 0\n}\nfn q(x: &mut u32) {\n  x += 1\n  cant p()\n}\nfn main() {\n  cant p()\n}\n",
            Some("R-CHG-010"),
        ),
    ];
    for (src, code) in both {
        check_refuse_both(src, *code);
    }

    let fail_closed: &[&str] = &[
        "edition \"2027\";\nn: u32;\na: [u32; 4];\ni: u32;\nj: u32;\nfn f(k: &mut u32, x: &u32, y: &u32) {\n  if k != 0 {\n    k -= 1\n    cant f(k, x, y)\n    k += 1\n  } fi k != 0\n}\nfn main() {\n  cant f(&mut n, &a[i], &a[j])\n}\n",
    ];
    for src in fail_closed {
        let f = Temp::with("rec_ed27_fc.rc", src);
        let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(chk.code, Exit::Ok, "{src}\n{}", chk.err);
        assert_refused_cleanly(f.path(), src);
    }

    let mut decls = String::new();
    let mut params = Vec::new();
    let mut names = Vec::new();
    let mut args = Vec::new();
    for idx in 0..1200 {
        decls.push_str(&format!("g{idx}: u64;\n"));
        params.push(format!("p{idx}: &u64"));
        names.push(format!("p{idx}"));
        args.push(format!("&g{idx}"));
    }
    let wide_many = format!(
        "edition \"2027\";\nn: u32;\n{decls}fn big(k: &mut u32, {}) {{\n  if k != 0 {{\n    k -= 1\n    cant big(k, {})\n    k += 1\n  }} fi k != 0\n}}\nfn main() {{\n  cant big(&mut n, {})\n}}\n",
        params.join(", "),
        names.join(", "),
        args.join(", "),
    );
    let f = Temp::with("rec_ed27_1200_u64.rc", &wide_many);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{}", chk.err);
    assert_refused_cleanly(f.path(), "1200 u64 params");
}

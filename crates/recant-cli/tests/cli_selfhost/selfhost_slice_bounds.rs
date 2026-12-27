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

fn check_ok_runs(src: &str, stores: &[(&[u32], &[u32])]) -> Vec<(Option<i32>, String)> {
    let f = Temp::with("slice_bnd_ok.rc", src);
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
    let m = width(&part) - want_nvars;
    let path = f.path().to_str().expect("path");
    let mut results = Vec::new();
    for (ws, mem) in stores {
        let mut s = ws.to_vec();
        s.resize(want_nvars, 0);
        if m > 0 {
            let mut mm = mem.to_vec();
            mm.resize(m, 0);
            s.extend(mm);
        }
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
        results.push((code, got));
    }
    results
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
    let f = Temp::with("slice_bnd_bad.rc", src);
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
fn stage1_runs_slice_fns_with_turbofish_and_compound_slice_bounds() {
    let spec_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/examples/scoped/slice_fns.rc");
    let slice_fns = std::fs::read_to_string(&spec_path)
        .expect("read slice_fns.rc")
        .replace("cant tail(&mut g, &z)", "cant tail::<8>(&mut g, &z)");
    let mem = [1, 3, 5, 7, 9, 11, 13, 15];
    let slice_runs = check_ok_runs(
        &slice_fns,
        &[
            (&[8, 0, 0, 0, 8], &mem),
            (&[10, 0, 0, 2, 6], &mem),
            (&[1, 0, 0, 4, 4], &mem),
            (&[0, 0, 0, 0, 1], &mem),
            (&[3, 0, 0, 7, 9], &mem),
            (&[3, 0, 0, 5, 3], &mem),
        ],
    );
    assert_eq!(slice_runs[0].0, Some(0), "{:?}", slice_runs[0]);
    assert!(
        slice_runs[0].1.starts_with(
            "[8, 0, 4, 0, 8, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 7, 9, 11, 13, 15, 17, 19,"
        ),
        "unexpected slice_fns run line 1: {}",
        slice_runs[0].1
    );
    assert_eq!(
        slice_runs
            .iter()
            .filter(|(code, _)| *code == Some(0))
            .count(),
        4,
        "{slice_runs:?}"
    );
    assert_ne!(slice_runs[4].0, Some(0), "{:?}", slice_runs[4]);
    assert_eq!(slice_runs[4].1, "stop SAssert");
    assert_ne!(slice_runs[5].0, Some(0), "{:?}", slice_runs[5]);
    assert_eq!(slice_runs[5].1, "stop SAssert");

    let len_loops = "\
edition \"2027\";
lo: u32;
hi: u32;
k: u32;
acc: u32;
secret accs: u32;
g: [u32; 6];
gs: secret [u32; 4];
b: [u8; 4];
fn visit(s: &[u32], out: &mut u32) {
  for i in 0..len(s) {
    local t: u32 = 0 {
      t ^= s[i]
      out += t
      t ^= s[i]
    } delocal t = 0
  }
  if len(s) != 0 {
    for j in 0..len(s) - 1 {
      out += 1
    }
  } fi len(s) != 0
}
fn bump_mut(s: &mut [u32], out: &mut u32) {
  for i in 0..len(s) {
    s[i] += 1
    out += 1
  }
}
fn visit_u8(s: &[u8], out: &mut u32) {
  for i in 0..len(s) {
    out += 1
  }
}
fn visit_sec(secret s: &[u32], out: &mut secret u32) {
  for i in 0..len(s) {
    out += 1
  }
}
fn main() {
  cant visit(&g[lo..hi], &mut acc)
  recant visit(&g[lo..hi], &mut acc)
  cant bump_mut(&mut g[lo..hi], &mut acc)
  cant visit_u8(&b[0..len(b)], &mut acc)
  cant visit_sec(&gs, &mut accs)
  for idx in 0..len(g) - k {
    acc += idx
  }
}
";
    check_ok_runs(
        len_loops,
        &[
            (&[0, 0, 2], &[]),
            (&[1, 1, 2], &[]),
            (&[1, 2, 2], &[]),
            (&[0, 6, 3], &[]),
            (&[2, 5, 6], &[]),
            (&[5, 7, 1], &[]),
            (&[4, 2, 1], &[]),
        ],
    );

    let compound = "\
edition \"2027\";
lo: u32;
hi: u32;
mid: u32;
acc: u32;
g: [u32; 8];
fn touch(s: &mut [u32], out: &mut u32) {
  for i in 0..len(s) {
    s[i] += 1
    out += 1
  }
}
fn pair(a: &mut [u32], b: &mut [u32], out: &mut u32) {
  cant touch(a, out)
  cant touch(b, out)
}
fn main() {
  cant touch(&mut g[lo + 1..hi - 1], &mut acc)
  cant pair(&mut g[0..mid], &mut g[mid..len(g)], &mut acc)
  cant pair(&mut g[0..2], &mut g[lo + 1..hi], &mut acc)
}
";
    check_ok_runs(
        compound,
        &[
            (&[0, 5, 3], &[]),
            (&[1, 6, 0], &[]),
            (&[2, 7, 8], &[]),
            (&[0, 3, 4], &[]),
            (&[0, 1, 4], &[]),
            (&[u32::MAX, 4, 2], &[]),
        ],
    );

    let ed26_compound = "\
n a
array g[4]
procedure f(array x[])
  x[0] += 1
procedure main
  call f(g[0..a + 1])
";
    check_ok_runs(
        ed26_compound,
        &[(&[0, 0], &[]), (&[0, 2], &[]), (&[0, 4], &[])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_invalid_for_len_and_compound_slice_bounds() {
    let both: &[(&str, Option<&str>)] = &[
        (
            "edition \"2027\";\ng: [u32; 4];\nsecret n: u32;\nacc: u32;\nfn f(s: &[u32]) {\n  for i in 0..n {\n    acc += i\n  }\n}\nfn main() {\n  cant f(&g)\n}\n",
            Some("R-SEC-001"),
        ),
        (
            "edition \"2027\";\ng: [u32; 4];\nsecret lo: u32;\nacc: u32;\nfn f(s: &[u32]) {\n  for i in lo..len(s) {\n    acc += i\n  }\n}\nfn main() {\n  cant f(&g)\n}\n",
            Some("R-SEC-001"),
        ),
        (
            "edition \"2027\";\ng: [u32; 4];\nsecret k: u32;\nfn f(s: &[u32]) {\n  skip\n}\nfn main() {\n  cant f(&g[k..len(g)])\n}\n",
            Some("R-SEC-002"),
        ),
        (
            "edition \"2027\";\ng: [u32; 4];\nsecret k: u32;\nfn f(s: &[u32]) {\n  skip\n}\nfn main() {\n  cant f(&g[0..k])\n}\n",
            Some("R-SEC-002"),
        ),
        (
            "edition \"2027\";\ng: [u32; 4];\nmid: u32;\nsecret k: u32;\nfn f(s: &[u32]) {\n  skip\n}\nfn main() {\n  cant f(&g[mid + k..len(g)])\n}\n",
            Some("R-SEC-002"),
        ),
        (
            "edition \"2027\";\ng: [u32; 4];\nmid: u32;\nsecret k: u32;\nfn f(s: &[u32]) {\n  skip\n}\nfn main() {\n  cant f(&g[0..mid + k])\n}\n",
            Some("R-SEC-002"),
        ),
        (
            "edition \"2027\";\ng: [u32; 4];\nk: u32;\nfn f(s: &mut [u32], x: &mut u32) {\n  x += 1\n}\nfn main() {\n  cant f(&mut g[k + 1..len(g)], &mut k)\n}\n",
            None,
        ),
        (
            "edition \"2027\";\ng: [u32; 4];\nk: u32;\nfn f(s: &mut [u32], x: &mut u32) {\n  x += 1\n}\nfn main() {\n  cant f(&mut g[0..k + 1], &mut k)\n}\n",
            None,
        ),
        (
            "edition \"2027\";\nstruct P { x: u32, y: u32 }\ng: [u32; 4];\np: P;\nfn f(s: &mut [u32], q: &mut P) {\n  q.x += 1\n}\nfn main() {\n  cant f(&mut g[p.x + 1..len(g)], &mut p)\n}\n",
            None,
        ),
        (
            "edition \"2027\";\ng: [u32; 4];\nk: u32;\nfn f(s: &mut [u32]) {\n  k += 1\n}\nfn main() {\n  cant f(&mut g[k + 1..len(g)])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\ng: [u32; 4];\nk: u32;\nfn h() {\n  k += 1\n}\nfn f(s: &mut [u32]) {\n  cant h()\n}\nfn main() {\n  cant f(&mut g[0..k + 1])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\ng: [u32; 4];\nneg: i32;\nfn f(s: &[u32]) {\n  skip\n}\nfn main() {\n  cant f(&g[neg + 1..len(g)])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\ng: [u32; 4];\nw: u64;\nfn f(s: &[u32]) {\n  skip\n}\nfn main() {\n  cant f(&g[0..w + 1])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\ng: [u32; 4];\nfl: bool;\nfn f(s: &[u32]) {\n  skip\n}\nfn main() {\n  cant f(&g[0..fl])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\ng: [u32; 4];\nneg: i32;\nacc: u32;\nfn f(s: &[u32]) {\n  for i in 0..neg {\n    acc += 1\n  }\n}\nfn main() {\n  cant f(&g)\n}\n",
            None,
        ),
        (
            "edition \"2027\";\ng: [u32; 4];\nw: u64;\nacc: u32;\nfn f(s: &[u32]) {\n  for i in 0..w {\n    acc += 1\n  }\n}\nfn main() {\n  cant f(&g)\n}\n",
            None,
        ),
        (
            "edition \"2027\";\ng: [u32; 4];\nfl: bool;\nacc: u32;\nfn f(s: &[u32]) {\n  for i in 0..fl {\n    acc += 1\n  }\n}\nfn main() {\n  cant f(&g)\n}\n",
            None,
        ),
        (
            "edition \"2027\";\ng: [u32; 6];\nfn f(a: &mut [u32], b: &mut [u32]) {\n  a[0] += 1\n  b[0] += 1\n}\nfn main() {\n  cant f(&mut g[0..3], &mut g[2..5])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\ng: [u32; 4];\nacc: u32;\n#[budget(control <= 100)]\nfn f(s: &[u32]) {\n  for i in 0..len(s) {\n    acc += 1\n  }\n}\nfn main() {\n  cant f(&g)\n}\n",
            Some("R-NRG-003"),
        ),
    ];
    for (src, code) in both {
        check_refuse_both(src, *code);
    }

    let fail_closed: &[&str] = &[
        "edition \"2027\";\ng: [u32; 4];\nb: [u32; 4];\nfn f(s: &[u32]) {\n  skip\n}\nfn main() {\n  cant f(&g[b[0]..len(g)])\n}\n",
        "edition \"2027\";\ng: [u32; 4];\nu: u8;\nfn f(s: &[u32]) {\n  skip\n}\nfn main() {\n  cant f(&g[0..u])\n}\n",
    ];
    for src in fail_closed {
        let f = Temp::with("slice_bnd_fc.rc", src);
        let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(chk.code, Exit::Ok, "{src}\n{}", chk.err);
        assert_refused_cleanly(f.path(), src);
    }
}

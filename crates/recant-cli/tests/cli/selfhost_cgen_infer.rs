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

fn check_ok_runs(src: &str, stores: &[(&[u32], &[u32])]) -> Vec<(Option<i32>, String, String)> {
    let f = Temp::with("cgen_inf_ok.rc", src);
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
            let end = got.replace(['[', ']', ' '], "");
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
        results.push((code, got, part.clone()));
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

#[test]
fn stage1_infers_const_generic_array_lengths_with_mir_and_run_parity() {
    let spec_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/examples/scoped/slice_fns.rc");
    let slice_fns = std::fs::read_to_string(&spec_path).expect("read slice_fns.rc");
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
    assert_eq!(slice_runs[0].0, Some(0), "{:?}", slice_runs[0].1);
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
            .filter(|(code, _, _)| *code == Some(0))
            .count(),
        4
    );
    assert_ne!(slice_runs[4].0, Some(0));
    assert_eq!(slice_runs[4].1, "stop SAssert");
    assert_ne!(slice_runs[5].0, Some(0));
    assert_eq!(slice_runs[5].1, "stop SAssert");

    let dedup = "\
edition \"2027\";
const LEN = 4;
const TYP: u32 = 3;
type Word = u32;
struct Inner { sub: [Word; 3] }
struct Wrap { buf: [u32; 4], inner: Inner }
g: [u32; LEN];
gw: [Word; TYP];
secret gs: [u32; 4];
gs2: secret [u32; 4];
w: Wrap;
flag: u32;
acc: u32;
secret sacc: u32;
fn bump<const N: u32>(a: &mut [u32; N], out: &mut u32) {
  for i in 0..N {
    a[i] += 1
  }
  out += N
}
fn bump_sec<const N: u32>(a: &mut secret [u32; N], out: &mut secret u32) {
  for i in 0..N {
    a[i] += 1
  }
  out += N
}
fn mix<const N: u32, const M: u32>(a: &mut [u32; N], b: &[u32; M], out: &mut u32) {
  out += N * 10 + M
  a[0] += 1
}
fn subfn<const N: u32>(a: &mut [u32; N], out: &mut u32) {
  cant bump(a, out)
}
fn outer<const M: u32>(a: &mut [u32; M], out: &mut u32) {
  cant subfn(a, out)
}
fn main() {
  cant bump(&mut g, &mut acc)
  cant bump::<4>(&mut g, &mut acc)
  recant bump(&mut g, &mut acc)
  cant bump(&mut gw, &mut acc)
  cant bump_sec(&mut gs, &mut sacc)
  cant bump_sec(&mut gs2, &mut sacc)
  cant mix(&mut g, &gw, &mut acc)
  cant outer(&mut g, &mut acc)
  cant bump(&mut w.buf, &mut acc)
  cant bump(&mut w.inner.sub, &mut acc)
  if flag != 0 {
    local t: u32 = 1 {
      acc += t
    } delocal t = 1
  }
  cant bump(&mut g, &mut acc)
}
";
    let res = check_ok_runs(
        dedup,
        &[(&[0, 0, 0], &[1, 2, 3, 4, 5, 6, 7]), (&[1, 5, 9], &[2; 22])],
    );
    assert_eq!(
        res[0]
            .2
            .lines()
            .filter(|l| l.starts_with("static RC_UNUSED void rc_p")
                && l.ends_with("_f(uint32_t *restrict v);"))
            .count(),
        9,
        "expected 9 deduplicated procedures:\n{}",
        res[0].2
    );

    let single_dedup = "\
edition \"2027\";
g: [u32; 4];
acc: u32;
fn bump<const N: u32>(a: &mut [u32; N], out: &mut u32) {
  out += N
  a[0] += 1
}
fn main() {
  cant bump(&mut g, &mut acc)
  cant bump::<4>(&mut g, &mut acc)
  recant bump(&mut g, &mut acc)
}
";
    let single = check_ok_runs(single_dedup, &[(&[0], &[1, 2, 3, 4])]);
    assert_eq!(
        single[0]
            .2
            .lines()
            .filter(|l| l.starts_with("static RC_UNUSED void rc_p")
                && l.ends_with("_f(uint32_t *restrict v);"))
            .count(),
        1,
        "expected inferred and explicit bump::<4> to share one specialization:\n{}",
        single[0].2
    );

    let extra_ok = "\
edition \"2027\";
struct Wrap { buf: [u32; 4] }
g: [u32; 8];
g3: [u32; 3];
w: Wrap;
acc: u32;
fn bump<const N: u32>(a: &mut [u32; N], out: &mut u32) {
  out += N
  a[0] += 1
}
fn pass_arr(x: &mut [u32; 3], out: &mut u32) {
  cant bump(x, out)
}
fn pass_rec(p: &mut Wrap, out: &mut u32) {
  cant bump(&mut p.buf, out)
}
fn outer0<const M: u32>() {
  cant bump(&mut g, &mut acc)
}
fn main() {
  cant pass_arr(&mut g3, &mut acc)
  cant pass_rec(&mut w, &mut acc)
  cant outer0::<2>()
}
";
    check_ok_runs(extra_ok, &[(&[0], &[0; 15])]);

    let scalars = "\
edition \"2027\";
a: [bool; 2];
b: [u8; 3];
c: [u64; 5];
d: [i64; 6];
acc: u32;
fn fb<const N: u32>(x: &[bool; N], o: &mut u32) { o += N }
fn fu8<const N: u32>(x: &[u8; N], o: &mut u32) { o += N }
fn fu64<const N: u32>(x: &[u64; N], o: &mut u32) { o += N }
fn fi64<const N: u32>(x: &[i64; N], o: &mut u32) { o += N }
fn main() {
  cant fb(&a, &mut acc)
  cant fu8(&b, &mut acc)
  cant fu64(&c, &mut acc)
  cant fi64(&d, &mut acc)
}
";
    check_ok_runs(scalars, &[(&[0], &[0; 27])]);
}

#[test]
fn stage1_refuses_invalid_const_generic_inference_with_check_parity() {
    let both: &[&str] = &[
        "edition \"2027\";\ng4: [u32; 4];\ng8: [u32; 8];\nfn f<const N: u32>(a: &[u32; N], b: &[u32; N]) {\n  skip\n}\nfn main() {\n  cant f(&g4, &g8)\n}\n",
        "edition \"2027\";\nout: u32;\nfn add<const N: u32>(o: &mut u32) {\n  o += N\n}\nfn main() {\n  cant add(&mut out)\n}\n",
        "edition \"2027\";\nout: u32;\nfn add<const N: u32>(o: &mut u32) {\n  o += N\n}\nfn main() {\n  recant add(&mut out)\n}\n",
        "edition \"2027\";\ng: [u32; 4];\nfn f<const N: u32>(a: &[u32; N]) {\n  skip\n}\nfn caller(s: &[u32]) {\n  cant f(s)\n}\nfn main() {\n  cant caller(&g)\n}\n",
        "edition \"2027\";\ng: [u32; 4];\nfn f<const N: u32>(a: &[u32; N], b: &[u32; N]) {\n  skip\n}\nfn caller(s: &[u32]) {\n  cant f(s, &g)\n}\nfn main() {\n  cant caller(&g)\n}\n",
        "edition \"2027\";\ng: [u32; 8];\nfn f<const N: u32>(a: &[u32; N]) {\n  skip\n}\nfn main() {\n  cant f(&g[0..4])\n}\n",
        "edition \"2027\";\ng: [u32; 8];\nfn f<const N: u32>(a: &mut [u32; N]) {\n  skip\n}\nfn main() {\n  cant f(&mut g[0])\n}\n",
        "edition \"2027\";\ng: [u32; 4];\nfn f<const N: u32>(a: &[u32; N + 1]) {\n  skip\n}\nfn main() {\n  cant f(&g)\n}\n",
        "edition \"2027\";\ng: [u32; 4];\nfn rec<const N: u32>(a: &mut [u32; N]) {\n  cant rec(a)\n}\nfn main() {\n  cant rec(&mut g)\n}\n",
        "edition \"2027\";\nstruct W { buf: [u32; 4] }\nw: W;\ng8: [u32; 8];\nfn f<const N: u32>(a: &[u32; N], b: &[u32; N]) {\n  skip\n}\nfn main() {\n  cant f(&w.buf, &g8)\n}\n",
        "edition \"2027\";\nstruct W { buf: [u32; 4] }\nstruct V { buf: [u32; 5] }\nw: W;\nv: V;\nfn f<const N: u32>(a: &[u32; N], b: &[u32; N]) {\n  skip\n}\nfn main() {\n  cant f(&w.buf, &v.buf)\n}\n",
        "edition \"2027\";\nconst g: u32 = 4;\nfn f<const N: u32>(a: &[u32; N]) {\n  skip\n}\nfn main() {\n  cant f(&g)\n}\n",
        "edition \"2027\";\nstruct W { x: u32 }\nw: W;\nfn f<const N: u32>(a: &[u32; N]) {\n  skip\n}\nfn main() {\n  cant f(&w.x)\n}\n",
        "edition \"2027\";\nstruct I { x: u32 }\nstruct W { i: I }\nw: W;\nfn f<const N: u32>(a: &[u32; N]) {\n  skip\n}\nfn main() {\n  cant f(&w.i.x)\n}\n",
        "edition \"2027\";\nstruct W { x: u32 }\nw: W;\nfn f<const N: u32>(a: &[u32; N]) {\n  skip\n}\nfn main() {\n  cant f(&w.z)\n}\n",
        "edition \"2027\";\nstruct W { buf: [u32; 4] }\nw: W;\nfn f<const N: u32>(a: &[u32; N]) {\n  skip\n}\nfn main() {\n  cant f(&w)\n}\n",
        "edition \"2027\";\nstruct W { buf: [u32; 4] }\nw: W;\nfn f<const N: u32>(a: &[u32; N]) {\n  skip\n}\nfn main() {\n  cant f(&w.buf.z)\n}\n",
        "edition \"2027\";\nx: u32;\nfn f<const N: u32>(a: &[u32; N]) {\n  skip\n}\nfn main() {\n  cant f(&x.y)\n}\n",
        "edition \"2027\";\nstruct W { a: u32, b: [u32; 4] }\nw: W;\nfn f<const N: u32>(a: &[u32; N]) {\n  skip\n}\nfn main() {\n  cant f(&w.a)\n}\n",
        "edition \"2027\";\ng: [u32; 0];\nfn f<const N: u32>(a: &[u32; N]) {\n  skip\n}\nfn main() {\n  cant f(&g)\n}\n",
    ];
    for src in both {
        let f = Temp::with("cgen_inf_bad.rc", src);
        let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(chk.code, Exit::Diagnostics, "{src}\n{}", chk.err);
        assert_refused_cleanly(f.path(), src);
    }

    let fail_closed: &[&str] = &[
        "edition \"2027\";\nconst L = 2 + 2;\ng: [u32; L];\nfn f<const N: u32>(a: &[u32; N]) {\n  skip\n}\nfn main() {\n  cant f(&g)\n}\n",
        "edition \"2027\";\ng: [u32; 4];\nfn f<const N: u32>(a: &[u32; N]) {\n  skip\n}\nfn main() {\n  cant f::<_>(&g)\n}\n",
    ];
    for src in fail_closed {
        let f = Temp::with("cgen_inf_fc.rc", src);
        let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(chk.code, Exit::Ok, "{src}\n{}", chk.err);
        assert_refused_cleanly(f.path(), src);
    }
}

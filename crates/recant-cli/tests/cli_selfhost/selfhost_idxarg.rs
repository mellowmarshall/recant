use crate::cgen_helpers::{padded, width};
use crate::selfhost::{Main, run, stage1};
use crate::selfhost_emit::{emitted, exec, native};
use crate::support::{Temp, csv, recant};
use recant_ast::runs::Outcome;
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
    let rest = line
        .strip_prefix("#define RC_NVARS ((size_t)")
        .expect("RC_NVARS format")
        .strip_suffix(')')
        .expect("RC_NVARS end");
    rest.parse().expect("nvars usize")
}

fn check_accept(src: &str, stores: &[Vec<u32>]) {
    let f = Temp::with("idxarg_ok.rc", src);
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
    for ws in stores {
        let mut s = ws.clone();
        s.resize(w, 0);
        let c = csv(&s);
        let r = recant(&[
            "run",
            f.path().to_str().expect("path"),
            "--fuel",
            "4096",
            "--budget",
            "4096",
            "--store",
            c.as_str(),
        ]);
        let want_line = r.out.trim_end().to_owned();
        let (code, got_line) = exec(n.bin.path(), &["--store", &c]);
        if r.code == Exit::Ok && want_line.starts_with('[') {
            let parsed: Vec<u32> = want_line
                .trim_matches(|ch| ch == '[' || ch == ']')
                .split(',')
                .filter(|x| !x.trim().is_empty())
                .map(|x| x.trim().parse().expect("u32"))
                .collect();
            let want = padded(&Outcome::Ok(parsed.clone()), w).to_string();
            assert_eq!((code, got_line), (Some(0), want), "{src}\nstore={c}");
            let back_csv = csv(&parsed);
            let want_back = padded(&Outcome::Ok(s), w).to_string();
            assert_eq!(
                exec(n.bin.path(), &["--backward", "--store", &back_csv]),
                (Some(0), want_back),
                "{src}\nback={back_csv}"
            );
        } else {
            assert_eq!((code, got_line), (Some(3), want_line), "{src}\nstore={c}");
        }
    }
}

fn check_refuse_both(src: &str, code: Option<&str>) {
    let f = Temp::with("idxarg_bad.rc", src);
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
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_matches_mir_and_run_on_indexed_scalar_call_args() {
    let cases: &[(&str, &[Vec<u32>])] = &[
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\no: u32;\nfn bump(p: &mut u32, q: &u32) {\n  p += q + 3\n}\nfn main() {\n  cant bump(&mut a[i], &i)\n}\n",
            &[vec![0, 5], vec![3, 1], vec![4, 0]],
        ),
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\no: u32;\nfn read_add(p: &u32) {\n  o += p * 2\n}\nfn main() {\n  cant read_add(&a[i])\n  recant read_add(&a[i + 1])\n}\n",
            &[vec![0, 7], vec![2, 1], vec![3, 0]],
        ),
        (
            "array a[4]\ni\nx\nprocedure add(p, q)\n  p += q + 1\nprocedure main\n  call add(a[i], x)\n",
            &[vec![1, 5], vec![4, 0]],
        ),
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\no: u32;\nfn rd(p: &u32) {\n  o += p\n}\nfn main() {\n  cant rd(a[i])\n}\n",
            &[vec![2, 5], vec![4, 0]],
        ),
        (
            "edition \"2027\";\na: [u64; 3];\nc: [u64; 3];\nb: [i64; 3];\ni: u32;\nfn f(p: &mut u64, q: &u64, r: &mut i64) {\n  p += q + 1\n  r += 1 << 33\n}\nfn main() {\n  cant f(&mut a[i], &c[i], &mut b[i])\n}\n",
            &[vec![1], vec![2], vec![3]],
        ),
        (
            "edition \"2027\";\na: [u16; 4];\nb: [i8; 4];\nc: [bool; 4];\ni: u32;\nfn f(x: &mut u16, y: &mut i8, z: &mut bool) {\n  x += 7\n  y -= 3\n  z ^= 1\n}\nfn main() {\n  cant f(&mut a[i], &mut b[i], &mut c[i])\n}\n",
            &[vec![0], vec![3], vec![4]],
        ),
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\nj: u32;\no: u32;\nfn pair(x: &u32, y: &u32) {\n  o += x + y\n}\nfn main() {\n  cant pair(&a[i], &a[j])\n  cant pair(&a[i], &a[i])\n}\n",
            &[vec![1, 2, 0], vec![0, 3, 5]],
        ),
        (
            "edition \"2027\";\nbuf: [u32; 4];\ni: u32;\nfn leaf(p: &mut u32) {\n  p += 9\n}\nfn wrap(a: &mut [u32; 4]) {\n  cant leaf(&mut a[i])\n}\nfn main() {\n  cant wrap(&mut buf)\n}\n",
            &[vec![1], vec![3], vec![4]],
        ),
        (
            "edition \"2027\";\nbuf: [u32; 4];\ni: u32;\nfn leaf(p: &mut u32) {\n  p += 11\n}\nfn wrap(s: &mut [u32]) {\n  cant leaf(&mut s[i])\n}\nfn main() {\n  cant wrap(&mut buf[1..3])\n}\n",
            &[vec![0], vec![1], vec![2]],
        ),
        (
            "edition \"2027\";\nconst K: [u32; 3] = [0, 2, 1];\nbuf: [u32; 4];\nj: u32;\nfn leaf(p: &mut u32) {\n  p += 5\n}\nfn main() {\n  cant leaf(&mut buf[K[1]])\n  cant leaf(&mut buf[(j & 1) + 1])\n}\n",
            &[vec![0], vec![1]],
        ),
        (
            "edition \"2027\";\nconst fn idx() -> u32 { 2 }\nbuf: [u32; 4];\nb: u8;\nfn leaf(p: &mut u32) {\n  p += 4\n}\nfn main() {\n  cant leaf(&mut buf[idx()])\n  cant leaf(&mut buf[b as u32])\n}\n",
            &[vec![0], vec![3], vec![4]],
        ),
        (
            "edition \"2027\";\nbuf: [u32; 4];\no: u32;\nfn leaf(p: &mut u32) {\n  p += 3\n}\nfn main() {\n  with { o += 1 } do {\n    cant leaf(&mut buf[2])\n  }\n}\n",
            &[vec![5]],
        ),
        (
            "edition \"2027\";\nbuf: [u32; 4];\ni: u32;\nfn leaf(p: &mut u32) {\n  p += 1\n}\nfn main() {\n  with { i += 1 } do {\n    cant leaf(&mut buf[i])\n  }\n}\n",
            &[vec![1], vec![2], vec![3]],
        ),
        (
            "edition \"2027\";\nsecret s: [u32; 4];\ni: u32;\nfn bump(p: &mut secret u32) {\n  p += 1\n}\nfn main() {\n  cant bump(&mut s[i])\n}\n",
            &[vec![0], vec![2], vec![4]],
        ),
    ];
    for (src, stores) in cases {
        check_accept(src, stores);
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_aliasing_borrow_secret_type_budget_and_fail_closed_shapes() {
    let both: &[(&str, Option<&str>)] = &[
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\nfn f(p: &mut u32) {\n  p += a[0]\n}\nfn main() {\n  cant f(&mut a[i])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\nfn g(q: &mut u32) {\n  q += a[0]\n}\nfn f(p: &mut u32) {\n  cant g(p)\n}\nfn main() {\n  cant f(&mut a[i])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\nfn f(p: &mut u32) {\n  i += 1\n  p += 1\n}\nfn main() {\n  cant f(&mut a[i])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\nfn f(p: &mut u32, q: &mut u32) {\n  p += q\n}\nfn main() {\n  cant f(&mut a[i], &mut i)\n}\n",
            None,
        ),
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\nj: u32;\nfn f(p: &mut u32, q: &mut u32) {\n  p += q\n}\nfn main() {\n  cant f(&mut a[i], &mut a[j])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\nj: u32;\nfn f(p: &mut u32, q: &u32) {\n  p += q\n}\nfn main() {\n  cant f(&mut a[i], &a[j])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\nfn f(p: &mut u32, b: &mut [u32; 4]) {\n  p += b[0]\n}\nfn main() {\n  cant f(&mut a[i], &mut a)\n}\n",
            None,
        ),
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\nfn f(p: &mut u32, b: &[u32]) {\n  p += b[0]\n}\nfn main() {\n  cant f(&mut a[i], &a[0..2])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\nfn f(p: &mut u32) {\n  p += 1\n}\nfn main() {\n  cant f(&a[i])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\no: u32;\nfn f(p: &u32) {\n  o += p\n}\nfn main() {\n  cant f(&mut a[i])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\nbuf: [u32; 4];\ni: u32;\nfn leaf(p: &mut u32) {\n  p += 1\n}\nfn wrap(a: &[u32; 4]) {\n  cant leaf(&mut a[i])\n}\nfn main() {\n  cant wrap(&buf)\n}\n",
            None,
        ),
        (
            "edition \"2027\";\nbuf: [u32; 4];\ni: u32;\no: u32;\nfn leaf(p: &u32) {\n  o += p\n}\nfn wrap(a: &[u32; 4]) {\n  cant leaf(a[i])\n}\nfn main() {\n  cant wrap(&buf)\n}\n",
            None,
        ),
        (
            "edition \"2027\";\na: [u32; 4];\nsecret sk: u32;\nfn f(p: &mut u32) {\n  p += 1\n}\nfn main() {\n  cant f(&mut a[sk])\n}\n",
            Some("R-SEC-002"),
        ),
        (
            "edition \"2027\";\nsecret s: [u32; 4];\ni: u32;\nfn f(p: &mut u32) {\n  p += 1\n}\nfn main() {\n  cant f(&mut s[i])\n}\n",
            Some("R-SEC-004"),
        ),
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\nfn f(p: &mut secret u32) {\n  p += 1\n}\nfn main() {\n  cant f(&mut a[i])\n}\n",
            Some("R-SEC-004"),
        ),
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\nfn f(p: &mut u16) {\n  p += 1\n}\nfn main() {\n  cant f(&mut a[i])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\na: [u64; 4];\ni: u32;\nfn f(p: &mut u32) {\n  p += 1\n}\nfn main() {\n  cant f(&mut a[i])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\nfn f(p: &mut u64) {\n  p += 1\n}\nfn main() {\n  cant f(&mut a[i])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\na: [u32; 4];\nconst K: [u32; 2] = [1, 2];\ni: u32;\nfn f(p: &mut u32) {\n  p += 1\n}\nfn main() {\n  cant f(&mut K[i])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\na: [u32; 4];\ni: u32;\nfn f(p: &mut u32) {\n  p += 1\n}\nfn main() {\n  cant f(&mut a[a[0]])\n}\n",
            None,
        ),
        (
            "edition \"2027\";\nbuf: [u32; 4];\ni: u32;\nfn leaf(p: &mut u32) {\n  p += 1\n}\nfn main() {\n  with { buf[0] += 1 } do {\n    cant leaf(&mut buf[i])\n  }\n}\n",
            Some("R-WF-028"),
        ),
    ];
    for (src, code) in both {
        check_refuse_both(src, *code);
    }

    let fail_closed: &[&str] = &[
        "edition \"2027\";\na: [u32; 4];\nb: [u32; 4];\nfn f(p: &mut u32) {\n  p += 1\n}\nfn main() {\n  cant f(&mut a[b[0]])\n}\n",
        "edition \"2027\";\nstruct S { d: [u32; 4] }\nv: S;\nfn f(p: &mut u32) {\n  p += 1\n}\nfn main() {\n  cant f(&mut v.d[0])\n}\n",
        "edition \"2027\";\na: [u32; 4];\nfn f(p: &mut u32, q: &mut u32) {\n  p += q\n}\nfn main() {\n  cant f(&mut a[0], &mut a[1])\n}\n",
        "array a[4]\nk\nprocedure rec(x, p)\n  if x != 0 then\n    x -= 1;\n    call rec(x, a[0]);\n    x += 1\n  fi x != 0\nprocedure main\n  call rec(k, a[0])\n",
        "edition \"2027\";\na: [u32; 4];\ni: u32;\nfn f(p: &mut u32) {\n  p += 1\n}\n#[budget(time <= 100)]\nfn main() {\n  cant f(&mut a[i])\n}\n",
        "edition \"2027\";\na: [u32; 4];\ni: u32;\nfn f(p: &mut u32) {\n  p += 1\n}\nfn helper() {\n  cant f(&mut a[i])\n}\n#[budget(time <= 100)]\nfn main() {\n  cant helper()\n}\n",
    ];
    for src in fail_closed {
        let f = Temp::with("idxarg_fc.rc", src);
        assert_refused_cleanly(f.path(), src);
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_seeded_fuzz_indexed_scalar_calls() {
    let mut seed: u64 = 0x2266_2026_1219;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 33) as usize
    };
    let s1 = stage1(Main::Emit);
    for case in 0..80 {
        let ed27 = next() % 2 == 0;
        let ty = match next() % 4 {
            0 => "u32",
            1 => "u64",
            2 => "i16",
            _ => "bool",
        };
        let same_arr = next() % 3 == 0;
        let arg1_b = match next() % 3 {
            0 => "&mut ",
            1 => "&",
            _ => "",
        };
        let arg2_b = match next() % 3 {
            0 => "&mut ",
            1 => "&",
            _ => "",
        };
        let p1_b = if next() % 2 == 0 { "&mut " } else { "&" };
        let p2_b = if next() % 2 == 0 { "&mut " } else { "&" };
        let idx1 = match next() % 4 {
            0 => "i",
            1 => "i + 1",
            2 => "0",
            _ => "j & 3",
        };
        let idx2 = match next() % 4 {
            0 => "j",
            1 => "i",
            2 => "1",
            _ => "j",
        };
        let op = if next() % 2 == 0 { "cant" } else { "recant" };
        let arr2 = if same_arr { "a" } else { "b" };
        let pass_idx = next() % 5 == 0;
        let src = if ed27 {
            if pass_idx {
                format!(
                    "edition \"2027\";\na: [{ty}; 4];\ni: u32;\nj: u32;\no: u32;\nfn f(p: {p1_b}{ty}, q: {p2_b}u32) {{\n  o += q\n}}\nfn main() {{\n  {op} f({arg1_b}a[{idx1}], {arg2_b}i)\n}}\n"
                )
            } else {
                format!(
                    "edition \"2027\";\na: [{ty}; 4];\nb: [{ty}; 4];\ni: u32;\nj: u32;\no: u32;\nfn f(p: {p1_b}{ty}, q: {p2_b}{ty}) {{\n  o += 1\n}}\nfn main() {{\n  {op} f({arg1_b}a[{idx1}], {arg2_b}{arr2}[{idx2}])\n}}\n"
                )
            }
        } else {
            let eop = if next() % 2 == 0 { "call" } else { "uncall" };
            let ety = if next() % 2 == 0 { "u32" } else { "u64" };
            format!(
                "array {ety} a[4]\narray {ety} b[4]\ni\nj\no\nprocedure f({p1_b}{ety} p, {p2_b}{ety} q)\n  o += 1\nprocedure main\n  {eop} f({arg1_b}a[{idx1}], {arg2_b}{arr2}[{idx2}])\n"
            )
        };
        let f = Temp::with("idxarg_fz.rc", &src);
        let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
        let o = run(s1, f.path());
        if chk.code != Exit::Ok {
            assert_ne!(o.status.code(), Some(0), "wrong accept case {case}:\n{src}");
            assert!(
                String::from_utf8_lossy(&o.stdout).starts_with("refused "),
                "crash case {case}:\n{src}\nstderr={:?}",
                String::from_utf8_lossy(&o.stderr)
            );
        } else if o.status.code() == Some(0) {
            let part = String::from_utf8(o.stdout).expect("utf8");
            assert_eq!(
                c_nvars(&part),
                mir_nvars(f.path()),
                "nvars case {case}:\n{src}"
            );
            let n = native(&part);
            let w = width(&part);
            let mut st = vec![next() as u32 % 5, next() as u32 % 5];
            st.resize(w, 0);
            let c = csv(&st);
            let r = recant(&[
                "run",
                f.path().to_str().expect("path"),
                "--fuel",
                "1024",
                "--budget",
                "1024",
                "--store",
                c.as_str(),
            ]);
            let (code, got) = exec(n.bin.path(), &["--store", &c]);
            let want_line = r.out.trim_end().to_owned();
            if r.code == Exit::Ok && want_line.starts_with('[') {
                let parsed: Vec<u32> = want_line
                    .trim_matches(|ch| ch == '[' || ch == ']')
                    .split(',')
                    .filter(|x| !x.trim().is_empty())
                    .map(|x| x.trim().parse().expect("u32"))
                    .collect();
                assert_eq!(
                    (code, got),
                    (Some(0), padded(&Outcome::Ok(parsed.clone()), w).to_string()),
                    "fwd case {case}:\n{src}\nstore={c}"
                );
                let back_csv = csv(&parsed);
                assert_eq!(
                    exec(n.bin.path(), &["--backward", "--store", &back_csv]),
                    (Some(0), padded(&Outcome::Ok(st), w).to_string()),
                    "back case {case}:\n{src}\nback={back_csv}"
                );
            } else {
                assert_eq!(
                    (code, got),
                    (Some(3), want_line),
                    "stop case {case}:\n{src}"
                );
            }
        } else {
            assert!(
                String::from_utf8_lossy(&o.stdout).starts_with("refused "),
                "crash case {case}:\n{src}\nstderr={:?}",
                String::from_utf8_lossy(&o.stderr)
            );
        }
    }
}

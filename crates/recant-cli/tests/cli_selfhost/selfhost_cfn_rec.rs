use crate::selfhost_emit::{emitted, exec, native};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const E: &str = "edition \"2027\"\n";
const MAIN: &str = "out: u32\nfn main() {\n  out += 1\n}\n";

fn rust(path: &str, args: &[&str]) -> (bool, String) {
    let mut all = vec!["run", path];
    all.extend(args);
    all.extend(["--fuel", "1000000", "--budget", "1000000"]);
    let r = recant(&all);
    (r.code == Exit::Ok, r.out.trim_end().to_owned())
}

fn runs_match(src: &str) {
    let f = Temp::with("cfn-rec.rc", src);
    let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refuses {src}"));
    let n = native(&part);
    let path = f.path().to_str().expect("path");
    let args = ["--store", "0"];
    let want = rust(path, &args);
    assert!(want.1.starts_with('['), "{src}\n{want:?}");
    let (code, out) = exec(n.bin.path(), &args);
    assert_eq!((code == Some(0), out.clone()), want, "{src}\n{args:?}");
    let end = out.replace(['[', ']', ' '], "");
    let back = ["--backward", "--store", end.as_str()];
    let (code, got) = exec(n.bin.path(), &back);
    assert_eq!((code == Some(0), got), rust(path, &back), "{src}\n{end}");
}

fn refuse_both(cases: &[String]) {
    let mut bad = Vec::new();
    for src in cases {
        let f = Temp::with("cfn-rec-bad.rc", src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        let stage1 = emitted(f.path());
        if checked.code != Exit::Diagnostics || stage1.is_some() {
            bad.push(format!(
                "{src:?} check={:?} stage1_accepted={}",
                checked.code,
                stage1.is_some()
            ));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_runs_const_fn_records_and_tuples_like_recant_run() {
    let updates_and_copies = format!(
        "{E}struct P {{ x: i32, y: i32 }}\nstruct Q {{ p: P, z: u32 }}\nstruct Pair {{ a: P, b: P }}\nconst fn mk(a: i32, b: i32) -> P {{ P {{ x: a, y: b }} }}\nconst fn update_base(seed: P) -> P {{\n  let mut p = P {{ x: 4653, ..seed }}\n  p.x += 5\n  p.x -= 2\n  p.x *= 1\n  p.x &= 0xffff\n  p.x |= 4\n  p.x ^= 2\n  let mut q = Q {{ p: p, z: 3 }}\n  q.p.y ^= q.p.y & 1\n  P {{ y: q.p.y, ..q.p }}\n}}\nconst fn field_copy() -> u32 {{\n  let mut q = Pair {{ a: P {{ x: 915, y: 134 }}, b: P {{ x: 905, y: 141 }} }}\n  let tmp = q.a\n  q.a = q.b\n  q.b = P {{ x: q.a.x, y: tmp.y }}\n  q.a.x as u32 + q.b.y as u32\n}}\nconst fn shifts() -> u32 {{\n  let mut v = Q {{ p: P {{ x: 1, y: 2 }}, z: 17 }}\n  v.z /= 1\n  v.z %= 16\n  v.z <<= 3\n  v.z >>= 1\n  v.z rotl= 5\n  v.z rotr= 2\n  v.z\n}}\nconst BASE: P = mk(4484, -1944)\nconst R: P = update_base(BASE)\nconst assert BASE.x == 4484\nout: u32\nfn main() {{ out += R.x as u32 + R.y as u32 + field_copy() + shifts() }}\n"
    );
    let destructure_and_calls = format!(
        "{E}struct P {{ x: u32, y: u32 }}\nstruct K {{ p: P, t: (u8, i8) }}\nconst fn divpair(a: u32, b: u32) -> (u32, u32) {{ (a / b, a % b) }}\nconst fn addp(a: P, b: P) -> P {{ P {{ x: a.x + b.x, y: a.y + b.y }} }}\nconst fn take(t: (P, u32)) -> u32 {{\n  let (p, k) = t\n  p.x + p.y + k\n}}\nconst fn f() -> u32 {{\n  let (mut q, r): (u32, u32) = divpair(41, 7)\n  q += 1\n  let _ = r\n  let k = K {{ p: P {{ x: 10, y: 20 }}, t: (9, -3) }}\n  let K {{ p: mut copied, .. }} = k\n  copied.x += 5\n  let K {{ p: P {{ x, .. }}, t: (a, _) }} = k\n  let (u, (n, o)) = (q, (r, x))\n  let w = addp(P {{ x: 1, y: 2 }}, P {{ x: 3, y: 4 }})\n  let inner = P {{ x: 6, y: 1 }}\n  let v = take((P {{ x: inner.x, y: 2 }}, 3))\n  u + n + o + copied.x + (a as u32) + w.x + w.y + v\n}}\nconst R: u32 = f()\nconst assert R == 67\nout: u32\nfn main() {{ out += R }}\n"
    );
    let loops_and_scalars = format!(
        "{E}struct P {{ x: i16, y: u8 }}\nstruct Q {{ a: (P, i8), b: bool, c: u16 }}\nconst fn step(p: P, k: u32) -> (P, u32) {{\n  (P {{ x: p.x + 1, y: p.y + 2 }}, k + p.x as u32)\n}}\nconst fn f() -> u32 {{\n  let mut p = P {{ x: 1, y: 2 }}\n  let mut s: u32 = 0\n  for i in 0..5 {{\n    let (p2, s2) = step(p, s)\n    p = p2\n    s = s2\n  }}\n  let mut q = Q {{ a: (p, -7), b: true, c: 300 }}\n  q.c += 1\n  let Q {{ a: (P {{ x, y }}, w), b, c }} = q\n  let flag: u32 = if b {{ 1 }} else {{ 0 }}\n  s + (x as u32) + (y as u32) + (w as u32) + (c as u32) + flag\n}}\nconst R: u32 = f()\nout: u32\nfn main() {{ out += R }}\n"
    );
    for src in [
        &updates_and_copies,
        &destructure_and_calls,
        &loops_and_scalars,
    ] {
        runs_match(src);
    }
    let tuple_patterns = format!(
        "{E}struct P {{ x: u32, y: u32 }}\nconst fn g(t: (u32, u32)) -> u32 {{ let (c, d) = t; c * 10 + d }}\nconst fn p1() -> u32 {{ let (a, b) = ((1, 2), 3); g(a) + b * 1000 }}\nconst fn p2() -> u32 {{ let (b, a) = (3, (1, 2)); g(a) + b * 1000 }}\nconst fn p3() -> u32 {{ let (a, b) = ((1, 2), 3); let (c, d) = a; c * 100 + d * 10 + b }}\nconst fn p4() -> u32 {{ let (a, b) = ((1, 2), (3, 4)); g(a) * 100 + g(b) }}\nconst fn p5() -> u32 {{ let ((a, b), c) = (((1, 2), (3, 4)), (5, 6)); g(a) + g(b) * 100 + g(c) * 10000 }}\nconst fn p6() -> u32 {{ let (a, (b, c)) = (1, ((2, 3), 4)); a + g(b) * 10 + c * 1000 }}\nconst fn p7() -> u32 {{ let t = ((1, 2), 3); let (a, b) = t; g(a) + b * 100 }}\nconst fn p8() -> u32 {{ let (a, c, b) = ((1, 2), 7, P {{ x: 5, y: 6 }}); g(a) + c * 100 + b.x * 1000 + b.y * 10000 }}\nconst R1: u32 = p1()\nconst R2: u32 = p2()\nconst R3: u32 = p3()\nconst R4: u32 = p4()\nconst R5: u32 = p5()\nconst R6: u32 = p6()\nconst R7: u32 = p7()\nconst R8: u32 = p8()\nout: u32\nfn main() {{ out += R1 + R2 + R3 + R4 + R5 + R6 + R7 + R8 }}\n"
    );
    let known_arg_lets = format!(
        "{E}struct P {{ x: u32, y: u32 }}\nconst fn h(a: u32) -> u32 {{ let b = a + 1; b * 2 }}\nconst fn ht(a: u32) -> (u32, u32) {{ (a, a + 1) }}\nconst fn hr(a: u32) -> u32 {{ let p = P {{ x: a, y: 2 }}; let (u, v) = (p.x, p.y); u + v }}\nconst fn k1() -> u32 {{ let v = h(3); v }}\nconst fn k2() -> u32 {{ let v: u32 = h(3); v }}\nconst fn k3() -> u32 {{ let p = P {{ x: 1, y: 2 }}; let v = h(3); v + p.x }}\nconst fn k4() -> u32 {{ let t = ht(3); let v = h(7); let (a, b) = t; a + b + v }}\nconst fn k5() -> u32 {{ let p = P {{ x: 1, y: 2 }}; let mut s: u32 = 0; if p.x == 1 {{ let v = h(9); s += v }}; s }}\nconst fn k6() -> u32 {{ let mut s: u32 = 0; for i in 0..3 {{ let v = h(i); s += v }}; s }}\nconst fn k7() -> u32 {{ let v = hr(5); v }}\nconst K1: u32 = k1()\nconst K2: u32 = k2()\nconst K3: u32 = k3()\nconst K4: u32 = k4()\nconst K5: u32 = k5()\nconst K6: u32 = k6()\nconst K7: u32 = k7()\nout: u32\nfn main() {{ out += K1 + K2 + K3 + K4 + K5 + K6 + K7 }}\n"
    );
    for src in [&tuple_patterns, &known_arg_lets] {
        runs_match(src);
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_const_fn_record_and_tuple_errors_like_check() {
    let p_q = format!("{E}struct P {{ x: u32, y: u32 }}\nstruct Q {{ x: u32, y: u32 }}\n");
    let fn_ret_p =
        |body: &str| format!("{p_q}const fn f() -> P {{ {body} }}\nconst R: P = f()\n{MAIN}");
    let fn_u32 = |body: &str| {
        format!("{p_q}const fn f() -> u32 {{\n  {body}\n}}\nconst R: u32 = f()\n{MAIN}")
    };
    let cases = vec![
        fn_ret_p("P { x: 1, x: 2, y: 3 }"),
        fn_ret_p("P { x: 1 }"),
        fn_ret_p("P { x: 1, y: 2, z: 3 }"),
        fn_ret_p("P { x: 1, ..2 }"),
        fn_ret_p("Nope { x: 1 }"),
        fn_u32("let (a, a) = (1, 2)\n  1"),
        fn_u32("let (a, b, c) = (1, 2)\n  1"),
        fn_u32("let (a,) = (1, 2)\n  1"),
        fn_u32("let () = (1, 2)\n  1"),
        fn_u32("let mut _ = 1\n  1"),
        fn_u32("let P { x } = P { x: 1, y: 2 }\n  1"),
        fn_u32("let P { x, x: y } = P { x: 1, y: 2 }\n  1"),
        fn_u32("let P { x, z } = P { x: 1, y: 2 }\n  1"),
        fn_u32("let Q { x, y } = P { x: 1, y: 2 }\n  1"),
        fn_u32("let (a, b) = P { x: 1, y: 2 }\n  1"),
        fn_u32("let P { x, .. } = (1, 2)\n  1"),
        fn_u32("let p = P { x: 1, y: 2 }\n  p.x += 1\n  p.x"),
        fn_u32("let p = P { x: 1, y: 2 }\n  p = P { x: 2, y: 3 }\n  p.x"),
        fn_u32("let p = P { x: 1, y: 2 }\n  p + p"),
        fn_u32("let t = (1, 2)\n  t + 1"),
        fn_u32("let mut p = P { x: 1, y: 2 }\n  p = 1\n  p.x"),
        fn_u32("let mut p = P { x: 1, y: 2 }\n  p.x = (1, 2)\n  p.x"),
        fn_u32("let mut p = P { x: 1, y: 2 }\n  p.z = 1\n  p.x"),
        fn_u32("let p = P { x: 1, y: 2 }\n  p.x.y"),
        fn_u32("let p = P { x: true, y: 2 }\n  p.y"),
        format!("{E}struct P {{ x: u32, y: u32 }}\nconst R: P = 1\n{MAIN}"),
        format!(
            "{E}struct P {{ x: u32, y: u32 }}\nconst fn f() -> P {{ P {{ x: 1, y: 2 }} }}\nconst R: u32 = f()\n{MAIN}"
        ),
        format!("{E}const fn f() -> (u32, u32) {{ (1, 2, 3) }}\nconst R: (u32, u32) = f()\n{MAIN}"),
    ];
    refuse_both(&cases);
    let unsupported = vec![
        format!(
            "{E}struct W {{ x: u64, y: u32 }}\nconst fn f() -> u32 {{ let w = W {{ x: 1, y: 2 }}; w.y }}\nconst R: u32 = f()\n{MAIN}"
        ),
        format!(
            "{E}struct W {{ x: i64, y: u32 }}\nconst fn f() -> u32 {{ let w = W {{ x: 1, y: 2 }}; w.y }}\nconst R: u32 = f()\n{MAIN}"
        ),
        format!(
            "{E}struct A {{ a: [u32; 2], y: u32 }}\nconst fn f() -> u32 {{ let a = A {{ a: [1, 2], y: 3 }}; a.y }}\nconst R: u32 = f()\n{MAIN}"
        ),
        format!("{E}struct T {{ p: (u32, u32) }}\nt: T\nfn main() {{ }}\n"),
        format!(
            "{E}struct P {{ x: u32, y: u32 }}\nconst fn f() -> P {{ P {{ x: 1, y: 2 }} }}\nconst R = f()\n{MAIN}"
        ),
        format!(
            "{E}struct P {{ x: u32, y: u32 }}\nconst fn f() -> u32 {{ P {{ x: 6, y: 1 }}.x }}\nconst R: u32 = f()\n{MAIN}"
        ),
    ];
    for src in &unsupported {
        let f = Temp::with("cfn-rec-limit.rc", src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
        assert!(emitted(f.path()).is_none(), "expected fail-closed: {src}");
    }
}

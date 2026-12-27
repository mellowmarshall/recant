use crate::cgen::{padded, width};
use crate::selfhost_emit::{emitted, exec, native};
use crate::support::{Temp, csv, recant};
use recant_ast::runs::Outcome;
use recant_cli::exit::Exit;

fn check_accept(src: &str, stores: &[Vec<u32>]) {
    let f = Temp::with("sec_ok.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{src}\n{}", chk.err);
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refused:\n{src}"));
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

fn check_refuse(src: &str, code: Option<&str>) {
    let f = Temp::with("sec_bad.rc", src);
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
    assert_eq!(emitted(f.path()), None, "stage 1 accepted:\n{src}");
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_matches_recant_run_on_secret_and_declassify_forms() {
    for (src, store) in [
        (
            "secret s\np\nprocedure main\n  s += 7;\n  p ^= declassify(s)\n",
            vec![5, 0],
        ),
        (
            "secret bool b\nbool q\nprocedure main\n  b ^= 1;\n  q ^= declassify(b)\n",
            vec![0, 0],
        ),
        (
            "secret i8 a\ni8 b\nprocedure main\n  a += 3;\n  b ^= declassify(a)\n",
            vec![254, 0],
        ),
        (
            "secret u8 a\nu8 b\nprocedure main\n  a += 3;\n  b ^= declassify(a)\n",
            vec![250, 0],
        ),
        (
            "secret i16 a\ni16 b\nprocedure main\n  a += 3;\n  b ^= declassify(a)\n",
            vec![65534, 0],
        ),
        (
            "secret u16 a\nu16 b\nprocedure main\n  a += 3;\n  b ^= declassify(a)\n",
            vec![65530, 0],
        ),
        (
            "secret i32 a\ni32 b\nprocedure main\n  a += 3;\n  b ^= declassify(a)\n",
            vec![9, 0],
        ),
        (
            "secret u64 s\nu64 p\nprocedure main\n  s += 5;\n  p += declassify(s) + 1\n",
            vec![0xffff_fffe, 2, 0, 0],
        ),
        (
            "secret i64 s\ni64 p\nprocedure main\n  s += 5;\n  p ^= declassify(s)\n",
            vec![11, 0xffff_ffff, 0, 0],
        ),
        (
            "secret bool b\nu32 p\nprocedure main\n  if declassify(b) then p += 9 fi declassify(b)\n",
            vec![1, 0],
        ),
        (
            "edition \"2027\"\nsecret b: bool\np: u32\nfn main() {\n  if declassify(b) { p += 9 } fi declassify(b)\n}\n",
            vec![1, 0],
        ),
        (
            "secret u32 s\nu32 p\narray u32 a[4]\nprocedure main\n  p rotl= declassify(s) & 7;\n  p ^= a[declassify(s) & 3]\n",
            vec![2, 19, 10, 20, 30, 40],
        ),
        (
            "secret u32 s\nsecret array u32 k[4]\nprocedure main\n  s ^= k[1];\n  s <=> k[2]\n",
            vec![3, 10, 20, 30, 40],
        ),
        (
            "secret array u32 k[4]\nprocedure main\n  local secret u32 t = 0 do\n    t ^= k[1];\n    t <=> k[3]\n  delocal t = 0\n",
            vec![0, 10, 20, 30, 40],
        ),
        (
            "secret u32 s\nsecret array u32 k[4]\nprocedure f(secret u32 x, secret array u32 a[])\n  x ^= a[1]\nprocedure main\n  call f(s, k)\n",
            vec![5, 11, 22, 33, 44],
        ),
        (
            "secret u32 s\narray u32 a[4]\nprocedure main\n  s ^= a[1]\n",
            vec![5, 1, 2, 3, 4],
        ),
        ("secret s\nprocedure main\n  s ^= m[0]\n", vec![5, 9]),
        (
            "secret u32 s\nprocedure f(&secret u32 x)\n  skip\nprocedure main\n  call f(s)\n",
            vec![5],
        ),
        (
            "secret u32 s\nsecret u32 t\nu32 p\nprocedure main\n  s ^= t << (p & 7)\n",
            vec![9, 3, 2],
        ),
        (
            "secret a0\nsecret a1\nsecret b0\nsecret b1\nsecret u\nsecret v\nprocedure main\n  u ^= umulhi64.lo(a0, a1, b0, b1);\n  v ^= smulhi64.hi(a0, a1, b0, b1)\n",
            vec![5, 3, 7, 1, 0, 0],
        ),
        (
            "struct A { secret u32 k, u32 p }\nstruct B { struct A a, u32 q }\nstruct B b\nu32 o\nprocedure main\n  o ^= b.q + b.a.p;\n  b.a.k += o;\n  o ^= declassify(b.a.k)\n",
            vec![7, 3, 4, 0],
        ),
        (
            "struct S { secret array u32 k[2] }\nstruct S st\nprocedure f(secret struct S x)\n  x.k[0] += 1\nprocedure g(struct S x)\n  x.k[1] += 2\nprocedure main\n  call f(st);\n  call g(st)\n",
            vec![10, 20],
        ),
        (
            "struct S { u32 a, u32 b }\nsecret struct S st\nu32 o\nprocedure main\n  o ^= declassify(st.a ^ st.b)\n",
            vec![0x1234, 0x5678, 0],
        ),
        (
            "struct S { secret u32 k, u32 p }\nstruct S st\nprocedure f(struct S x)\n  x.p += 1;\n  x.k += 2\nprocedure main\n  call f(st)\n",
            vec![5, 6],
        ),
        (
            "secret u32 s\nu32 p\nprocedure f(secret u32 x, u32 y)\n  requires x < 100\n  ensures y == old(y) + declassify(x)\n  y += declassify(x)\nprocedure main\n  call f(s, p)\n",
            vec![13, 4],
        ),
        (
            "edition \"2027\"\nsecret s: u32\np: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  p ^= declassify(s)\n}\n",
            vec![42, 0],
        ),
        (
            "edition \"2027\"\nkeys: secret [u32; 4]\nfn f(x: &mut secret [u32; 4]) {\n  x[0] += 1\n}\nfn g(secret x: &mut [u32]) {\n  x[1] += 2\n}\nfn main() {\n  cant f(&mut keys)\n  cant g(&mut keys)\n}\n",
            vec![1, 2, 3, 4],
        ),
        (
            "edition \"2027\"\ns: secret u32\np: u32\nfn f(x: &secret u32) {}\nfn main() {\n  cant f(&s)\n  local secret t: secret u32 = 0 {\n    t ^= s\n    p ^= declassify(t)\n    t ^= s\n  } delocal t = 0\n  with {\n    let secret u: secret u32 = s\n  } do {\n    p ^= declassify(u)\n  }\n}\n",
            vec![9, 0],
        ),
        (
            "edition \"2027\"\na: [u32; 4]\nb: [u32; 4]\nhi: u32\no: u32\nfn f(x: &[u32], y: &[u32], out: &mut u32) {\n  out ^= len(x) + len(y)\n}\nfn main() {\n  cant f(&a[0..hi], &b[0..hi], &mut o)\n}\n",
            vec![2, 0, 1, 2, 3, 4, 5, 6, 7, 8],
        ),
        (
            "edition \"2027\"\nsecret a: [u32; 4]\nfn main() {\n  a[0] <=> a[1]\n}\n",
            vec![11, 22, 33, 44],
        ),
        (
            "edition \"2027\"\nsecret a: u64\nsecret b: u64\nfn main() {\n  a ^= b << 3\n}\n",
            vec![1, 0, 2, 0],
        ),
    ] {
        check_accept(src, &[store]);
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_all_rsec_codes_and_placement_errors() {
    for (src, code) in [
        (
            "secret u32 s\nu32 p\nprocedure main\n  if s then p += 1 fi s\n",
            Some("R-SEC-001"),
        ),
        (
            "secret u32 s\nu32 p\nprocedure main\n  from s == 0 do skip loop p += 1 until s == 0\n",
            Some("R-SEC-001"),
        ),
        (
            "secret u32 s\nprocedure main\n  assert s == 0\n",
            Some("R-SEC-001"),
        ),
        (
            "edition \"2027\"\nsecret n: u32\np: u32\nfn main() {\n  for i in 0..n { p += 1 }\n}\n",
            Some("R-SEC-001"),
        ),
        (
            "secret u32 s\nsecret u32 t\nprocedure main\n  s += t / 3\n",
            Some("R-SEC-001"),
        ),
        (
            "secret u32 s\nsecret u32 t\nprocedure main\n  s += t % 3\n",
            Some("R-SEC-001"),
        ),
        (
            "secret u32 s\nsecret u32 t\nprocedure main\n  s += t /$ 3\n",
            Some("R-SEC-001"),
        ),
        (
            "secret u32 s\nsecret u32 t\nprocedure main\n  s += t %$ 3\n",
            Some("R-SEC-001"),
        ),
        (
            "secret u32 a0\nsecret u32 a1\nsecret u32 b0\nsecret u32 b1\nsecret u32 q\nprocedure main\n  q ^= udiv64.lo(a0, a1, b0, b1)\n",
            Some("R-SEC-001"),
        ),
        (
            "secret u32 a0\nsecret u32 a1\nsecret u32 b0\nsecret u32 b1\nsecret u32 q\nprocedure main\n  q ^= srem64.hi(a0, a1, b0, b1)\n",
            Some("R-SEC-001"),
        ),
        (
            "edition \"2027\"\nconst K: [u32; 4] = [1, 2, 3, 4]\nsecret s: u32\nsecret t: u32\nfn main() {\n  t ^= K[s & 3]\n}\n",
            Some("R-SEC-001"),
        ),
        (
            "secret u32 s\narray u32 a[4]\nsecret u32 t\nprocedure main\n  t ^= a[s & 3]\n",
            Some("R-SEC-002"),
        ),
        (
            "struct S { array u32 a[4] }\nstruct S st\nsecret u32 s\nsecret u32 t\nprocedure main\n  t ^= st.a[s & 3]\n",
            Some("R-SEC-002"),
        ),
        (
            "secret u32 s\nsecret u32 t\nprocedure main\n  t ^= m[s & 3]\n",
            Some("R-SEC-002"),
        ),
        (
            "edition \"2027\"\nsecret s: u32\na: [u32; 4]\nfn f(x: &[u32]) { x[0] += 1 }\nfn main() {\n  cant f(&a[s..4])\n}\n",
            Some("R-SEC-002"),
        ),
        (
            "edition \"2027\"\nsecret s: u32\na: [u32; 4]\nb: [u32; 4]\no: u32\nfn f(x: &[u32], y: &[u32], out: &mut u32) {\n  out ^= len(x) + len(y)\n}\nfn main() {\n  cant f(&a[0..2], &b[0..s], &mut o)\n}\n",
            Some("R-SEC-002"),
        ),
        (
            "secret u32 s\nprocedure main\n  burn s\n",
            Some("R-SEC-003"),
        ),
        (
            "secret u32 s\nsecret u32 t\nprocedure main\n  t rotl= s & 7\n",
            Some("R-SEC-003"),
        ),
        (
            "secret u32 s\nsecret u32 t\nprocedure main\n  t rotr= s & 7\n",
            Some("R-SEC-003"),
        ),
        (
            "secret u32 s\nsecret u32 t\nprocedure main\n  t ^= 1 << (s & 7)\n",
            Some("R-SEC-003"),
        ),
        (
            "secret u32 s\nsecret u32 t\nprocedure main\n  t ^= 8 >> (s & 3)\n",
            Some("R-SEC-003"),
        ),
        (
            "secret u32 s\nsecret u32 t\nprocedure main\n  t ^= 8 >>$ (s & 3)\n",
            Some("R-SEC-003"),
        ),
        (
            "secret u64 s\nsecret u64 t\nprocedure main\n  t ^= 1 << (s & 7)\n",
            Some("R-SEC-003"),
        ),
        (
            "secret u32 s\nu32 p\nprocedure main\n  p += s\n",
            Some("R-SEC-004"),
        ),
        (
            "secret u32 s\nu32 p\nprocedure main\n  p <=> s\n",
            Some("R-SEC-004"),
        ),
        (
            "secret u32 s\nu32 p\nprocedure main\n  s <=> p\n",
            Some("R-SEC-004"),
        ),
        (
            "secret array u32 k[4]\nu32 p\nprocedure main\n  p ^= k[0]\n",
            Some("R-SEC-004"),
        ),
        (
            "secret u32 s\nprocedure main\n  s <=> m[0]\n",
            Some("R-SEC-004"),
        ),
        (
            "array u32 a[4]\nsecret u32 s\nprocedure main\n  s <=> a[1]\n",
            Some("R-SEC-004"),
        ),
        (
            "secret u32 s\nprocedure main\n  out_commit s\n",
            Some("R-SEC-004"),
        ),
        (
            "secret u32 s\nprocedure main\n  local u32 t = s do skip delocal t = s\n",
            Some("R-SEC-004"),
        ),
        (
            "secret u32 s\nprocedure main\n  local u32 t = 0 do skip delocal t = s\n",
            Some("R-SEC-004"),
        ),
        (
            "secret u32 s\nprocedure main\n  with\n    let u32 t = s\n  do\n    skip\n  end\n",
            Some("R-SEC-004"),
        ),
        (
            "struct S { secret u32 k, u32 p }\nstruct S st\nprocedure main\n  st.p += st.k\n",
            Some("R-SEC-004"),
        ),
        (
            "edition \"2027\"\nsecret a: [u32; 4]\nb: [u32; 4]\nfn main() {\n  a[0] <=> b[0]\n}\n",
            Some("R-SEC-004"),
        ),
        (
            "u32 p\nprocedure f(secret u32 x)\n  x += 1\nprocedure main\n  call f(p)\n",
            Some("R-SEC-004"),
        ),
        (
            "secret u32 s\nprocedure f(u32 x)\n  x += 1\nprocedure main\n  call f(s)\n",
            Some("R-SEC-004"),
        ),
        (
            "secret array u32 a[4]\nprocedure f(array u32 x[4])\n  x[0] += 1\nprocedure main\n  call f(a)\n",
            Some("R-SEC-004"),
        ),
        (
            "array u32 a[4]\nprocedure f(secret array u32 x[4])\n  x[0] += 1\nprocedure main\n  call f(a)\n",
            Some("R-SEC-004"),
        ),
        (
            "secret u64 s\nprocedure f(u64 x)\n  x += 1\nprocedure main\n  call f(s)\n",
            Some("R-SEC-004"),
        ),
        (
            "struct A { u32 k }\nsecret struct A s\nprocedure f(struct A x)\n  x.k += 1\nprocedure main\n  call f(s)\n",
            Some("R-SEC-004"),
        ),
        (
            "struct S { array u32 k[2] }\nstruct S st\nprocedure f(secret struct S x)\n  x.k[0] += 1\nprocedure main\n  call f(st)\n",
            Some("R-SEC-004"),
        ),
        ("const K = declassify(1)\nprocedure main\n  skip\n", None),
        (
            "edition \"2027\"\nconst fn f(x: u32) -> u32 { declassify(x) }\nconst K: u32 = f(1)\nfn main() {}\n",
            None,
        ),
        ("secret const K = 1\nprocedure main\n  skip\n", None),
        ("secret procedure main\n  skip\n", None),
        ("secret struct S { u32 a }\nprocedure main\n  skip\n", None),
        ("secret secret u32 s\nprocedure main\n  skip\n", None),
        (
            "procedure f(secret secret u32 s)\n  skip\nprocedure main\n  skip\n",
            None,
        ),
        (
            "u32 p\nprocedure main\n  with\n    let t: secret u32 = 0\n  do\n    p += declassify(t)\n  end\n",
            None,
        ),
        (
            "edition \"2027\"\nkeys: secret [u32; 4]\nfn f(x: &secret [u32]) {}\nfn main() {\n  cant f(&keys)\n}\n",
            None,
        ),
        (
            "edition \"2027\"\nsecret s: secret u32\nfn main() {}\n",
            None,
        ),
        (
            "edition \"2027\"\ns: secret secret u32\nfn main() {}\n",
            Some("R-SYN-001"),
        ),
        (
            "edition \"2027\"\nk: secret secret [u32; 2]\nfn main() {}\n",
            Some("R-SYN-001"),
        ),
        (
            "edition \"2027\"\nstruct S { a: secret secret u32 }\nfn main() {}\n",
            Some("R-SYN-001"),
        ),
        (
            "edition \"2027\"\nfn f(x: &secret secret u32) {}\nfn main() {}\n",
            Some("R-SYN-001"),
        ),
        (
            "edition \"2027\"\nfn f(x: &mut secret secret [u32]) {}\nfn main() {}\n",
            Some("R-SYN-001"),
        ),
        (
            "edition \"2027\"\nstruct S { secret a: secret u32 }\nfn main() {}\n",
            None,
        ),
        (
            "edition \"2027\"\nfn f(secret x: &secret u32) {}\nfn main() {}\n",
            None,
        ),
        (
            "edition \"2027\"\nsecret s: u32\np: u32\nfn main() {\n  if declassify(s) { p += 1 } fi declassify(s)\n}\n",
            Some("R-WF-027"),
        ),
    ] {
        check_refuse(src, code);
    }
    let d81 = format!(
        "secret u32 s\nu32 p\nprocedure main\n  p ^= {}s{}\n",
        "declassify(".repeat(81),
        ")".repeat(81)
    );
    let d82 = format!(
        "secret u32 s\nu32 p\nprocedure main\n  p ^= {}s{}\n",
        "declassify(".repeat(82),
        ")".repeat(82)
    );
    check_accept(&d81, &[vec![7, 0]]);
    check_refuse(&d82, None);
    let d81m = format!(
        "edition \"2027\"\nsecret s: u32\np: u32\nfn main() {{\n  p ^= {}s{}\n}}\n",
        "declassify(".repeat(81),
        ")".repeat(81)
    );
    let d82m = format!(
        "edition \"2027\"\nsecret s: u32\np: u32\nfn main() {{\n  p ^= {}s{}\n}}\n",
        "declassify(".repeat(82),
        ")".repeat(82)
    );
    check_accept(&d81m, &[vec![7, 0]]);
    check_refuse(&d82m, None);
}

include!("selfhost_secret_fuzz.rs");

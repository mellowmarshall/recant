use crate::selfhost::{Main, run, stage1};
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::{first_diagnostic, marked, refused_at};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const NESTED: &str = "const N = 2
struct H { id, array tag[N], u8 c }
struct F { x, struct H h, array p[N + 1], done }
a
array g[2]
struct F f
b
struct H f__x

procedure q(struct H hh, y)
  hh.tag[1] ^= y;
  hh.id += 1;
  y ^= hh.tag[0]

procedure r(struct F fr, z)
  call q(fr.h, z);
  fr.done += fr.h.id;
  fr.x <=> fr.p[2];
  fr.h.c += 3

procedure main
  f.h.tag[0] ^= 5;
  call r(f, a);
  f.x += f.h.id + a;
  b <=> f.done;
  f.p[2] += f.x;
  uncall q(f__x, b);
  a ^= f__x.tag[1]
";

const TYPED: &str = "struct P { i16 a, i16 b }
struct Q { struct P p, bool on, u32 n, array u8 ms[2] }
struct Q q
struct P r
i16 k
u8 e

procedure add(i16 x, i16 y)
  x += y

procedure step(struct Q s, struct P t)
  call add(s.p.a, t.b);
  if s.on then
    s.n += 1
  else
    s.ms[1] += 7
  fi s.on;
  t.a <=> s.p.b;
  e ^= s.ms[0]

procedure main
  for i = 0 to 2 do
    call step(q, r);
    q.on ^= q.p.a <$ 0
  rof;
  local i16 lm = q.p.a do
    k += lm - r.b
  delocal lm = q.p.a;
  uncall add(r.a, k)
";

const ONLY_ARRAYS: &str = "struct A { array u16 x[3] }
struct B { struct A a, struct A b }
struct B v
u16 w

procedure flip(struct A s, struct A t, i)
  w ^= s.x[i];
  w <=> t.x[i];
  w ^= s.x[i]

procedure main
  for i = 0 to 2 do
    call flip(v.a, v.b, i)
  rof;
  v.b.x[1] += 9
";

fn vars(file: &std::path::Path) -> Vec<String> {
    let mir = recant(&["mir".as_ref(), file.as_os_str()]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    let first = mir.out.lines().next().expect("a vars line");
    first
        .split_whitespace()
        .skip(1)
        .map(str::to_owned)
        .collect()
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_c_matches_recant_run_on_records_forward_and_backward() {
    for (src, memory, locals) in [
        (NESTED, 9, &[][..]),
        (TYPED, 2, &["i", "lm"][..]),
        (ONLY_ARRAYS, 6, &["i"][..]),
    ] {
        let file = Temp::with("records.rc", src);
        let part = emitted(file.path()).expect("stage 1 accepts the program");
        let names = vars(file.path());
        assert!(
            part.contains(&format!("#define RC_NVARS ((size_t){})", names.len())),
            "{part}"
        );
        let n = native(&part);
        let words: Vec<String> = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                if name.starts_with('_') || locals.contains(&name.as_str()) {
                    "0".to_owned()
                } else {
                    (i * 7 + 3).to_string()
                }
            })
            .chain((0..memory).map(|i| (i * 5 + 1).to_string()))
            .collect();
        for store in [String::new(), words.join(",")] {
            let mut args = vec!["--fuel", "100000", "--budget", "100000"];
            if !store.is_empty() {
                args.extend(["--store", &store]);
            }
            let mut all = vec!["run", file.path().to_str().expect("path")];
            all.extend(&args);
            let want = recant(&all);
            let got = exec(n.bin.path(), &args[4..]);
            assert_eq!(got.1, want.out.trim_end(), "{src}\n{store}");
            assert_eq!(got.0 == Some(0), want.code == Exit::Ok, "{store}: {want:?}");
            if want.code != Exit::Ok || store.is_empty() {
                continue;
            }
            let end = got.1.trim_matches(['[', ']']).replace(", ", ",");
            let back = exec(n.bin.path(), &["--backward", "--store", &end]);
            let rust = recant(&[
                "run",
                file.path().to_str().expect("path"),
                "--backward",
                "--store",
                &end,
                "--fuel",
                "100000",
                "--budget",
                "100000",
            ]);
            assert_eq!(back.1, rust.out.trim_end(), "{src}");
            assert_eq!(back, (Some(0), format!("[{}]", words.join(", "))));
        }
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_record_programs_where_the_rust_compiler_does() {
    let g = "struct H { u, array t[2] }\nstruct S { a, struct H h, u8 b }\nstruct T { a, struct H h, u8 b }\nstruct S v\nstruct T w\nx\nu8 c\narray g[2]\n";
    let main = format!("{g}procedure main\n");
    let calls = format!(
        "{g}procedure ps(struct S s)\n  s.a += 1\nprocedure ph(struct H s)\n  s.u += 1\nprocedure px(y)\n  y += 1\nprocedure p2(struct S s, struct H h)\n  s.a += h.u\nprocedure p3(struct H h, y)\n  y += h.u\nprocedure pg(struct S s)\n  s.a += v.a\nprocedure pa(struct H s)\n  s.u ^= v.h.t[0]\nprocedure main\n"
    );
    let cases: Vec<String> = vec![
        "struct S { a, @a }\nprocedure main\n  skip\n".into(),
        "x\nstruct @x { a }\nprocedure main\n  skip\n".into(),
        "struct S { a }\nstruct @S { b }\nprocedure main\n  skip\n".into(),
        "struct S { a }\nconst @S = 1\nprocedure main\n  skip\n".into(),
        "struct S { a }\n@S\nprocedure main\n  skip\n".into(),
        "struct S { a }\nstruct S @S\nprocedure main\n  skip\n".into(),
        "struct S { a }\nstruct S v\nstruct S @v\nprocedure main\n  skip\n".into(),
        "struct S { a }\nprocedure @S\n  skip\nprocedure main\n  skip\n".into(),
        "struct S { struct @T t }\nprocedure main\n  skip\n".into(),
        "struct S { struct @S t }\nprocedure main\n  skip\n".into(),
        "struct @T v\nstruct T { a }\nprocedure main\n  skip\n".into(),
        "struct S { a }\nstruct @T v\nprocedure main\n  skip\n".into(),
        "struct S { array a[@0] }\nprocedure main\n  skip\n".into(),
        "struct S { array a[@1 - 1] }\nprocedure main\n  skip\n".into(),
        "array a[@0]\nprocedure main\n  skip\n".into(),
        "array a[@(2 - 2)]\nprocedure main\n  skip\n".into(),
        "x\n@struct S { a, }\nprocedure main\n  skip\n".into(),
        "x\n@struct S { }\nprocedure main\n  skip\n".into(),
        "x\n@struct S 1\nprocedure main\n  skip\n".into(),
        "x\n@struct S { a b }\nprocedure main\n  skip\n".into(),
        "x\n@struct S { array a[1 +] }\nprocedure main\n  skip\n".into(),
        "x\n@array a[1\nprocedure main\n  skip\n".into(),
        "struct S { a }\nprocedure p@(struct 1 s)\n  skip\nprocedure main\n  skip\n".into(),
        format!("{main}  v.@zz += 1\n"),
        format!("{main}  v.h.@zz += 1\n"),
        format!("{main}  @v += 1\n"),
        format!("{main}  @v.h += 1\n"),
        format!("{main}  @x.a += 1\n"),
        format!("{main}  @g.a += 1\n"),
        format!("{main}  x += @v\n"),
        format!("{main}  x += @v.h.t\n"),
        format!("{main}  x += @g\n"),
        format!("{main}  @v.a[0] += 1\n"),
        format!("{main}  @v.h.u.q += 1\n"),
        format!("{main}  @v.h.t.q += 1\n"),
        format!("{main}  @S.a += 1\n"),
        format!("{main}  x += @S\n"),
        format!("{main}  x += @q.a\n"),
        format!("{main}  c += 300 + v.@zz\n"),
        format!("{main}  @c += 300;\n  x += v.zz\n"),
        format!("{main}  x += v.@zz;\n  c += 300\n"),
        format!("{main}  x ^= (@c + 300 == 1) && v.zz\n"),
        format!("{main}  x ^= (@c + 300 == 1) && g\n"),
        format!("{main}  burn @v\n"),
        format!("{main}  burn v.@zz\n"),
        format!("{main}  out_commit @v.h\n"),
        format!("{main}  in_exch @v.b\n"),
        format!("{main}  @v.a <=> c\n"),
        format!("{main}  x <=> v.@zz\n"),
        format!("{main}  v.b <=> @w\n"),
        format!("{main}  v.a += @v.a\n"),
        format!("{main}  v.a += v.h.u + @v.a\n"),
        format!("{main}  @v.b += 256\n"),
        format!("{main}  v.h.t[@c + 300] += 1\n"),
        format!("{main}  @v.h.t[0] ^= c\n"),
        format!("{main}  @c ^= v.h.t[1]\n"),
        format!("{main}  x ^= v.h.@zz[1]\n"),
        format!("{main}  x += @v.h.t[1]\n"),
        format!("{main}  local @v = 0 do skip delocal v = 0\n"),
        format!("{main}  for @v = 0 to 1 do skip rof\n"),
        format!("{main}  for i = 0 to v@.a do skip rof\n"),
        format!("const K = @v.a\n{main}  skip\n"),
        format!("{main}  call v@.a\n"),
        format!("{main}  x += v.a.@\n"),
        format!("{main}  v.@1 += 1\n"),
        format!("{calls}  call ps(@w)\n"),
        format!("{calls}  call ps(@x)\n"),
        format!("{calls}  call ps(@g)\n"),
        format!("{calls}  call px(@g)\n"),
        format!("{calls}  call px(@v)\n"),
        format!("{calls}  call px(@v.h.t)\n"),
        format!("{calls}  call ps(@v.h)\n"),
        format!("{calls}  call p2(v, @v.h)\n"),
        format!("{calls}  call p3(v.h, @v.h.u)\n"),
        format!("{calls}  call pg(@v)\n"),
        format!("{calls}  call pa(@v.h)\n"),
        format!("{calls}  call pg(@w)\n"),
        format!("{calls}  call ps(v.@zz)\n"),
        format!("{calls}  call ps(@S)\n"),
        format!("{calls}  @call ps(v, x)\n"),
        format!("{calls}  call px(@v.a.b)\n"),
        format!("{calls}  call px(@x.a)\n"),
        format!("{calls}  call p3(v.h, @w.h.t)\n"),
        format!("{calls}  call px(@v.b)\n"),
        format!("{calls}  call px(@c)\n"),
        format!("{g}procedure p(struct @Z z)\n  skip\nprocedure main\n  skip\n"),
        format!("{g}procedure p(struct S @v)\n  skip\nprocedure main\n  skip\n"),
        format!("{g}procedure p(struct S s, @s)\n  skip\nprocedure main\n  skip\n"),
        format!("{g}procedure p(struct S s)\n  s.@zz += 1\nprocedure main\n  skip\n"),
        format!("{g}procedure p(struct S s)\n  @s += 1\nprocedure main\n  skip\n"),
        format!("{g}procedure p(struct S s)\n  @s.b += 256\nprocedure main\n  skip\n"),
        format!("{g}procedure p(struct S s)\n  s.a += @s.a\nprocedure main\n  skip\n"),
        format!(
            "{g}procedure q(struct H h, y)\n  y += h.u\nprocedure p(struct S s)\n  call q(s.h, @s.h.u)\nprocedure main\n  call p(v)\n"
        ),
        format!(
            "{g}procedure q(struct S s, struct S t)\n  s.a += t.a\nprocedure main\n  call q(v, @v)\n"
        ),
        format!(
            "{g}procedure q(struct S s)\n  s.a += 1\nprocedure p(struct S s)\n  call q(@s.h)\nprocedure main\n  call p(v)\n"
        ),
        format!("{g}procedure p(struct S s)\n  skip\nprocedure main\n  call p(v);\n  x += @g\n"),
        format!("{g}procedure main@(struct S s)\n  skip\n"),
        "x\n@array b[v.a]\nprocedure main\n  skip\n".into(),
    ];
    for case in &cases {
        let (src, at) = marked(case);
        assert_eq!(first_diagnostic(&src), Some(at), "{src}");
        assert_eq!(refused_at(&src), Some(at), "{src}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_the_record_neighbours_the_rust_compiler_accepts() {
    let g = "struct H { u, array t[2] }\nstruct S { a, struct H h, u8 b }\nstruct T { a, struct H h, u8 b }\nstruct S v\nstruct T w\nx\nu8 c\narray g[2]\n";
    let calls = format!(
        "{g}procedure ps(struct S s)\n  s.a += 1\nprocedure ph(struct H s)\n  s.u += 1\nprocedure px(y)\n  y += 1\nprocedure p2(struct S s, struct H h)\n  s.a += h.u\nprocedure p3(struct H h, y)\n  y += h.u\nprocedure main\n"
    );
    for src in [
        format!("{g}procedure main\n  v.a += w.a;\n  v.h.u <=> w.h.u;\n  c ^= v.b\n"),
        format!("{g}procedure main\n  x ^= v.h.t[1];\n  x <=> w.h.t[0];\n  v.h.t[c] += x\n"),
        format!("{g}procedure main\n  if v.a == 0 then w.a += 1 fi v.a == 0;\n  burn v.a;\n  in_exch v.h.u;\n  out_commit w.b\n"),
        format!("{g}procedure main\n  local t = v.a + w.a do x += t delocal t = v.a + w.a\n"),
        format!("{calls}  call ps(v);\n  uncall ph(w.h);\n  call px(v.h.u)\n"),
        format!("{calls}  call p2(v, w.h);\n  call p3(v.h, v.a);\n  call p3(w.h, v.h.u)\n"),
        format!("{g}procedure q(struct H h, y)\n  y += h.u\nprocedure p(struct S s)\n  call q(s.h, s.a);\n  s.h.t[1] += s.a\nprocedure main\n  call p(v)\n"),
        "struct S { a } x\nprocedure main\n  x += 1\n".into(),
        "struct S { a }\nstruct S v\nprocedure v\n  skip\nprocedure main\n  v.a += 1\n".into(),
        "struct S { a }\nstruct S v\nstruct S v__a\nprocedure main\n  v__a.a += v.a\n".into(),
        "const K = 3\nstruct S { array a[K * 2], b }\nstruct S v\nprocedure main\n  v.a[5] += v.b\n".into(),
        "struct S { a, b }\nstruct S v\nprocedure main\n  v . a += v . b\n".into(),
    ] {
        let f = Temp::with("accepted.rc", &src);
        assert_eq!(
            recant(&["check".as_ref(), f.path().as_os_str()]).code,
            Exit::Ok,
            "{src}"
        );
        assert!(emitted(f.path()).is_some(), "{src}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_prints_records_that_read_back_to_the_same_rmir() {
    let file = Temp::with("records.rc", NESTED);
    let o = run(stage1(Main::Print), file.path());
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    let text = String::from_utf8(o.stdout).expect("utf-8");
    assert!(
        text.starts_with(
            "const N = 2\nstruct H { id, array tag[N], u8 c }\nstruct F { x, struct H h, array p[(N + 1)], done }\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("procedure q(struct H hh, y)\n  hh.tag[1] ^= y;\n"),
        "{text}"
    );
    let out = Temp::with("printed.rc", &text);
    let again = run(stage1(Main::Print), out.path());
    assert_eq!(String::from_utf8_lossy(&again.stdout), text);
    let (a, b) = (
        recant(&["mir".as_ref(), file.path().as_os_str()]),
        recant(&["mir".as_ref(), out.path().as_os_str()]),
    );
    assert_eq!((a.code, &a.out), (Exit::Ok, &b.out), "{a:?} {b:?}");
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_runs_ed27_len_on_record_array_fields_like_recant_run() {
    let src = "edition \"2027\"
struct Inner {
  b: [bool; 5],
  i8a: [i8; 2],
  u16a: [u16; 3],
  i16a: [i16; 4],
}
struct Mid {
  inner: Inner,
  u8a: [u8; 6],
  w: [u64; 3],
  sw: [i64; 2],
}
struct Outer {
  mid: Mid,
  d: [u32; 4],
  si: [i32; 5],
}
v: Outer
struct Extra {
  vals: [u32; len(v.d)],
}
ext: Extra
const N = len(v.d)
const M: u32 = len(v.mid.w)
const K: u32 = len(v.mid.inner.b)
const fn f() -> u32 {
  len(v.mid.inner.i16a) + len(v.mid.sw) + len(v.si)
}
const F: u32 = f()
const R: [u32; len(v.d)] = [2; len(v.d)]
buf: [u32; len(v.d)]
out: u32
out2: u32
fn helper(p: &Outer, acc: &mut u32) {
  acc += len(p.d) + len(p.mid.u8a) * 10
  acc += len(p.mid.w) * 100 + len(p.mid.sw) * 1000
  for i in 0..len(p.mid.inner.u16a) {
    acc += 1
  }
}
fn main() {
  out += N + M * 10 + K * 100 + F * 1000
  out2 += len(v.mid.inner.i8a) + len(v.mid.inner.u16a) * 10 + R[3] * 100 + len(ext.vals)
  assert out >= 0
  for i in 0..len(v.mid.w) {
    buf[i] += 1
  }
  with { let k: u32 = len(v.si) } do {
    out2 += k * 1000
  }
  cant helper(&v, &mut out)
}
";
    let f = Temp::with("rec-len.rc", src);
    let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
    let part = emitted(f.path()).expect("stage 1 accepts ed27 len() on record array fields");
    let n = native(&part);
    let path = f.path().to_str().expect("path");
    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    let nvars = mir.out.lines().next().expect("vars").split(' ').count() - 1;
    let msize_at = part.find("RC_MSIZE ((size_t)").expect("memory size") + 18;
    let cells: usize = part[msize_at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .expect("cells");
    for seed in [0u32, 3, 7] {
        let mut store: Vec<String> = (0..nvars).map(|_| "0".to_owned()).collect();
        store.extend((0..cells).map(|i| ((i as u32 + seed) % 2).to_string()));
        let store = store.join(",");
        let want = recant(&[
            "run", path, "--store", &store, "--fuel", "100000", "--budget", "100000",
        ]);
        assert_eq!(want.code, Exit::Ok, "{store}: {want:?}");
        let want_out = want.out.trim_end().to_owned();
        let got = exec(n.bin.path(), &["--store", &store]);
        assert_eq!(got, (Some(0), want_out.clone()), "{store}");
        let end = want_out.replace("] m [", ",").replace(['[', ']', ' '], "");
        let back_want = recant(&[
            "run",
            path,
            "--backward",
            "--store",
            &end,
            "--fuel",
            "100000",
            "--budget",
            "100000",
        ]);
        assert_eq!(back_want.code, Exit::Ok, "{end}: {back_want:?}");
        let back_got = exec(n.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(
            back_got,
            (Some(0), back_want.out.trim_end().to_owned()),
            "{end}"
        );
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_invalid_record_len_forms_and_keeps_unsupported_fail_closed() {
    let head = "edition \"2027\"\nstruct Inner { d: [u32; 4], x: u32 }\nstruct Outer { inner: Inner, a: [u64; 3] }\nv: Outer\nout: u32\n";
    let refused = [
        format!("{head}fn main() {{\n  out += @len(v.inner.x)\n}}\n"),
        format!("{head}fn main() {{\n  out += @len(v)\n}}\n"),
        format!("{head}fn main() {{\n  out += @len(v.missing)\n}}\n"),
        format!("{head}fn main() {{\n  out += len(@v.inner.d[0])\n}}\n"),
        format!("{head}const fn bad() -> u32 {{\n  @len(v.inner.x)\n}}\nfn main() {{\n  skip\n}}\n"),
        format!("{head}const fn bad() -> u32 {{\n  @len(v.missing)\n}}\nfn main() {{\n  skip\n}}\n"),
        format!("{head}const N = @len(v.inner.x)\nfn main() {{\n  skip\n}}\n"),
        "edition \"2027\"\nstruct S { d: [u32; 4] }\nconst N = @len(v.d)\nv: S\nfn main() {\n  skip\n}\n".to_owned(),
    ];
    for case in &refused {
        let (src, at) = marked(case);
        assert_eq!(first_diagnostic(&src), Some(at), "check: {src}");
        assert_eq!(refused_at(&src), Some(at), "stage 1: {src}");
    }
    let shadowed =
        format!("{head}const fn bad(v: u32) -> u32 {{\n  len(v.a)\n}}\nfn main() {{\n  skip\n}}\n");
    assert!(first_diagnostic(&shadowed).is_some(), "check: {shadowed}");
    assert!(refused_at(&shadowed).is_some(), "stage 1: {shadowed}");
    let fail_closed = [
        "struct S { array d[4] }\nstruct S v\nx\nprocedure main\n  x += len(v.d)\n".to_owned(),
        format!("{head}const R: Inner = Inner {{ d: [1, 2, 3, 4], x: 0 }}\nfn main() {{\n  out += len(R.d)\n}}\n"),
        format!("{head}fn main()\n  requires out < len(v.a)\n{{\n  skip\n}}\n"),
        "edition \"2027\"\nstruct Cell { x: u32 }\narr: [Cell; 2]\nout: u32\nfn main() {\n  out += len(arr[0].x)\n}\n".to_owned(),
    ];
    for src in &fail_closed {
        let f = Temp::with("rec-len-closed.rc", src);
        assert!(
            emitted(f.path()).is_none(),
            "stage 1 must not accept: {src}"
        );
    }
    let before = "edition \"2027\"\nstruct S { d: [u32; 4] }\nconst fn f() -> u32 { len(v.d) }\nv: S\nfn main() {\n  skip\n}\n";
    let f = Temp::with("rec-len-before.rc", before);
    assert_eq!(
        recant(&["check".as_ref(), f.path().as_os_str()]).code,
        Exit::Ok
    );
    assert!(emitted(f.path()).is_some(), "{before}");
}

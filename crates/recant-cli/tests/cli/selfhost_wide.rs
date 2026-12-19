use crate::selfhost::{Main, run, stage1};
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::{first_diagnostic, marked, refused_at};
use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::path::Path;

const CARRY: &str = "x
u64 a
u64 b
i64 s
i64 t
u64 c

procedure main
  a += 0xFFFFFFFF;
  a += 1;
  b -= 1;
  b += a * 0x1_0000_0001;
  c ^= (a + b) * (b - 0x123456789);
  s -= 0x7FFFFFFFFFFFFFFF;
  t += -s * 3;
  x += (a < b) + 2 * (s <$ t) + 4 * (s >=$ -1) + 8 * (c == 0xFFFFFFFFFFFFFFFF) + 16 * (-1 == b) + 32 * (a != (0x80000000 * 2));
  c += ~a & (b | 0x8000_0000_0000_0000)
";

const SHIFTS: &str = "k
u64 a
u64 l
u64 r
i64 s
i64 q
u64 w

procedure main
  l ^= a << k;
  r ^= a >> k;
  q ^= s >>$ k;
  w ^= (a << 0) ^ (a << 1) ^ (a << 31) ^ (a << 32) ^ (a << 33) ^ (a << 63) ^ (a << 64) ^ (a << 65);
  w += (a >> 31) + (a >> 32) + (a >> 33) + (a >> 63) + (a >> 64) + (a >> 0x1_0000_0000);
  q += (s >>$ 31) + (s >>$ 32) + (s >>$ 63) + (s >>$ 64) + (s >>$ 100);
  w -= a << (a & 127)
";

const ROTATIONS: &str = "k
u64 a
i64 s
u64 b

procedure main
  a rotl= k;
  b rotr= k;
  a rotl= 0;
  a rotl= 1;
  a rotl= 31;
  a rotl= 32;
  a rotl= 33;
  a rotl= 63;
  a rotl= 64;
  a rotl= 65;
  b rotr= 33;
  s rotl= 40;
  s rotr= k + 7
";

const ARRAYS: &str = "const N = 3
u64 w
i64 s
u64 v
n
array u64 a[N]
array i64 c[2]

procedure add(u64 d, u64 e)
  d += e;
  e rotl= 7

procedure neg(i64 f)
  f ^= -1;
  f += 1

procedure main
  call add(w, v);
  call neg(s);
  for i = 0 to N - 1 do
    a[i] += w << (i * 20);
    a[i] rotl= i + 30;
    v ^= a[i]
  rof;
  c[1] -= s * 5;
  s <=> c[0];
  local u64 t = v + 1 do
    w += t
  delocal t = v + 1;
  if w < 0x1000 then
    n += 1
  else
    n += 2
  fi n == 1;
  uncall add(v, w)
";

const RECORDS: &str = "struct P { u64 lo, i64 hi, n }
struct P p
u64 g
x

procedure bump(struct P r, u64 e)
  r.lo += e;
  r.hi -= 1

procedure main
  with
    let u64 t = g * 3 + 1;
    let mm: i64 = -2
  do
    p.lo ^= t;
    p.hi += mm;
    x += (t == 1) + (mm <$ 0)
  end;
  call bump(p, g);
  g <=> p.lo;
  uncall bump(p, g)
";

const COUNTS: [u32; 10] = [0, 1, 31, 32, 33, 63, 64, 65, 127, u32::MAX];

fn vars(file: &Path) -> Vec<String> {
    let mir = recant(&["mir".as_ref(), file.as_os_str()]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    let first = mir.out.lines().next().expect("a vars line");
    first
        .split_whitespace()
        .skip(1)
        .map(str::to_owned)
        .collect()
}

fn rust_run(file: &Path, args: &[&str]) -> Ran {
    let mut all = vec!["run", file.to_str().expect("path")];
    all.extend(args);
    all.extend(["--fuel", "100000", "--budget", "100000"]);
    recant(&all)
}

#[test]
fn stage1_lays_out_64_bit_words_as_the_rust_compiler_does() {
    for (src, names) in [
        (
            CARRY,
            &[
                "x", "a__lo", "a__hi", "b__lo", "b__hi", "s__lo", "s__hi", "t__lo", "t__hi",
                "c__lo", "c__hi",
            ][..],
        ),
        (
            ARRAYS,
            &[
                "w__lo",
                "w__hi",
                "s__lo",
                "s__hi",
                "v__lo",
                "v__hi",
                "n",
                "i",
                "$arr_lo",
                "$arr_hi",
                "$arr_lo_1",
                "$arr_hi_1",
                "$arr_lo_2",
                "$arr_hi_2",
                "t__lo",
                "t__hi",
            ][..],
        ),
        (
            RECORDS,
            &[
                "p__lo__lo",
                "p__lo__hi",
                "p__hi__lo",
                "p__hi__hi",
                "p__n",
                "g__lo",
                "g__hi",
                "x",
                "t__lo",
                "t__hi",
                "mm__lo",
                "mm__hi",
            ][..],
        ),
    ] {
        let file = Temp::with("wide.rc", src);
        assert_eq!(vars(file.path()), names);
        let part = emitted(file.path()).expect("stage 1 accepts the program");
        assert!(
            part.contains(&format!("#define RC_NVARS ((size_t){})", names.len())),
            "{part}"
        );
    }
    let file = Temp::with("wide.rc", ARRAYS);
    let part = emitted(file.path()).expect("stage 1 accepts the program");
    assert!(part.contains("#define RC_MSIZE ((size_t)10)"), "{part}");
}

#[test]
fn stage1_c_matches_recant_run_on_64_bit_words_forward_and_backward() {
    let mut runs = 0;
    for (src, globals, memory) in [
        (CARRY, 11, 0),
        (SHIFTS, 13, 0),
        (ROTATIONS, 7, 0),
        (ARRAYS, 7, 10),
        (RECORDS, 8, 0),
    ] {
        let file = Temp::with("wide.rc", src);
        let part = emitted(file.path()).expect("stage 1 accepts the program");
        let n = native(&part);
        let total = vars(file.path()).len();
        for (round, count) in COUNTS.iter().enumerate() {
            let seed = (round as u32).wrapping_mul(0x9E37_79B9).wrapping_add(7);
            let words: Vec<String> = (0..total)
                .map(|i| match (i, i < globals) {
                    (0, true) => count.to_string(),
                    (_, true) => seed
                        .wrapping_mul(i as u32 * 2 + 1)
                        .rotate_left(i as u32)
                        .to_string(),
                    _ => "0".to_owned(),
                })
                .chain((0..memory).map(|i| (seed ^ (i as u32 * 0x1000_0001)).to_string()))
                .collect();
            let store = words.join(",");
            let want = rust_run(file.path(), &["--store", &store]);
            let got = exec(n.bin.path(), &["--store", &store]);
            assert_eq!(got.1, want.out.trim_end(), "{src}\n{store}");
            assert_eq!(got.0 == Some(0), want.code == Exit::Ok, "{store}: {want:?}");
            if want.code != Exit::Ok {
                continue;
            }
            runs += 1;
            let end = got.1.trim_matches(['[', ']']).replace(" m [", ",");
            let end = end.replace(']', "").replace(", ", ",");
            let back = exec(n.bin.path(), &["--backward", "--store", &end]);
            let rust = rust_run(file.path(), &["--backward", "--store", &end]);
            assert_eq!(back.1, rust.out.trim_end(), "{src}");
            assert_eq!(back.0, Some(0), "{src}");
            let start = back.1.trim_matches(['[', ']']).replace(" m [", ",");
            assert_eq!(start.replace(']', "").replace(", ", ","), store, "{src}");
        }
    }
    assert!(runs >= 30, "only {runs} runs ended without a stop");
}

#[test]
fn stage1_refuses_64_bit_programs_where_the_rust_compiler_does() {
    let g = "x\nu8 b\nbool f\nu64 w\nu64 v\ni64 s\ni64 r\narray u64 a[3]\narray i64 c[3]\n";
    let m = format!("{g}procedure main\n");
    let rec = format!("struct T {{ u64 f, e }}\nstruct T rv\n{m}");
    let p =
        format!("{g}procedure p(u64 d)\n  d += 1\nprocedure q(d, e)\n  d += e\nprocedure main\n");
    let long = vec!["v"; 20].join(" * ");
    let fold = "u64 x\nu64 y\nu64 w\nu64 v\nu64 g\nprocedure main\n  x ^= (@(((v & (y << 33)) >> 7) + (((w >> 4294967295) + (y << 1)) * (((0 - 1) >> (v + 0x8000000000000000)) | (w << ((1 == 31) + 0x80000000))))) - ((((0xFFFFFFFFFFFFFFFF | 0x1_0000_0000) >> 255) >> ((w == v) + 3)) | ~(g)))\n";
    let cases = [
        format!("{m}  @w += x\n"),
        format!("{m}  x += @w\n"),
        format!("{m}  x += @(w) + 1\n"),
        format!("{m}  w += @v / 2\n"),
        format!("{m}  w += @!v\n"),
        format!("{m}  w += @-v\n"),
        format!("{m}  w += (@-v)\n"),
        format!("{m}  x += @w <$ v\n"),
        format!("{m}  x += @s < r\n"),
        format!("{m}  x += @s >= r\n"),
        format!("{m}  w += @v >>$ 1\n"),
        format!("{m}  s += @r >> 1\n"),
        format!("{m}  s += @1 >> 1\n"),
        format!("{m}  w += @v << s\n"),
        format!("{m}  @w rotl= s\n"),
        format!("{m}  @w rotl= v == 1\n"),
        format!("{m}  w += (@v + x)\n"),
        format!("{m}  w += @v + 1 + x\n"),
        format!("{m}  @w += 1 / 2\n"),
        format!("{m}  x ^= @w && v\n"),
        format!("{m}  x ^= @s || r\n"),
        format!("{m}  x ^= ((@b + x) * (b + x)) == w\n"),
        format!("{m}  if @w then skip fi w == 0\n"),
        format!("{m}  assert @w\n"),
        format!("{m}  a[@w] += 1\n"),
        format!("{m}  @x ^= a[1]\n"),
        format!("{m}  @w ^= c[0]\n"),
        format!("{m}  @w <=> s\n"),
        format!("{m}  @a[1] += x\n"),
        format!("{m}  @c[1] += v\n"),
        format!("{m}  in_exch @w\n"),
        format!("{m}  @out_commit w\n"),
        format!("{m}  local t = @w do skip delocal t = w\n"),
        format!("{m}  local u8 t = @w do skip delocal t = 0\n"),
        format!("{m}  @local u64 t = x do skip delocal t = x\n"),
        format!("{m}  @local u64 t = 1 do skip delocal t = x\n"),
        format!("{m}  w += v << @w\n"),
        format!("{m}  w += @w * 2\n"),
        format!("{m}  w += @{long}\n"),
        format!("{m}  b += 300;\n  w += @v / 2\n"),
        format!("{m}  b += 300;\n  @out_commit w\n"),
        format!("{m}  b += 300;\n  w += @w + 1\n"),
        format!("{m}  @b += 300;\n  in_exch w\n"),
        format!("{m}  x += @0x100000000\n"),
        format!("{m}  x += @1 << 0x100000000\n"),
        format!("{m}  w += @99999999999999999999\n"),
        format!("{m}  for i = @0x100000000 to 3 do skip rof\n"),
        format!("{m}  with @let u64 t = x do skip end\n"),
        format!("{m}  with @let t: u64 = x do skip end\n"),
        format!("{m}  with let t = @w do skip end\n"),
        format!("{m}  with let t: u64 = 5; let u64 q = @t / 2 do skip end\n"),
        format!("{rec}  @rv.f += x\n"),
        format!("{rec}  rv.e += @rv.f\n"),
        format!("{p}  @call p(x)\n"),
        format!("{p}  @call q(w, x)\n"),
        format!("{p}  call p(@s)\n"),
        format!("{p}  call q(@w)\n"),
        "u64 @w\nw__lo\nprocedure main\n  w += 1\n".into(),
        "w__hi\nu64 @w\nprocedure main\n  w += 1\n".into(),
        "struct T { u64 a }\nstruct T @v\nv__a__lo\nprocedure main\n  v.a += 1\n".into(),
        "x\nu64 @w\nprocedure p(w__hi)\n  w__hi += 1\nprocedure main\n  call p(x);\n  w += 0xFFFFFFFF00000001\n".into(),
        "x\nu64 @w\nprocedure p(w__lo)\n  w__lo += 1\nprocedure main\n  call p(x)\n".into(),
        "u64 @d\nu64 e\nprocedure p(u64 d__lo)\n  d__lo += 1\nprocedure main\n  call p(e)\n".into(),
        "struct T { u64 a }\nstruct T @v\nx\nprocedure p(v__a__lo)\n  v__a__lo += 1\nprocedure main\n  call p(x)\n".into(),
        "x\nu64 @w\nprocedure p(w__hi)\n  w__hi += 1\nprocedure main\n  skip\n".into(),
        fold.into(),
        fold.replacen("(@(", "((@", 1)
            .replace("(1 == 31)", "(y == 31)"),
    ];
    for case in &cases {
        let (src, at) = marked(case);
        assert_eq!(first_diagnostic(&src), Some(at), "{src}");
        assert_eq!(refused_at(&src), Some(at), "{src}");
    }
}

#[test]
fn stage1_accepts_the_64_bit_neighbours_the_rust_compiler_accepts() {
    let g = "x\nu8 b\nbool f\nu64 w\nu64 v\ni64 s\ni64 r\narray u64 a[3]\narray i64 c[3]\n";
    for body in [
        "w += -1;\n  w += ~0;\n  s += -3 >>$ 1;\n  w += 1 << 63",
        "x += -1 == w;\n  x += (0x80000000 * 2) == v;\n  x += 0x100000000 == w",
        "w rotl= 64;\n  w rotr= x;\n  s rotl= v;\n  w += v << 64;\n  w += v >> w2",
        "w += 0xFFFF_FFFF_FFFF_FFFF;\n  w -= 18446744073709551615;\n  s -= -0x7FFFFFFFFFFFFFFF",
        "x += (w == 0) && (v == 0);\n  f ^= w > v;\n  f ^= s <=$ r",
        "w ^= a[x];\n  v <=> a[1];\n  a[2] -= w * v;\n  c[0] rotl= 70;\n  s ^= c[1]",
        "local u64 t = v do w += t delocal t = v;\n  local i64 u = -5 do s += u delocal u = -5",
        "with let u64 t = v + 1; let q: i64 = r do w ^= t; s += q end",
        "if w < 5 then x += 1 fi w < 5;\n  from v == 0 do v += 1 until v == 3",
        "burn w;\n  w <=> v;\n  s <=> r",
    ] {
        let src = format!("{g}u64 w2\nprocedure main\n  {body}\n");
        let f = Temp::with("accepted.rc", &src);
        assert_eq!(
            recant(&["check".as_ref(), f.path().as_os_str()]).code,
            Exit::Ok,
            "{src}"
        );
        assert!(emitted(f.path()).is_some(), "{src}");
    }
    for src in [
        format!("{g}procedure p(u64 d, i64 e)\n  d += 1;\n  e -= 1\nprocedure main\n  call p(w, s);\n  uncall p(v, r)\n"),
        format!("{g}procedure p(u64 d)\n  d += 1\nprocedure q(u64 e)\n  call p(e)\nprocedure main\n  call q(w)\n"),
        "struct T { u64 a, b, i64 c }\nstruct T v\nu64 g\nprocedure p(struct T r, u64 e)\n  r.a += e;\n  r.c -= 1\nprocedure main\n  call p(v, g);\n  call p(v, v.a)\n".into(),
    ] {
        let f = Temp::with("accepted.rc", &src);
        let check = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(
            check.code == Exit::Ok,
            emitted(f.path()).is_some(),
            "{src}\n{check:?}"
        );
    }
}

#[test]
fn stage1_compiles_64_bit_record_array_fields_with_mir_and_run_parity() {
    let ed26_mixed = "struct T { u32 tag, u64 a, array u64 d[4], array u32 e[2], array i64 s[3] }
struct O { u64 head, struct T t, array u64 tail[2] }
struct O o
u64 w
i64 q
x
procedure bump(struct T r, idx)
  r.a ^= r.d[idx];
  r.d[idx] ^= r.a;
  r.s[1] -= 5;
  r.e[0] += r.tag
procedure main
  call bump(o.t, x);
  w ^= o.t.d[2];
  w <=> o.t.d[x];
  o.tail[1] += w;
  q ^= o.t.s[2];
  o.t.d[0] += o.head
";
    let ed27_rec = "edition \"2027\"
struct T { a: u64, d: [u64; 4], s: [i64; 2], n: u32 }
v: T
w: u64
q: i64
i: u32
fn main() {
  v.d[0] += v.a
  v.d[i] ^= 0x1_0000_0005
  w ^= v.d[i]
  w <=> v.d[2]
  v.s[1] -= q
  q ^= v.s[0]
  v.n += 3
}
";
    let clash_ok = "struct T { u64 a, array u64 d[2] }
struct T v
v__d__lo
v__d__hi
procedure main
  v.a += 1;
  v.d[0] += 3;
  v.d[1] ^= 5;
  v__d__lo += 7;
  v__d__hi += 9
";
    for (src, expect_globals, msize, gvals, mvals) in [
        (
            ed26_mixed,
            &[
                "o__head__lo",
                "o__head__hi",
                "o__t__tag",
                "o__t__a__lo",
                "o__t__a__hi",
                "w__lo",
                "w__hi",
                "q__lo",
                "q__hi",
                "x",
            ][..],
            20,
            "1,2,3,4,5,6,7,8,9,1",
            "11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30",
        ),
        (
            ed27_rec,
            &[
                "v__a__lo", "v__a__hi", "v__n", "w__lo", "w__hi", "q__lo", "q__hi", "i",
            ][..],
            12,
            "1,2,3,4,5,6,7,1",
            "9,10,11,12,13,14,15,16,17,18,19,20",
        ),
        (
            clash_ok,
            &["v__a__lo", "v__a__hi", "v__d__lo", "v__d__hi"][..],
            4,
            "1,2,3,4",
            "5,6,7,8",
        ),
    ] {
        let f = Temp::with("wide_rec_arr.rc", src);
        let check = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(check.code, Exit::Ok, "{src}: {check:?}");
        let mir_vars = vars(f.path());
        assert_eq!(&mir_vars[..expect_globals.len()], expect_globals, "{src}");
        let nvars = mir_vars.len();
        let part = emitted(f.path()).expect("stage 1 accepts 64-bit record array field");
        assert!(
            part.contains(&format!("#define RC_NVARS ((size_t){nvars})")),
            "{part}"
        );
        assert!(
            part.contains(&format!("#define RC_MSIZE ((size_t){msize})")),
            "{part}"
        );
        let temps = vec!["0"; nvars - expect_globals.len()].join(",");
        let store = if temps.is_empty() {
            format!("{gvals},{mvals}")
        } else {
            format!("{gvals},{temps},{mvals}")
        };
        let n = native(&part);
        let want = rust_run(f.path(), &["--store", &store]);
        assert_eq!(want.code, Exit::Ok, "{src}: {want:?}");
        let got = exec(n.bin.path(), &["--store", &store]);
        assert_eq!(got, (Some(0), want.out.trim_end().to_owned()), "{src}");
        let end = got.1.trim_matches(['[', ']']).replace(" m [", ",");
        let end = end.replace(']', "").replace(", ", ",");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        let rust = rust_run(f.path(), &["--backward", "--store", &end]);
        assert_eq!(
            back,
            (Some(0), rust.out.trim_end().to_owned()),
            "{src} back"
        );
        let start = back.1.trim_matches(['[', ']']).replace(" m [", ",");
        assert_eq!(start.replace(']', "").replace(", ", ","), store, "{src} rt");
    }
    for (src, at_opt) in [
        (
            "struct T { array u64 d[@0] }\nstruct T v\nprocedure main\n  v.d[0] += 1\n",
            true,
        ),
        (
            "struct T { array u64 d[0x80000000] }\nstruct T @v\nprocedure main\n  v.d[0] += 1\n",
            true,
        ),
        (
            "struct T { array u64 d[0x7FFFFFFF] }\nstruct O { struct T a, struct T b }\nstruct O @v\nprocedure main\n  v.a.d[0] += 1\n",
            true,
        ),
        (
            "struct T { array u64 d[4] }\nstruct T v\nu64 x\nprocedure p(array u64 s[2])\n  s[0] += 1\nprocedure main\n  call p(@v.d[0..2]);\n  x += 1\n",
            false,
        ),
        (
            "edition \"2027\"\nstruct T { d: [u64; 2] }\nconst R: T = @T { d: [1, 2] }\nx: u32\nfn main() { x += 1 }\n",
            false,
        ),
        (
            "edition \"2027\"\nstruct T { d: [u64; 2] }\nconst fn f(r: T) -> u64 { @r.d[0] }\nx: u32\nfn main() { x += 1 }\n",
            false,
        ),
    ] {
        let (clean, at) = marked(src);
        let f = Temp::with("wide_rec_arr_bad.rc", &clean);
        let got = refused_at(&clean);
        if at_opt {
            assert_eq!(first_diagnostic(&clean), Some(at), "check: {clean}");
            assert_eq!(got, Some(at), "stage1: {clean}");
        } else {
            assert!(emitted(f.path()).is_none(), "expected refusal: {clean}");
            assert!(got.is_some(), "expected refused offset: {clean}");
        }
    }
}

#[test]
fn stage1_prints_64_bit_forms_that_read_back_to_the_same_rmir() {
    for src in [ARRAYS, RECORDS] {
        let file = Temp::with("wide.rc", src);
        let o = run(stage1(Main::Print), file.path());
        assert_eq!(o.status.code(), Some(0), "{o:?}");
        let text = String::from_utf8(o.stdout).expect("utf-8");
        let out = Temp::with("printed.rc", &text);
        let again = run(stage1(Main::Print), out.path());
        assert_eq!(String::from_utf8_lossy(&again.stdout), text);
        let (a, b) = (
            recant(&["mir".as_ref(), file.path().as_os_str()]),
            recant(&["mir".as_ref(), out.path().as_os_str()]),
        );
        assert_eq!((a.code, &a.out), (Exit::Ok, &b.out), "{a:?} {b:?}");
    }
}

#[test]
fn stage1_matches_exact_wide_record_name_collisions() {
    let long_f = "f".repeat(120);
    for case in [
        "struct T { u64 a }\nstruct T @v\nx\nprocedure p(v__a__hi)\n  v__a__hi += 1\nprocedure main\n  call p(x)\n".into(),
        "struct T { u64 a }\nstruct T @v\nu64 e\nprocedure p(u64 v__a__lo)\n  v__a__lo += 1\nprocedure main\n  call p(e)\n".into(),
        "struct I { u64 a }\nstruct O { struct I s }\nstruct O @o\no__s__a__lo\nprocedure main\n  o.s.a += 1\n".into(),
        "struct I { u64 a }\nstruct O { struct I s }\nstruct O @o\no__s__a__hi\nprocedure main\n  o.s.a += 1\n".into(),
        "v__a__lo\nstruct T { u64 a }\nstruct T @v\nprocedure main\n  v.a += 1\n".into(),
        "struct T { u64 a }\nstruct T @v\narray v__a__lo[2]\nprocedure main\n  v.a += 1\n".into(),
        "struct U { u32 x }\nstruct T { u64 a }\nstruct T @v\nstruct U v__a__lo\nprocedure main\n  v.a += 1\n".into(),
        "struct I { u64 c }\nstruct O { struct I a__b }\nstruct O @v\nv__a__b__c__lo\nprocedure main\n  v.a__b.c += 1\n".into(),
        "struct I { u64 b__c }\nstruct O { struct I a }\nstruct O @v\nv__a__b__c__lo\nprocedure main\n  v.a.b__c += 1\n".into(),
        "struct A { u64 x }\nstruct B { struct A b }\nstruct C { struct B c }\nstruct D { struct C d }\nstruct D @v\nv__d__c__b__x__lo\nprocedure main\n  v.d.c.b.x += 1\n".into(),
        format!("struct T {{ u64 {long_f} }}\nstruct T @v\nv__{long_f}__lo\nprocedure main\n  v.{long_f} += 1\n"),
        "edition \"2027\"\nstruct T { a: u64 }\n@v: T\nv__a__lo: u32\nfn main() { v.a += 1 }\n".into(),
        "struct T { i64 a }\nstruct T @v\nv__a__hi\nprocedure main\n  v.a += 1\n".into(),
    ] {
        let (src, at) = marked(&case);
        assert_eq!(first_diagnostic(&src), Some(at), "check: {src}");
        assert_eq!(refused_at(&src), Some(at), "stage1: {src}");
    }
    for (src, store) in [
        (
            "struct T { u64 a }\nstruct T v\nfoo__lo\nfoo__hi\nprocedure main\n  v.a += 7;\n  foo__lo += 3;\n  foo__hi ^= 5\n",
            "1,2,10,20",
        ),
        (
            "struct T { u64 a }\nstruct T v\nv__b__lo\nprocedure main\n  v.a += 9;\n  v__b__lo += 4\n",
            "3,0,5",
        ),
        (
            "struct I { u64 a }\nstruct O { struct I s }\nstruct O o\no__a__lo\no__s__lo\nprocedure main\n  o.s.a += 11;\n  o__a__lo += 2;\n  o__s__lo += 6\n",
            "1,0,3,4",
        ),
        (
            "struct T { u32 a, u64 b }\nstruct T v\nv__a__lo\nprocedure main\n  v.a += 2;\n  v.b += 8;\n  v__a__lo += 9\n",
            "1,2,3,4",
        ),
        (
            "struct T { u64 a }\nstruct T v\nu64 v__a\nprocedure main\n  v.a += 5;\n  v__a += 13\n",
            "1,2,3,4",
        ),
        (
            "struct T { u64 a }\nstruct T v\nx\nprocedure p(foo__lo)\n  foo__lo += 17\nprocedure main\n  v.a += 1;\n  call p(x)\n",
            "2,0,3",
        ),
        (
            "struct T { u64 a }\nstruct T v\nx__a__lo\nprocedure p(struct T x)\n  x.a += 19\nprocedure main\n  call p(v);\n  x__a__lo += 23\n",
            "1,0,2",
        ),
        (
            "edition \"2027\"\nstruct T { a: u64 }\nv: T\nfoo__lo: u32\nfn main() {\n  v.a += 29\n  foo__lo += 31\n}\n",
            "4,0,5",
        ),
    ] {
        let f = Temp::with("wide_ok.rc", src);
        let r = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(r.code, Exit::Ok, "{src}: {r:?}");
        let part = emitted(f.path()).expect("stage 1 accepts unrelated __lo/__hi");
        let n = native(&part);
        let path = f.path().to_str().expect("path");
        let got = exec(n.bin.path(), &["--store", store]);
        assert_eq!(
            got,
            (
                Some(0),
                crate::selfhost_consts::rust_run(path, store, false)
            ),
            "{src}"
        );
        let end = got.1.trim_matches(['[', ']']).replace(", ", ",");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(
            back,
            (Some(0), crate::selfhost_consts::rust_run(path, &end, true)),
            "{src} back {end}"
        );
    }
    for src in [
        "struct I { u64 c }\nstruct O { struct I a__b }\nstruct O v\nv__a__b__lo\nprocedure main\n  v.a__b.c += 1\n".into(),
        "struct A { u64 x }\nstruct B { struct A b }\nstruct C { struct B c }\nstruct D { struct C d }\nstruct D v\nv__d__c__b__y__lo\nprocedure main\n  v.d.c.b.x += 1\n".into(),
        format!("struct T {{ u64 {long_f} }}\nstruct T v\nv__{long_f}x__lo\nprocedure main\n  v.{long_f} += 1\n"),
        "struct T { u64 a }\nstruct T v\nv__a__xlo\nprocedure main\n  v.a += 1\n".into(),
    ] {
        let f = Temp::with("wide_edge_ok.rc", &src);
        assert_eq!(
            recant(&["check".as_ref(), f.path().as_os_str()]).code,
            Exit::Ok,
            "{src}"
        );
        assert!(emitted(f.path()).is_some(), "{src}");
    }
}

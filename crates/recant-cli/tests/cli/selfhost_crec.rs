use crate::selfhost_consts::rust_run;
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::{first_diagnostic, marked, refused_at};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const E: &str = "edition \"2027\"\n";
const S: &str = "struct Point { x: u32, y: u32 }\nstruct Line { a: Point, b: Point }\n";
const O: &str = "const O: Point = Point { x: 1, y: 2 }\n";
const T: &str = "const A: [u32; 4] = [3, 5, 7, 11]\nconst W: [u64; 3] = [1, 0x1_0000_0002, 3]\n";
const V: &str = "out: u32\nw: u64\nb: u8\nc: i8\nf: bool\ni: u32\nj: u32\n";

const PROGRAM: &str = "edition \"2027\"
struct Point { x: u32, y: u32 }
struct Line { a: Point, b: Point }
struct Mix { a: u8, b: u64, c: i8, f: bool }
const ORIGIN: Point = Point { x: 1, y: 2 }
const LINE: Line = Line { a: ORIGIN, b: Point { y: 4, x: 3 } }
const SHIFTED: Point = Point { x: 9, ..LINE.b }
const MIX = Mix { a: 255, b: 0x1_0000_0005, c: -3, f: 1 == 1 }
const TABLE: [u32; 4] = [3, 5, 7, LINE.b.y + 7]
const WIDE: [u64; 3] = [1, 0x1_0000_0002, MIX.b]
const SIGNED: [i8; 3] = [-1, 5, MIX.c]
const fn scale(n: u32) -> u32 {
  n * ORIGIN.y + LINE.a.x
}
const SCALED = scale(SHIFTED.y)
const assert SCALED == 9 && MIX.f
out: u32
wide: u64
small: i8
i: u32
j: u32
fn mix(k: &u32, o: &mut u32) {
  o += TABLE[k] + TABLE[(k + 1) & 3]
}
fn main() {
  out += TABLE[i % 4] * 2 + ORIGIN.x
  out ^= TABLE[j & 3]
  wide += WIDE[j % 3]
  small += SIGNED[i % 3]
  out += SCALED + LINE.b.x
  small ^= MIX.c
  cant mix(&j, &mut out)
}
";

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_c_matches_recant_run_on_record_consts_and_run_time_table_reads_forward_and_backward() {
    let file = Temp::with("crec.rc", PROGRAM);
    let part = emitted(file.path()).expect("stage 1 accepts the program");
    let n = native(&part);
    let path = file.path().to_str().expect("path");
    for store in [
        "0,0,0,0,0,0,0,0,0,0,0,0,0",
        "7,1,2,250,3,2,0,0,0,0,0,0,0",
        "4294967295,4294967295,4294967295,128,7,3,0,0,0,0,0,0,0",
    ] {
        let got = exec(n.bin.path(), &["--store", store]);
        assert_eq!(got, (Some(0), rust_run(path, store, false)), "{store}");
        let end = got.1.trim_matches(['[', ']']).replace(", ", ",");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(back, (Some(0), rust_run(path, &end, true)), "{end}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_record_const_and_table_read_errors_where_the_rust_compiler_does() {
    let m = |body: &str| format!("{V}fn main() {{\n{body}\n}}\n");
    let main = m("  out += 1");
    let cases = [
        format!("{E}{S}const O: Point = Point {{ x: 1, @z: 2 }}\n{main}"),
        format!("{E}{S}const O: Point = Point {{ x: 1, @x: 2 }}\n{main}"),
        format!("{E}{S}const O: Point = @Point {{ x: 1 }}\n{main}"),
        format!("{E}{S}const O: Point = @Point {{}}\n{main}"),
        format!(
            "{E}{S}const O: Point = @Line {{ a: Point {{ x: 1, y: 2 }}, b: Point {{ x: 1, y: 2 }} }}\n{main}"
        ),
        format!("{E}{S}@const O: Point = 3\n{main}"),
        format!("{E}{S}@const O: Q = Q {{ x: 1 }}\n{main}"),
        format!(
            "{E}{S}const L: Line = Line {{ a: @Point {{ x: 1 }}, b: Point {{ x: 1, y: 2 }} }}\n{main}"
        ),
        format!("{E}{S}const O: Point = Point {{ x: 1 @/ 0, y: 2 }}\n{main}"),
        format!("{E}{S}const O: Point = Point {{ x: 1, y: 2 }} @+ 1\n{main}"),
        format!("{E}{S}const O: Point = Point {{ x @1, y: 2 }}\n{main}"),
        format!("{E}{S}const O: Point = Point {{ x: 1 @y: 2 }}\n{main}"),
        format!("{E}{S}const O: Point = Point {{ ..@P }}\n{main}"),
        format!("{E}{S}const O: Point = Point {{ x: 1, y: 2, ..@O }}\n{main}"),
        format!("{E}{S}const O: Point = Point {{ x: 1, .. @}}\n{main}"),
        format!("{E}{S}const O: Point = Point {{ ..O@, }}\n{main}"),
        format!("{E}{S}const O2: Point = Point {{ @x, y: 2 }}\n{main}"),
        format!("{E}{S}{O}const Q: Line = @Line {{ a: 1, b: O }}\n{main}"),
        format!("{E}{S}{O}const Q: Point = @Point {{ x: O, y: 1 }}\n{main}"),
        format!(
            "{E}{S}{O}const Q: Line = Line {{ a: @Point {{ x: 300 as u8, y: 1 }}, b: O }}\n{main}"
        ),
        format!(
            "{E}{S}struct B {{ a: u8, b: u64 }}\nconst C: B = @B {{ a: 255 + 1, b: 0 }}\n{main}"
        ),
        format!("{E}{S}struct B {{ a: u8, b: u64 }}\nconst C: B = @B {{ a: 1, b: -1 }}\n{main}"),
        format!("{E}{S}struct B {{ f: bool }}\nconst C: B = @B {{ f: 2 }}\n{main}"),
        format!("{E}{S}{O}const @O: Point = Point {{ x: 1, y: 2 }}\n{main}"),
        format!("{E}{S}{O}{}", m("  out += O.@z")),
        format!("{E}{S}{O}{}", m("  out += O.x.@y")),
        format!("{E}{S}{O}{}", m("  @out += O")),
        format!("{E}{S}{O}{}", m("  out += @O + 1")),
        format!("{E}{S}{O}{}", m("  @b += O.x")),
        format!("{E}{S}{O}{}", m("  @O.x += 1")),
        format!("{E}{S}{O}const K = O.@z\n{main}"),
        format!("{E}{S}{O}const K = 3\nconst J = K.@x\n{main}"),
        format!("{E}{S}{O}const fn g(n: u32) -> u32 {{\n  n + O.@q\n}}\n{main}"),
        format!("{E}{S}{O}const R: [u32; O.x@] = [1, 2, 3]\n{main}"),
        format!("{E}{S}{O}const R: [u32; O.x @+ 0] = [1, 2, 3]\n{main}"),
        format!("{E}{S}{O}const R: [u32; (@O.x)] = [1, 2, 3]\n{main}"),
        format!("{E}{S}{O}a: [u32; O.x@]\n{main}"),
        format!("{E}{S}{O}a: [u32; O.x @+ 1]\n{main}"),
        format!("{E}{S}{O}struct V {{ v: [u32; O.y@] }}\n{main}"),
        format!("{E}{S}{O}const Q: Point = Point {{ x: 1, y: 2 }} as @u32\n{main}"),
        format!(
            "{E}{S}struct M {{ b: u64 }}\nconst Q: M = M {{ b: 1 }}\n{}",
            m("  @out += Q.b")
        ),
        format!("{E}{S}{O}{T}{}", m("  out += A[@O.x + 3]")),
        format!("{E}{T}{}", m("  out += A[@w]")),
        format!("{E}{T}{}", m("  out += A[@f]")),
        format!("{E}{T}{}", m("  out += A[@c]")),
        format!("{E}{T}{}", m("  @i += A[i]")),
        format!("{E}{T}{}", m("  @b += A[i]")),
        format!("{E}{T}{}", m("  out += @W[i]")),
        format!("{E}{T}{}", m("  out <=> @A[i]")),
        format!("{E}{T}{}", m("  @A[i] += 1")),
        format!(
            "{E}{T}out: u32\ni: u32\nfn g(o: &mut u32) {{\n  o += A[i]\n}}\nfn main() {{\n  cant g(&mut @i)\n}}\n"
        ),
    ];
    let mut bad = Vec::new();
    for case in &cases {
        let (src, at) = marked(case);
        let (c, s) = (first_diagnostic(&src), refused_at(&src));
        if c != Some(at) || s != Some(at) {
            bad.push(format!("{src:?} marker {at} check {c:?} stage1 {s:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_the_record_const_and_table_read_forms_check_accepts() {
    let m = |body: &str| format!("{V}fn main() {{\n{body}\n}}\n");
    let l = "const L: Line = Line { a: O, b: Point { x: 3, y: 4 } }\n";
    for src in [
        format!("{S}{O}{l}{}", m("  out += O.x + L.b.y\n  out -= L.a.x")),
        format!("{S}{O}{l}const Q = L.a\n{}", m("  out += Q.y")),
        format!(
            "{S}const O: Point = Point {{ x: 1, y: 3 }}\n{T}const K = A[O.y]\n{}",
            m("  out += K + A[O.y] + A[i]")
        ),
        format!(
            "{S}const U = Point {{ y: 2, x: 1, }}\n{}",
            m("  out += U.x")
        ),
        format!(
            "{S}{O}const K = O\nconst Q: Point = K\n{}",
            m("  out += Q.y")
        ),
        format!(
            "{S}{O}{l}const Q: Point = L.a\nconst R: Point = Point {{ x: 9, ..L.b }}\n{}",
            m("  out += Q.y + R.y")
        ),
        format!(
            "{S}const x = 5\nconst O2: Point = Point {{ x, y: 2 }}\n{}",
            m("  out += O2.x")
        ),
        format!(
            "{S}{O}const K = O.x + 1\nconst assert O.x == 1 && K == 2\n{}",
            m("  out += K")
        ),
        format!(
            "{S}{O}const fn g(n: u32) -> u32 {{\n  n + O.x\n}}\nconst K = g(2)\n{}",
            m("  out += K")
        ),
        format!(
            "{S}{O}const A: [u32; 2] = [O.x, O.y]\n{}",
            m("  out += A[1]")
        ),
        format!(
            "{S}struct M {{ a: u8, b: u64, c: i8, f: bool }}\nconst C: M = M {{ a: 255, b: 0x1_0000_0000, c: -128, f: 1 == 1 }}\n{}",
            m("  b += C.a\n  w += C.b\n  c += C.c\n  f ^= C.f")
        ),
        format!("{S}{O}{}", m("  if O.x == 1 {\n    out += 1\n  }")),
        format!(
            "{T}{}",
            m("  out += A[i] + A[j]\n  out ^= A[i + 1]\n  w += W[j]")
        ),
        format!("{T}{}", m("  out += A[b] * 2\n  out -= A[i] / A[j]")),
        format!(
            "{T}{}",
            m("  with {\n    let q = i + 1\n  } do {\n    out += A[q]\n  }")
        ),
        format!("{T}a: [u32; 4]\n{}", m("  a[i] += A[i]")),
        format!("{T}{S}p: Point\n{}", m("  p.x += A[p.y]")),
        format!(
            "{T}out: u32\ni: u32\nj: u32\nfn g(k: &u32, o: &mut u32) {{\n  o += A[k]\n}}\nfn main() {{\n  cant g(&i, &mut out)\n  cant g(&j, &mut out)\n}}\n"
        ),
    ] {
        let src = format!("{E}{src}");
        let f = Temp::with("accepted.rc", &src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
        assert!(emitted(f.path()).is_some(), "{src}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_table_loops_that_rust_unrolls_with_their_own_slots() {
    let ok_src =
        format!("{E}{T}out: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[k]\n  }}\n}}\n");
    let ok_f = Temp::with("loop_ok.rc", &ok_src);
    assert_eq!(
        recant(&["check".as_ref(), ok_f.path().as_os_str()]).code,
        Exit::Ok
    );
    let ok_c = emitted(ok_f.path()).expect("stage 1 accepts for-indexed const read");
    let ok_n = native(&ok_c);
    let ok_p = ok_f.path().to_str().expect("path");
    let fwd = exec(ok_n.bin.path(), &["--store", "5,0"]);
    assert_eq!(fwd, (Some(0), rust_run(ok_p, "5,0", false)));
    let end = fwd.1.trim_matches(['[', ']']).replace(", ", ",");
    assert_eq!(
        exec(ok_n.bin.path(), &["--backward", "--store", &end]),
        (Some(0), rust_run(ok_p, &end, true))
    );
    for body in [
        "  for k in 0..4 {\n    a[k] += A[1]\n  }",
        "  for k in 0..4 {\n    a[k] += A[k]\n  }",
        "  for k in 0..4 {\n    for j in 0..2 {\n      a[j] += A[1]\n    }\n  }",
        "  for k in 0..4 {\n    local t: u32 = 0 {\n      out ^= A[k]\n    } delocal t = 0\n  }",
        "  for k in 0..4 {\n    out ^= A[k + x]\n  }",
    ] {
        let src = format!("{E}{T}out: u32\nx: u32\na: [u32; 4]\nfn main() {{\n{body}\n}}\n");
        let f = Temp::with("loop.rc", &src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
        assert!(emitted(f.path()).is_none(), "{src}");
    }
}

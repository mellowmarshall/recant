use crate::selfhost_consts::rust_run;
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::{first_diagnostic, marked, refused_at};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const E: &str = "edition \"2027\"\n";

const PROGRAM: &str = "edition \"2027\"
const fn gcd(a: u32, b: u32) -> u32 {
  let mut x = a
  let mut y = b
  while y != 0 {
    let r = x % y
    x = y
    y = r
  }
  x
}
const fn fib(n: u32) -> u32 {
  if n < 2 {
    return n
  }
  fib(n - 1) + fib(n - 2)
}
const fn steps(n: u32) -> u32 {
  let mut total: u32 = 0
  let mut j: u32 = 0
  while j < n {
    j += 1
    if j == 4 {
      break
    }
    total += j
  }
  for i in 0..=n {
    if i % 2 == 0 {
      continue
    }
    total ^= i << 1
  }
  total
}
const fn wide(x: u64, k: u32) -> u64 {
  let mut v = x
  v rotl= k
  v ^ (v >> 7)
}
const fn signed(a: i32) -> i32 {
  let mut r: i32 = a /$ 3
  r -= a %$ 5
  if a <$ 0 {
    r = -r
  }
  r
}
const fn pick(c: u32) -> u16 {
  if c == 0 {
    1
  } else if c == 1 {
    7
  } else {
    9
  }
}
const G = gcd(48, 18)
const F: u32 = fib(10) + steps(7)
const S: i32 = signed(-17)
out: u32
s: i32
h: u16
w: u64
fn main() {
  out += G + F + (fib(5) << (gcd(12, 8) - 2))
  s += S
  h ^= pick(2) * pick(1)
  w ^= wide(0x1234_5678_9ABC_DEF0, 40)
  for i in 0..gcd(9, 6) { out += i }
}
";

const NARROW: &str = "edition \"2027\"
const fn h(a: u8, b: u8) -> u8 {
  (a + b) / 2
}
const fn sh(a: i8, b: i8) -> i8 {
  (a + b) /$ 2
}
const fn shl(a: u8) -> u8 {
  (a << 4) >> 4
}
const fn lt(a: u8, b: u8) -> bool {
  (a + b) < a
}
const fn neg(a: i16) -> i16 {
  -a >>$ 15
}
const fn keep(a: u8, b: u8) -> u8 {
  let mut t: u8 = a
  t += b
  t / 2
}
const A: u8 = 250
const B: u8 = 10
const I: i8 = 120
const K: u8 = h(250, 10)
const S: i8 = sh(120, 10)
const L: u8 = shl(200)
const C: bool = lt(250, 10)
const N: i16 = neg(-32768)
const T: u8 = keep(250, 10)
const KA: u8 = (A + B) / 2
const SI: i8 = (I + 10) /$ 2
const P = (A + B) / 2
const Q: bool = (A + B) < A
x: u8
y: i8
z: u8
k: bool
n: i16
t: u8
ka: u8
si: i8
p: u32
q: bool
fn main() {
  x += K
  y += S
  z += L
  k ^= C
  n += N
  t += T
  ka += KA
  si += SI
  p += P
  q ^= Q
}
";

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_c_matches_recant_run_on_const_fn_programs_forward_and_backward() {
    let file = Temp::with("const_fn.rc", PROGRAM);
    let part = emitted(file.path()).expect("stage 1 accepts the program");
    let n = native(&part);
    let path = file.path().to_str().expect("path");
    for store in [
        "0,0,0,0,0,0",
        "5,4294967295,65535,1,2,0",
        "17,3,9,4294967295,7,0",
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
fn stage1_c_wraps_narrow_const_fn_and_typed_const_results_as_recant_run_does() {
    let file = Temp::with("narrow_const.rc", NARROW);
    let part = emitted(file.path()).expect("stage 1 accepts the program");
    let n = native(&part);
    let path = file.path().to_str().expect("path");
    let zero = "0,0,0,0,0,0,0,0,0,0";
    let want = rust_run(path, zero, false);
    assert_eq!(
        want,
        "[2, 4294967233, 8, 1, 4294967295, 2, 2, 4294967233, 2, 1]"
    );
    for store in [zero, "1,2,3,0,4,5,6,7,8,0"] {
        let got = exec(n.bin.path(), &["--store", store]);
        assert_eq!(got, (Some(0), rust_run(path, store, false)), "{store}");
        let end = got.1.trim_matches(['[', ']']).replace(", ", ",");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(back, (Some(0), rust_run(path, &end, true)), "{end}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_const_fn_and_bound_errors_where_the_rust_compiler_does() {
    let cases = [
        format!(
            "{E}const fn q(a: u64, b: u64) -> u64 {{\n  let mut t: u64 = 0\n  for @i in a..b {{\n    t += i\n  }}\n  t\n}}\nconst K = q(1, 4294967297)\nx: u64\nfn main() {{\n  x += K\n}}\n"
        ),
        format!(
            "{E}const fn q(a: u64) -> u32 {{\n  let mut t: u32 = 0\n  for @i in 0..a {{\n    t += 1\n  }}\n  t\n}}\nx: u32\nfn main() {{\n  x += q(4294967298)\n}}\n"
        ),
        format!(
            "{E}const fn q(a: u64) -> u32 {{\n  let mut t: u32 = 0\n  for @i in 0..a {{\n    t += 1\n  }}\n  t\n}}\na: [u32; q(4294967296)]\nfn main() {{\n  a[0] += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u8) -> u8 {{\n  let @b: u16 = a\n  a\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u8) -> u8 {{\n  let mut @b: u8 = 300\n  a\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u8) -> u8 {{\n  let c = 300\n  let @b: u8 = c\n  a\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!("{E}const fn f(a: u8) -> u16 {{\n  @a\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"),
        format!(
            "{E}const fn @f(a: u8) -> u8 {{\n  if a == 0 {{\n    return 1\n  }}\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u8) -> u8 {{\n  @break\n  a\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u8) -> u8 {{\n  @a = 3\n  a\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u8, c: u16) -> u8 {{\n  let mut b = 1\n  @if a == 0 {{\n    b = a\n  }} else {{\n    b = c\n  }}\n  a\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!("{E}const fn f(a: u8) -> u8 {{\n  @g(a)\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"),
        format!(
            "{E}const fn f(a: u8) -> u8 {{\n  @f(a, 1)\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: i8) -> i8 {{\n  a @/ 3\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!("{E}const fn f(a: u8) -> u8 {{\n  @q\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"),
        format!(
            "{E}const fn f(a: u8) -> u8 {{\n  for @i in a..300 {{\n    let z = i\n  }}\n  a\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u8) -> u8 {{\n  let @a = 1\n  a\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u8) -> u8 {{\n  @a + 1\n  a\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u8) -> u8 {{\n  @while a {{\n    return 1\n  }}\n  a\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u8) -> u8 {{\n  let mut b = 1\n  while a < 3 {{\n    b = a\n  }}\n  b = 5\n  let @c: u16 = b\n  a\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u8) -> u8 {{\n  a\n}}\nconst fn @f(b: u8) -> u8 {{\n  b\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u8) -> u8 {{\n  a\n}}\nconst @f = 3\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const K = 1 / 0\nconst fn f(a: u8) -> u8 {{\n  let @a = 1\n  a\n}}\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u8) -> u8 {{\n  let @b: u16 = a\n  a\n}}\nconst K = 1 / 0\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u32) -> u32 {{\n  a\n}}\n@const K: u8 = f(1)\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u32) -> u32 {{\n  a\n}}\nconst K: u64 = 5000000000 @+ f(1)\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u8) -> u8 {{\n  a\n}}\nconst K = @f(300)\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u32) -> u32 {{\n  @f(a + 1)\n}}\nconst K = f(1)\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u32) -> u32 {{\n  let mut s: u32 = 0\n  @while s < 200000 {{\n    s += 1\n  }}\n  a\n}}\nconst K = f(1)\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "@{E}const fn f() -> bool {{\n  for i in 0..200000 {{\n    let v = 4\n  }}\n  true\n}}\nconst C: bool = f()\nx: u32\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u32) -> u32 {{\n  a\n}}\nx: u32\ny: u32\nfn main() {{\n  x += f(@y)\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u32) -> u32 {{\n  a\n}}\nx: u32\nfn main() {{\n  x += 1 @<< 40 + f(3)\n}}\n"
        ),
        format!(
            "{E}const fn f(a: u8) -> u8 {{\n  a\n}}\nx: u8\nfn main() {{\n  x += f(3) @+ 300\n}}\n"
        ),
        format!(
            "{E}const fn f() -> u32 {{\n  for i in 0..4 {{\n    break\n  }}\n  9\n}}\nconst K0: u8 = 3\nx: u32\nfn main() {{\n  x += (f() @- K0)\n}}\n"
        ),
        format!(
            "{E}const fn f(p: u64, q: i16, r: u16) -> u32 {{\n  return 1\n}}\nx: u32\nfn main() {{\n  x ^= f(1, -388, f(1, @m1, 0), 2)\n}}\n"
        ),
        format!(
            "{E}const fn f() -> u64 {{\n  3\n}}\nx: u32\nfn main() {{\n  for i in 0..@f() {{ x += 1 }}\n}}\n"
        ),
        format!(
            "{E}const fn f() -> u8 {{\n  3\n}}\nconst fn g() -> u16 {{\n  3\n}}\nx: u32\nfn main() {{\n  for i in @g()..f() {{ x += 1 }}\n}}\n"
        ),
        format!(
            "{E}const fn f() -> u8 {{\n  3\n}}\nx: u32\nfn main() {{\n  for i in 0..f() {{ @x += i }}\n}}\n"
        ),
        format!("{E}y\nfn main() {{\n  for i in @0 | (-1 ^ 255 + 65536 < 3)..4 {{ y += 1 }}\n}}\n"),
        format!("{E}y\nfn main() {{\n  for i in @0 | (1 <$ 200 >>$ 200)..4 {{ y += 1 }}\n}}\n"),
        format!("{E}y\nfn main() {{\n  for i in 0..(@1 << (2 < 3)) {{ y += 1 }}\n}}\n"),
        format!("{E}y\nfn main() {{\n  for i in 0..(@4 / (2 < 3)) {{ y += 1 }}\n}}\n"),
        format!("{E}y\nfn main() {{\n  for i in 0..(@(2 < 3) / 1) {{ y += 1 }}\n}}\n"),
        format!("{E}const A: u8 = 250\nconst K = A @+ 1000\nx: u32\nfn main() {{\n  x += K\n}}\n"),
        format!(
            "{E}const A: i8 = -128\nconst B: i8 = -1\nconst K = A @/$ B\nx: u32\nfn main() {{\n  x += K\n}}\n"
        ),
        format!("{E}const A: u8 = 1\nconst K = A @<< 8\nx: u32\nfn main() {{\n  x += K\n}}\n"),
    ];
    for case in &cases {
        let (src, at) = marked(case);
        assert_eq!(first_diagnostic(&src), Some(at), "check: {src}");
        assert_eq!(refused_at(&src), Some(at), "stage 1: {src}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_the_const_fn_forms_check_accepts() {
    for body in [
        "const fn f(a: u8) -> bool {\n  a < 3 && 1\n}\nconst K = f(2)\nx: bool\nfn main() {\n  x ^= K\n}\n",
        "const fn f(a: u8) -> u8 {\n  if a == 0 {\n    return 1\n  } else {\n    return 2\n  }\n}\nx: u8\nfn main() {\n  x += f(3) + 1\n}\n",
        "const fn f() -> u8 {\n  3\n}\nx: u8\nfn main() {\n  for i in 0..f() { x += i }\n}\n",
        "const fn f(n: u32) -> u32 {\n  let mut v: i32 = -5\n  if n == 0 {\n    return 1\n  }\n  f(n - 1)\n}\nconst K = f(3)\nx: u32\nfn main() {\n  x += K\n}\n",
        "y\nfn main() {\n  for i in 0..(1 + (2 < 3)) { y += 1 }\n}\n",
        "y\nfn main() {\n  for i in 0..(4 + (5 <$ 3)) { y += 1 }\n}\n",
    ] {
        let src = format!("{E}{body}");
        let f = Temp::with("accepted.rc", &src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
        assert!(emitted(f.path()).is_some(), "{src}");
    }
}

const RANGES: &str = "edition \"2027\"
const fn q64(a: u64, b: u64) -> u64 {
  let mut t: u64 = 0
  for i in a..b {
    t += i
  }
  t
}
const fn qmax() -> u32 {
  let mut t: u32 = 0
  for i in 4294967290..=4294967295 {
    t += 1
  }
  t
}
const fn qs(a: i32, b: i32) -> i32 {
  let mut t: i32 = 0
  for i in a..b {
    t += i
  }
  t
}
const fn q64max() -> u64 {
  let mut t: u64 = 0
  for i in 18446744073709551610..=18446744073709551615 {
    t ^= i
  }
  t
}
const fn qneg() -> i64 {
  let mut t: i64 = 0
  for i in -3..2 {
    t += i
  }
  t
}
const fn qunt() -> u32 {
  let mut t: u32 = 0
  for i in -3..2 {
    t += 1
  }
  t
}
const fn qi8(a: i8, b: i8) -> i8 {
  let mut t: i8 = 0
  for i in a..=b {
    t += 1
  }
  t
}
const fn qe(a: u16, b: u16) -> u16 {
  let mut t: u16 = 0
  for i in a..b {
    t += 1
  }
  t
}
const fn qe64(a: i64, b: i64) -> i64 {
  let mut t: i64 = 0
  for i in a..=b {
    t += 1
  }
  t
}
const K = q64(4294967295, 4294967297)
w: u64
v: u64
u: u64
x: u32
s: i32
n: i64
b: i8
h: u16
z: i64
fn main() {
  w += K
  v += q64(4294967296, 4294967299)
  u ^= q64max()
  x += qmax() + qunt()
  s += qs(-3, 2)
  n += qneg()
  b += qi8(120, 127)
  h += qe(9, 3)
  z += qe64(5, -5)
}
";

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_c_matches_recant_run_on_const_fn_ranges_at_the_type_limits() {
    let file = Temp::with("ranges.rc", RANGES);
    let part = emitted(file.path()).expect("stage 1 accepts the program");
    let n = native(&part);
    let path = file.path().to_str().expect("path");
    for store in [
        "0,0,0,0,0,0,0,0,0,0,0,0,0,0",
        "1,2,3,4,5,6,7,8,9,10,11,12,13,14",
    ] {
        let got = exec(n.bin.path(), &["--store", store]);
        assert_eq!(got, (Some(0), rust_run(path, store, false)), "{store}");
        let end = got.1.trim_matches(['[', ']']).replace(", ", ",");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(back, (Some(0), rust_run(path, &end, true)), "{end}");
    }
}

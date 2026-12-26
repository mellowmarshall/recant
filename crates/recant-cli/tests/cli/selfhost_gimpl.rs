use crate::selfhost::{Main, run, stage1};
use crate::selfhost_budget::refused_at_hash;
use crate::selfhost_cgen::refuse_all;
use crate::selfhost_impl::run_parity;
use crate::selfhost_params::{first_diagnostic, refused_at};
use crate::support::Temp;
use recant_cli::exit::Exit;

const E: &str = "edition \"2027\"\n";

#[test]
fn stage1_generic_impl_single_and_multi_param_round_trip() {
    let single = r#"edition "2027"
struct Ring<const N: u32> { buf: [u32; N], head: u32 }
type Ring4 = Ring<4>
const C4 = Ring::<4>::CAP
const C4B = Ring4::CAP
r4: Ring4
r2: Ring<2>
secret sr2: Ring<2>
secret sout: u32
out: u32

impl<const N: u32> Ring<N> {
  const CAP = N
  const DOUBLE = Self::CAP * 2

  fn push_all(&mut self, v: &u32) {
    for i in 0..N {
      self.buf[i] += v + 1
    }
    self.head += Self::CAP
  }

  fn observe(&self, dst: &mut u32) {
    dst += self.head + Self::DOUBLE
  }

  fn bare(self, d: &u32) {
    self.head ^= d
  }

  fn sec_bump(secret &mut self, secret dst: &mut u32) {
    self.buf[0] += Self::CAP
    self.head += Self::CAP
    dst ^= self.head
  }
}

fn main() {
  out += C4 + C4B
  cant r4.push_all(&out)
  cant r2.push_all(&out)
  cant r4.observe(&mut out)
  cant Ring::<2>::observe(&r2, &mut out)
  cant r2.bare(&out)
  recant r2.bare(&out)
  cant sr2.sec_bump(&mut sout)
}
"#;
    run_parity(
        single,
        8,
        &[
            (&[0, 0, 0, 0, 0], &[0, 0, 0, 0, 0, 0, 0, 0]),
            (&[3, 5, 7, 11, 2], &[1, 2, 3, 4, 5, 6, 7, 8]),
        ],
    );

    let multi = r#"edition "2027"
struct Grid<const R: u32, const C: u32> { cells: [u32; R * C], bias: u32 }
g: Grid<2, 3>
h: Grid<3, 2>
out: u32

impl<const R: u32, const C: u32> Grid<R, C> {
  const CELLS = R * C
  const SPAN = Self::CELLS + R

  fn accum(&mut self, k: &u32) {
    for i in 0..Self::CELLS {
      self.cells[i] += k + 1
    }
    self.bias += C
  }

  fn sum(&self, dst: &mut u32) {
    for i in 0..Self::CELLS {
      dst += self.cells[i]
    }
    dst += Self::SPAN
  }
}

fn main() {
  cant g.accum(&out)
  cant h.accum(&out)
  cant g.sum(&mut out)
  cant Grid::<3, 2>::sum(&h, &mut out)
}
"#;
    run_parity(
        multi,
        12,
        &[
            (&[0, 0, 0], &[0; 12]),
            (&[1, 2, 5], &[1, 2, 3, 4, 5, 6, 7, 8, 9, 1, 2, 3]),
        ],
    );
}

#[test]
fn stage1_generic_impl_specialization_enums_nested_fns_and_type_args() {
    let specialized = r#"edition "2027"
struct Ring<const N: u32> { buf: [u32; N], tag: u32 }
r4: Ring<4>
r8: Ring<8>
out: u32

impl<const N: u32> Ring<N> {
  const CAP = N
  fn bump(&mut self) {
    self.tag += N
  }
}

impl Ring<4> {
  const QUAD = 44
  fn quad_only(&mut self, dst: &mut u32) {
    self.buf[0] += Self::QUAD
    dst += Self::CAP + Self::QUAD
  }
}

impl Ring<8> {
  const QUAD = 88
  fn quad_only(&mut self, dst: &mut u32) {
    self.buf[7] += Self::QUAD
    dst += Self::CAP + Self::QUAD
  }
}

fn main() {
  cant r4.bump()
  cant r8.bump()
  cant r4.quad_only(&mut out)
  cant r8.quad_only(&mut out)
}
"#;
    run_parity(
        specialized,
        12,
        &[
            (&[0, 0, 0], &[0; 12]),
            (&[2, 3, 4], &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]),
        ],
    );

    let enums = r#"edition "2027"
enum Mode<const N: u32> { Idle, Add(u32) }
m4: Mode<4>
m2: Mode<2>
out: u32

impl<const N: u32> Mode<N> {
  const STEP = N * 3
  fn apply(&mut self, dst: &mut u32) {
    match self {
      Self::Idle => { dst += Self::STEP },
      Self::Add(v) => { v += N; dst += v }
    }
  }
}

fn main() {
  cant m4.apply(&mut out)
  cant Mode::<2>::apply(&mut m2, &mut out)
}
"#;
    run_parity(
        enums,
        0,
        &[(&[0, 0, 0, 0, 0], &[]), (&[1, 5, 1, 7, 2], &[])],
    );

    let nested = r#"edition "2027"
struct Pair<const N: u32> { arr: [u32; N], acc: u32 }
struct Outer<const N: u32> { inner: Pair<N * 2>, k: u32 }
o: Outer<2>
out: u32

impl<const N: u32> Pair<N> {
  const LEN = N
  const INIT: [u32; N] = [3; N]

  fn bump(&mut self) {
    for i in 0..N {
      self.acc += Self::INIT[i]
    }
  }

  fn repeat<const K: u32>(&mut self, d: &u32) {
    for _ in 0..K {
      for i in 0..N {
        self.arr[i] += d
      }
      cant self.bump()
      self.acc += Self::LEN
    }
  }
}

fn drive<const M: u32>(p: &mut Pair<M>, d: &u32) {
  cant p.repeat::<2>(&d)
}

fn main() {
  cant drive(&mut o.inner, &out)
  cant drive::<4>(&mut o.inner, &out)
  out += o.inner.acc
}
"#;
    run_parity(
        nested,
        4,
        &[(&[0, 0, 1], &[0, 0, 0, 0]), (&[4, 2, 3], &[1, 2, 3, 4])],
    );

    let type_args = r#"edition "2027"
struct Ring<const N: u32> { buf: [u32; N] }
type Ring4 = Ring<4>
a: [u32; 3]
r1: Ring<Ring::<4>::CAP>
r2: Ring<Ring4::CAP>
r3: Ring<len(a)>
out: u32

impl<const N: u32> Ring<N> {
  const CAP = N
  fn touch(&mut self, dst: &mut u32) {
    for i in 0..N {
      self.buf[i] += 2
      dst += self.buf[i]
    }
  }
}

fn main() {
  cant r1.touch(&mut out)
  cant r2.touch(&mut out)
  cant r3.touch(&mut out)
}
"#;
    run_parity(type_args, 14, &[(&[0], &[0; 14]), (&[5], &[1; 14])]);
}

#[test]
fn stage1_generic_impl_budgets_print_refusal_and_over_1mib_headroom() {
    let budgeted = r#"edition "2027"
struct Ring<const N: u32> { buf: [u32; N], x: u32 }
r2: Ring<2>
r4: Ring<4>

impl<const N: u32> Ring<N> {
  #[budget(erased_bits <= 0, data <= N * 2 + 1)]
  fn bump(&mut self) {
    for _ in 0..N {
      self.x += 1
    }
  }
}

fn main() {
  r2.buf[0] += 1
  r4.buf[0] += 1
  cant r2.bump()
  cant r4.bump()
}
"#;
    run_parity(budgeted, 6, &[(&[0, 0], &[0; 6]), (&[3, 5], &[1; 6])]);

    let over_budget = [format!(
        "{E}struct R<const N: u32> {{ buf: [u32; N], x: u32 }}\nr2: R<2>\nr4: R<4>\nimpl<const N: u32> R<N> {{\n  #[budget(erased_bits <= 0, data <= 5)]\n  fn bump(&mut self) {{ for _ in 0..N {{ self.x += 1 }} }}\n}}\nfn main() {{ cant r2.bump()\n  cant r4.bump() }}\n"
    )];
    refused_at_hash(&over_budget, Exit::Diagnostics);

    let f = Temp::with("print_gimpl.rc", budgeted);
    let out = run(stage1(Main::Print), f.path());
    assert_ne!(out.status.code(), Some(0));
    assert!(
        out.stdout.starts_with(b"refused "),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );

    let pad = format!("// {}\n", "a".repeat(100)).repeat(10_500);
    let big = format!(
        "{E}{pad}struct Ring<const N: u32> {{ buf: [u32; N] }}\nr: Ring<3>\nout: u32\nimpl<const N: u32> Ring<N> {{\n  const CAP = N\n  fn add_cap(&mut self, dst: &mut u32) {{\n    self.buf[0] += Self::CAP\n    dst += self.buf[0]\n  }}\n}}\nfn main() {{\n  cant r.add_cap(&mut out)\n}}\n"
    );
    assert!(
        big.len() > 1_048_576,
        "expected >1 MiB input: {}",
        big.len()
    );
    run_parity(&big, 3, &[(&[0], &[0, 0, 0]), (&[4], &[1, 2, 3])]);
}

#[test]
fn stage1_refuses_generic_impl_errors_at_matching_offsets() {
    let exact: Vec<String> = [
        format!("{E}struct R<const N: u32> {{ x: [u32; N] }}\nr: @R<4, 8>\nfn main() {{}}\n"),
        format!("{E}struct R<const N: u32> {{ x: [u32; N] }}\nr: @R\nfn main() {{}}\n"),
        format!("{E}struct P {{ x: u32 }}\np: @P<4>\nfn main() {{}}\n"),
        format!(
            "{E}struct P {{ x: u32 }}\nx: u32\nimpl P {{ const D = 1 }}\nfn main() {{ x += @P::<4>::D }}\n"
        ),
        format!(
            "{E}struct R<const N: u32> {{ x: [u32; N] }}\nx: u32\nimpl<const N: u32> R<N> {{ const CAP = N }}\nfn main() {{ x += @R::CAP }}\n"
        ),
        format!("{E}struct R<const N: u32> {{ x: [u32; N] }}\nr: R<4 @/ 0>\nfn main() {{}}\n"),
        format!("{E}struct R<const N: u32> {{ x: [u32; N] }}\nr: R<@UNKNOWN>\nfn main() {{}}\n"),
        format!("{E}@struct R<const N: u32, const N: u32> {{ x: u32 }}\nfn main() {{}}\n"),
        format!(
            "{E}struct R<const N: u32> {{ x: [u32; N] }}\n@impl<const N: u32, const N: u32> R<N> {{}}\nfn main() {{}}\n"
        ),
        format!("{E}struct P {{ x: u32 }}\n@impl<const N: u32> P<N> {{}}\nfn main() {{}}\n"),
        format!("{E}struct R<const N: u32> {{ x: [u32; N] }}\n@impl R {{}}\nfn main() {{}}\n"),
        format!(
            "{E}struct G<const A: u32, const B: u32> {{ x: [u32; A + B] }}\nimpl<const A: u32, const B: u32> G<@B, A> {{}}\nfn main() {{}}\n"
        ),
        format!(
            "{E}struct R<const N: u32> {{ x: [u32; N] }}\nimpl<const N: u32> R<N> {{ fn f(&self) {{}} }}\nimpl R<4> {{ @fn f(&self) {{}} }}\nfn main() {{}}\n"
        ),
        format!(
            "{E}struct R<const N: u32> {{ x: [u32; N] }}\nimpl R<4> {{ const K = 1 }}\nimpl R<4> {{ @const K = 2 }}\nfn main() {{}}\n"
        ),
        format!(
            "{E}enum M<const N: u32> {{ V }}\nimpl<const N: u32> M<N> {{ @const V = 1 }}\nfn main() {{}}\n"
        ),
        format!(
            "{E}struct Bad<const N: u32> {{ next: @Bad<N + 1> }}\nb: Bad<1>\nfn main() {{}}\n"
        ),
        format!(
            "{E}struct R<const N: u32> {{ x: [u32; N] }}\nimpl<const N: u32> R<N> {{ const BAD = 1 @/ 0 }}\nfn main() {{}}\n"
        ),
        format!(
            "{E}struct R<const N: u32> {{ x: [u32; N] }}\nimpl R<4> {{ const K = 1 }}\nimpl<const N: u32> R<N> {{ const BAD = Self::@K }}\nfn main() {{}}\n"
        ),
        format!(
            "{E}struct R<const N: u32> {{ x: [u32; N] }}\nimpl R<4> {{ const K = 1 }}\nimpl R<8> {{ const BAD = Self::@K }}\nfn main() {{}}\n"
        ),
    ]
    .into_iter()
    .collect();
    refuse_all(&exact);

    let both_refuse = [
        format!(
            "{E}struct R<const N: u32> {{ x: [u32; N] }}\nimpl<const N: u32> R<N> {{\n  const A = Self::B\n  const B = Self::A\n}}\nfn main() {{}}\n"
        ),
        format!(
            "{E}struct R<const N: u32> {{ x: [u32; N] }}\nimpl R<4> {{ const A = 1 }}\nimpl R<8> {{ const A = Self::A }}\nfn main() {{}}\n"
        ),
        format!(
            "{E}struct R<const N: u32> {{ x: [u32; N] }}\nimpl<const N: u32> R<N> {{ const BAD = missing }}\nfn main() {{}}\n"
        ),
        format!(
            "{E}struct R<const N: u32> {{ x: [u32; N] }}\nr4: R<4>\nr8: R<8>\nfn pair<const N: u32>(a: &mut R<N>, b: &mut R<N>) {{}}\nfn main() {{ cant pair(&mut r4, &mut r8) }}\n"
        ),
    ];
    for src in &both_refuse {
        let c = first_diagnostic(src);
        let s = refused_at(src);
        assert!(c.is_some(), "check accepted invalid:\n{src}");
        let at = s.unwrap_or_else(|| panic!("stage 1 accepted invalid:\n{src}"));
        assert!(at <= src.len(), "OOB offset {at} > {}:\n{src}", src.len());
    }
}

#[test]
fn stage1_generic_impl_r2_soundness_regressions() {
    let nongen_cmp = r#"edition "2027"
struct Mix { f: bool }
const A = 1
const M: Mix = Mix { f: A < 2 }
const ARR: [bool; 1] = [A < 2]
const fn make(x: u32) -> Mix {
  Mix { f: x < 4 }
}
const M2: Mix = make(2)
out: u32

fn main() {
  if M.f { out += 1 } fi M.f
  if ARR[0] { out += 2 } fi ARR[0]
  if M2.f { out += 4 } fi M2.f
}
"#;
    run_parity(nongen_cmp, 0, &[(&[0], &[]), (&[10], &[])]);

    let shadow_len_and_post_global_alias = r#"edition "2027"
struct S { a: [u32; 10] }
struct Buf<const N: u32> { a: [u32; N], tag: u32 }
a: [u32; 3]
type Buf3 = Buf<len(a)>
r: Buf<Buf3::CAP>
out: u32

impl<const N: u32> Buf<N> {
  const CAP = N
  fn touch(&mut self, dst: &mut u32) {
    for i in 0..N {
      self.a[i] += 1
      dst += self.a[i]
    }
    self.tag += Self::CAP
  }
}

fn main() {
  cant r.touch(&mut out)
  out += r.tag
}
"#;
    run_parity(
        shadow_len_and_post_global_alias,
        6,
        &[(&[0, 0], &[0; 6]), (&[2, 5], &[1, 2, 3, 4, 5, 6])],
    );

    let disjoint_specs = r#"edition "2027"
struct R<const N: u32> { x: [u32; N], v: u32 }
r4: R<4>
r8: R<8>
out: u32

impl R<4> {
  const B = 1
}

impl R<8> {
  const B = Self::A
  const A = 2
  fn add_b(&mut self, dst: &mut u32) {
    self.v += Self::B
    dst += Self::B
  }
}

impl R<4> {
  const A = Self::B
  fn add_a(&mut self, dst: &mut u32) {
    self.v += Self::A
    dst += Self::A
  }
}

fn main() {
  cant r4.add_a(&mut out)
  cant r8.add_b(&mut out)
}
"#;
    run_parity(disjoint_specs, 0, &[(&[0, 0, 0], &[]), (&[1, 2, 3], &[])]);

    let typed_impl_const_no_shadow = r#"edition "2027"
struct Ring<const N: u32> { buf: [u32; N], acc: u32 }
r: Ring<4>
out: u32

impl<const N: u32> Ring<N> {
  fn bump(&mut self) {
    self.acc += N
  }
  const r: u32 = N
}

fn drive<const M: u32>(p: &mut Ring<M>, dst: &mut u32) {
  cant p.bump()
  dst += Ring::<M>::r
}

fn main() {
  cant drive(&mut r, &mut out)
}
"#;
    run_parity(
        typed_impl_const_no_shadow,
        0,
        &[(&[0, 0], &[]), (&[3, 7], &[])],
    );

    let paren_lt_args = r#"edition "2027"
struct Grid<const R: u32, const C: u32> { cells: [u32; R * C], bias: u32 }
g: Grid<(1 < 2) + 1, 3>
out: u32

impl<const R: u32, const C: u32> Grid<R, C> {
  const CELLS = R * C
  fn bump(&mut self, dst: &mut u32) {
    for i in 0..Self::CELLS {
      self.cells[i] += 1
      dst += self.cells[i]
    }
    self.bias += R + C
  }
}

fn main() {
  cant g.bump(&mut out)
  out += Grid::<(1 < 2) + 1, 3>::CELLS
}
"#;
    run_parity(
        paren_lt_args,
        6,
        &[(&[0, 0], &[0; 6]), (&[1, 2], &[1, 2, 3, 4, 5, 6])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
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

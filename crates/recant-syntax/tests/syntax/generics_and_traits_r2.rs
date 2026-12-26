use crate::check_harness::TempDir;
use recant_ast::diag::Code;
use recant_syntax::{parse_checked, parse_file_checked};

#[test]
fn p0_1_non_named_or_secret_inherent_impl_rejected_without_panic() {
    for src in [
        "edition \"2027\"\nimpl u32 {}\nfn main() { skip }\n",
        "edition \"2027\"\nimpl [u32; 2] {}\nfn main() { skip }\n",
        "edition \"2027\"\nimpl (u32, u32) {}\nfn main() { skip }\n",
        "edition \"2027\"\nstruct S { v: u32 }\nimpl secret S {}\nfn main() { skip }\n",
    ] {
        let errs = parse_checked(src).unwrap_err();
        assert!(!errs.is_empty(), "must diagnose `{src}` cleanly");
    }
}

#[test]
fn p0_2_law_l8_secret_preserved_across_arrays_slices_and_locals() {
    let ok_src = r#"edition "2027"
struct Block<T, const N: usize> { items: [T; N] }
blk: Block<secret u32, 2>
arr: secret [u32; 2]
out: u32

fn xor_slice<T>(s: &mut [T]) {
  s[0] += 1
}

fn with_local<T>(src: &T, dst: &mut T) {
  local tmp: T = 0 {
    tmp ^= src
    dst ^= tmp
    tmp ^= src
  } delocal tmp = 0
}

fn main() {
  cant xor_slice(&mut arr[0..2])
  cant with_local(&blk.items[0], &mut blk.items[1])
  out ^= declassify(blk.items[1])
}
"#;
    parse_checked(ok_src).unwrap();

    let leak_array = r#"edition "2027"
struct Block<T, const N: usize> { items: [T; N] }
blk: Block<secret u32, 2>
out: u32
fn main() {
  out ^= blk.items[0]
}
"#;
    let errs = parse_checked(leak_array).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::SecretFlow),
        "expected SecretFlow for Block<secret u32, 2>, got {errs:?}"
    );

    let leak_slice_branch = r#"edition "2027"
arr: secret [u32; 2]
out: u32
fn check_slice<T>(s: &mut [T], dst: &mut u32) {
  if s[0] == 0 { dst += 1 }
}
fn main() {
  cant check_slice(&mut arr[0..2], &mut out)
}
"#;
    let errs = parse_checked(leak_slice_branch).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::SecretControl),
        "expected SecretControl for &[secret u32], got {errs:?}"
    );

    let leak_local_scalar = r#"edition "2027"
sec: secret u32
out: u32
fn copy_out<T>(src: &T, dst: &mut u32) {
  local tmp: T = 0 {
    tmp ^= src
    dst ^= tmp
    tmp ^= src
  } delocal tmp = 0
}
fn main() {
  cant copy_out(&sec, &mut out)
}
"#;
    let errs = parse_checked(leak_local_scalar).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::SecretFlow),
        "expected SecretFlow for local tmp: T with T = secret u32, got {errs:?}"
    );

    let leak_local_array = r#"edition "2027"
sec_arr: secret [u32; 2]
out: u32
fn copy_arr<T>(src: &T, dst: &mut u32) {
  local tmp: T {
    tmp ^= src
    dst ^= tmp[0]
    tmp ^= src
  } delocal tmp
}
fn main() {
  cant copy_arr(&sec_arr, &mut out)
}
"#;
    let errs = parse_checked(leak_local_array).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::SecretFlow),
        "expected SecretFlow for local tmp: T with T = [secret u32; 2], got {errs:?}"
    );
}

#[test]
fn p1_1_private_trait_methods_and_consts_cannot_leak_across_modules() {
    let dir = TempDir::new("p1-1-private-trait");
    dir.write(
        "lib.rc",
        r#"edition "2027"
pub struct S { v: u32 }
trait Hidden {
  const K: u32;
  fn secret_op(&mut self);
}
impl Hidden for S {
  const K: u32 = 9
  fn secret_op(&mut self) {
    self.v += Self::K
  }
}
pub fn legal_step(s: &mut S) {
  cant s.secret_op()
}
"#,
    );

    let call_leak = r#"edition "2027"
import "lib.rc"
s: S
fn main() {
  cant s.secret_op()
}
"#;
    let p_call = dir.write("call_leak.rc", call_leak);
    let errs = parse_file_checked(&p_call, call_leak).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::PrivateItem),
        "expected PrivateItem on private trait method call, got {errs:?}"
    );

    let const_leak = r#"edition "2027"
import "lib.rc"
x: u32
fn main() {
  x += S::K
}
"#;
    let p_const = dir.write("const_leak.rc", const_leak);
    let errs = parse_file_checked(&p_const, const_leak).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::PrivateItem),
        "expected PrivateItem on private trait assoc const, got {errs:?}"
    );

    let own_trait_ok = r#"edition "2027"
import "lib.rc"
trait OwnOp {
  fn secret_op(&mut self);
}
s: S
impl OwnOp for S {
  fn secret_op(&mut self) {
    self.v += 1
  }
}
fn main() {
  cant s.secret_op()
  cant legal_step(&mut s)
}
"#;
    let p_own = dir.write("own_trait_ok.rc", own_trait_ok);
    parse_file_checked(&p_own, own_trait_ok).unwrap();
}

#[test]
fn p1_2_type_parameters_shadow_private_and_exported_items_cleanly() {
    let dir = TempDir::new("p1-2-type-param-shadow");
    dir.write(
        "lib.rc",
        r#"edition "2027"
struct T { v: u32 }
pub trait Step {
  const DELTA: u32;
  fn step(&mut self);
}
pub fn id<T>(x: &mut T) {
  skip
}
"#,
    );
    dir.write(
        "pub_t.rc",
        r#"edition "2027"
pub struct T { v: u32 }
pub struct Boxed<T> { val: T }
"#,
    );

    let main_flat = r#"edition "2027"
import "lib.rc"
struct Counter { n: u32 }
c: Counter
total: u32
impl Step for Counter {
  const DELTA: u32 = 2
  fn step(&mut self) { self.n += Self::DELTA }
}
fn local_id<T>(x: &mut T) {
  skip
}
fn use_step<T: Step>(x: &mut T, out: &mut u32) {
  cant x.step()
  out += T::DELTA
}
fn main() {
  cant id(&mut c)
  cant local_id(&mut c)
  cant use_step(&mut c, &mut total)
}
"#;
    let p_flat = dir.write("main_flat.rc", main_flat);
    parse_file_checked(&p_flat, main_flat).unwrap();

    let main_alias = r#"edition "2027"
import "pub_t.rc" as lib
b: lib::Boxed<u64>
fn main() {
  b.val += 1
}
"#;
    let p_alias = dir.write("main_alias.rc", main_alias);
    parse_file_checked(&p_alias, main_alias).unwrap();
}

#[test]
fn p1_3_trait_only_imported_library_modules_parse_cleanly() {
    let dir = TempDir::new("p1-3-trait-only-lib");
    dir.write(
        "trait_only.rc",
        r#"edition "2027"
pub trait Step {
  const DELTA: u32;
  #[budget(erased_bits <= 0)]
  fn step(&mut self);
}
"#,
    );
    let main_src = r#"edition "2027"
import "trait_only.rc"
struct S { v: u32 }
s: S
impl Step for S {
  const DELTA: u32 = 3
  fn step(&mut self) { self.v += Self::DELTA }
}
fn main() {
  cant s.step()
}
"#;
    let p = dir.write("main.rc", main_src);
    parse_file_checked(&p, main_src).unwrap();
}

#[test]
fn p1_4_edition_2026_multiline_impl_comparison_stays_valid() {
    let src = "edition \"2026\"\nu32 impl\nu32 y\nprocedure main\n  if\n    impl < 5\n  then\n    y += 1\n  fi\n    impl < 5\n";
    parse_checked(src).unwrap();
}

#[test]
fn p1_5_type_scope_impl_methods_nested_fields_local_isolation_and_match_payloads() {
    let src = r#"edition "2027"
trait Step {
  fn step(&mut self);
}
struct AddStep { value: u32 }
struct Pair<T> { a: T, b: T }
struct Outer { a: AddStep }
enum Choice<T> { Empty, Value(T) }

outer: Outer
other: AddStep
pair: Pair<AddStep>
choice: Choice<AddStep>
flag: u32

impl Step for AddStep {
  fn step(&mut self) {
    self.value += 1
  }
}

impl Outer {
  fn go(&mut self, x: &mut AddStep) {
    cant self.a.step()
    cant x.step()
  }
}

impl<T: Step> Pair<T> {
  fn step_both(&mut self) {
    cant self.a.step()
    cant self.b.step()
  }
}

fn main() {
  cant outer.go(&mut other)
  cant pair.step_both()
  local p: Pair<AddStep> {
    cant p.a.step()
    recant p.a.step()
  } delocal p
  if flag == 0 {
    local tmp: AddStep {
      cant tmp.step()
      recant tmp.step()
    } delocal tmp
  } else {
    local tmp: Pair<AddStep> {
      cant tmp.step_both()
      recant tmp.step_both()
    } delocal tmp
  }
  match choice {
    Choice::Empty => {},
    Choice::Value(v) => { cant v.step() },
  }
}
"#;
    parse_checked(src).unwrap();
}

#[test]
fn p1_6_trait_targeted_const_struct_callers_and_generic_trait_impl_methods() {
    let src = r#"edition "2027"
trait Step {
  const DELTA: u32;
  fn step(&mut self);
}
trait Combine {
  fn mix<U: Step>(&mut self, other: &mut U);
}
struct AddStep { value: u32 }
struct XorStep { value: u32 }
struct Ring<const N: usize> { buf: [u32; N] }
struct Outer<const N: usize> { ring: Ring<N> }
struct Pair<T> { a: T, b: T }

adder: AddStep
xorer: XorStep
ring: Ring<2>
outer: Outer<2>
pair: Pair<u32>

impl Step for AddStep {
  const DELTA: u32 = 3
  fn step(&mut self) { self.value += Self::DELTA }
}

impl Step for XorStep {
  const DELTA: u32 = 5
  fn step(&mut self) { self.value ^= Self::DELTA }
}

impl<const N: usize> Step for Ring<N> {
  const DELTA: u32 = N
  fn step(&mut self) { self.buf[0] += Self::DELTA }
}

impl Combine for AddStep {
  fn mix<U: Step>(&mut self, other: &mut U) {
    cant other.step()
    self.value += U::DELTA
  }
}

impl<T> Pair<T> {
  fn zip<U: Step>(&mut self, other: &mut U) {
    cant other.step()
  }
}

fn bump_ring<const N: usize>(r: &mut Ring<N>) {
  cant r.step()
}

fn bump_outer<const N: usize>(o: &mut Outer<N>) {
  cant o.ring.step()
}

fn main() {
  cant bump_ring(&mut ring)
  cant bump_outer(&mut outer)
  cant adder.mix(&mut xorer)
  cant pair.zip(&mut adder)
}
"#;
    parse_checked(src).unwrap();
}

#[test]
fn p1_7_mixed_const_param_validation_and_lhs_place_refusal() {
    let lhs_write = r#"edition "2027"
x: u32
fn bad<T, const N: usize>(v: &mut T) {
  N += 1
}
fn main() {
  cant bad::<u32, 4>(&mut x)
}
"#;
    let errs = parse_checked(lhs_write).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::InvalidConst),
        "expected InvalidConst for LHS write to const param, got {errs:?}"
    );

    let shadow = r#"edition "2027"
x: u32
fn bad<T, const N: usize>(v: &mut T) {
  local N: u32 = 0 {
    skip
  } delocal N = 0
}
fn main() {
  cant bad::<u32, 4>(&mut x)
}
"#;
    let errs = parse_checked(shadow).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::Shadow),
        "expected Shadow for local shadowing const param, got {errs:?}"
    );
}

#[test]
fn p1_8_angle_splitter_preserves_right_shifts_in_comma_lists() {
    let src = r#"edition "2027"
const fn take2(a: bool, b: bool) -> u32 {
  if a && b { return 1 }
  return 0
}
const A: [bool; 2] = [1 < 2, 1 < 8 >> (1)]
const B: u32 = take2(1 < 2, 1 < 8 >> (1))
const C: [bool; 2] = [1 < 2, 1 < 8 >>
  1]
x: u32
fn main() {
  x += B
  if A[0] && A[1] && C[0] && C[1] { x += 1 }
}
"#;
    parse_checked(src).unwrap();
}

#[test]
fn p2_1_to_p2_4_and_p3_2_mangling_unconstrained_dims_param_traits_and_receiver_secret() {
    let ok_mangling_and_dims = r#"edition "2027"
trait Foo_u32 { fn a(&mut self); }
trait Foo<T> { fn a(&mut self); }
trait Conv<A, B> { fn c(&mut self); }
trait Fixed<const N: usize> { fn push(&mut self, buf: &mut [u32; N]); }
trait Tag { const fn id() -> u32; }
trait Step { fn step(&mut self); }

struct S { v: u32 }
struct A_B { v: u32 }
struct A { v: u32 }
struct B_C { v: u32 }
struct C { v: u32 }
struct arr_u32_2 { v: u32 }
struct Pair<T> { a: T, b: T }
struct Padded<T, const N: usize> { items: [T; N + 1] }

s: S
a_val: A
buf: [u32; 2]
arr_s: arr_u32_2
pad: Padded<u32, 3>
out: u32

impl Foo_u32 for S { fn a(&mut self) { self.v += 1 } }
impl Foo<u32> for S { fn a(&mut self) { self.v += 2 } }
impl Conv<A_B, C> for S { fn c(&mut self) { self.v += 1 } }
impl Conv<A, B_C> for S { fn c(&mut self) { self.v += 2 } }
impl<X> Conv<Pair<X>, u32> for A { fn c(&mut self) { self.v += 3 } }
impl<const M: usize> Fixed<M> for S { fn push(&mut self, b: &mut [u32; M]) { self.v += b[0] } }
impl Tag for S { const fn id() -> u32 { return 42 } }
impl Step for [u32; 2] { fn step(&mut self) { self[0] += 1 } }
impl Step for arr_u32_2 { fn step(&mut self) { self.v += 1 } }

fn use_conv<T: Conv<U, u32>, U>(x: &mut T) {
  cant T::c(x)
}

fn main() {
  cant Foo_u32::a(&mut s)
  cant use_conv::<A, Pair<u32>>(&mut a_val)
  cant buf.step()
  cant arr_s.step()
  pad.items[3] += 1
  out += S::id()
}
"#;
    parse_checked(ok_mangling_and_dims).unwrap();

    let unconstrained_inherent = r#"edition "2027"
struct Pair<T> { a: T, b: T }
impl<T, U> Pair<T> {
  fn bump(&mut self) { skip }
}
fn main() { skip }
"#;
    let errs = parse_checked(unconstrained_inherent).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::GenericArity),
        "expected GenericArity for unconstrained inherent impl param, got {errs:?}"
    );

    let unconstrained_trait = r#"edition "2027"
trait Step { fn step(&mut self); }
struct Wrap<T> { v: T }
impl<T, U> Step for Wrap<T> {
  fn step(&mut self) { skip }
}
fn main() { skip }
"#;
    let errs = parse_checked(unconstrained_trait).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::GenericArity),
        "expected GenericArity for unconstrained trait impl param, got {errs:?}"
    );

    let ambiguous_const_fn = r#"edition "2027"
trait TagA { const fn id() -> u32; }
trait TagB { const fn id() -> u32; }
struct S { v: u32 }
x: u32
impl TagA for S { const fn id() -> u32 { return 1 } }
impl TagB for S { const fn id() -> u32 { return 2 } }
fn pick<T: TagA + TagB>(dst: &mut u32) {
  dst += T::id()
}
fn main() {
  cant pick::<S>(&mut x)
}
"#;
    let errs = parse_checked(ambiguous_const_fn).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::GenericArity),
        "expected GenericArity for ambiguous trait const fn, got {errs:?}"
    );

    let dup_secret_recv = r#"edition "2027"
trait Step { fn step(&mut self); }
struct S { v: u32 }
impl Step for S {
  fn step(&mut secret secret self) { skip }
}
fn main() { skip }
"#;
    let errs = parse_checked(dup_secret_recv).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::Syntax),
        "expected Syntax for duplicate secret on trait receiver, got {errs:?}"
    );
}

#[test]
fn r3_p0_1_law_l8_secret_preserved_in_tuple_arrays_struct_and_local() {
    let ok_src = r#"edition "2027"
struct Wrap<T> { pair: ([T; 2], u32) }
w: Wrap<secret u32>
sec: secret u32
out: u32

fn use_local<T>(src: &T, dst: &mut u32) {
  local p: ([T; 2], u32) {
    p.0[0] ^= src
    p.1 += 1
    dst += p.1
    p.1 -= 1
    p.0[0] ^= src
  } delocal p
}

fn main() {
  out += w.pair.1
  out ^= declassify(w.pair.0[0])
  cant use_local(&sec, &mut out)
}
"#;
    parse_checked(ok_src).unwrap();

    let leak_struct_flow = r#"edition "2027"
struct Wrap<T> { pair: ([T; 2], u32) }
w: Wrap<secret u32>
out: u32
fn main() {
  out ^= w.pair.0[0]
}
"#;
    let errs = parse_checked(leak_struct_flow).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::SecretFlow),
        "expected SecretFlow for Wrap<secret u32>.pair.0[0], got {errs:?}"
    );

    let leak_struct_branch = r#"edition "2027"
struct Wrap<T> { pair: ([T; 2], u32) }
w: Wrap<secret u32>
out: u32
fn main() {
  if w.pair.0[0] == 0 { out += 1 }
}
"#;
    let errs = parse_checked(leak_struct_branch).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::SecretControl),
        "expected SecretControl for Wrap<secret u32>.pair.0[0], got {errs:?}"
    );

    let leak_local_flow = r#"edition "2027"
sec: secret u32
out: u32
fn leak_tuple<T>(src: &T, dst: &mut u32) {
  local p: ([T; 2], u32) {
    p.0[0] ^= src
    dst ^= p.0[0]
    p.0[0] ^= src
  } delocal p
}
fn main() {
  cant leak_tuple(&sec, &mut out)
}
"#;
    let errs = parse_checked(leak_local_flow).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::SecretFlow),
        "expected SecretFlow for local p: ([T; 2], u32) with T = secret u32, got {errs:?}"
    );

    let leak_local_branch = r#"edition "2027"
sec: secret u32
out: u32
fn branch_tuple<T>(src: &T, dst: &mut u32) {
  local p: ([T; 2], u32) {
    p.0[0] ^= src
    if p.0[0] == 0 { dst += 1 }
    p.0[0] ^= src
  } delocal p
}
fn main() {
  cant branch_tuple(&sec, &mut out)
}
"#;
    let errs = parse_checked(leak_local_branch).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::SecretControl),
        "expected SecretControl for local p: ([T; 2], u32) with T = secret u32, got {errs:?}"
    );
}

#[test]
fn r3_p1_1_first_use_generic_locals_and_params_without_global_decls() {
    let src = r#"edition "2027"
trait Step {
  fn step(&mut self);
}
struct AddStep { value: u32 }
struct Pair<T> { a: T, b: T }
enum Choice<T> { Empty, Value(T) }

adder: AddStep
out: u32

impl Step for AddStep {
  fn step(&mut self) { self.value += 1 }
}

impl<T> Pair<T> {
  fn zip<U: Step>(&mut self, other: &mut U) {
    cant other.step()
  }
}

fn handle_choice_param(c: &mut Choice<u32>, dst: &mut u32) {
  match c {
    Choice::Empty => {},
    Choice::Value(v) => { dst ^= v },
  }
}

fn handle_pair_param(p: &mut Pair<u64>, a: &mut AddStep) {
  cant p.zip(a)
}

fn main() {
  local c_step: Choice<AddStep> {
    match c_step {
      Choice::Empty => {},
      Choice::Value(v) => {
        cant v.step()
        recant v.step()
      },
    }
  } delocal c_step

  local c_u32: Choice<u32> {
    cant handle_choice_param(&mut c_u32, &mut out)
    recant handle_choice_param(&mut c_u32, &mut out)
  } delocal c_u32

  local p_u32: Pair<u32> {
    cant p_u32.zip(&mut adder)
    recant p_u32.zip(&mut adder)
  } delocal p_u32

  local p_u64: Pair<u64> {
    cant handle_pair_param(&mut p_u64, &mut adder)
    recant handle_pair_param(&mut p_u64, &mut adder)
  } delocal p_u64
}
"#;
    parse_checked(src).unwrap();
}

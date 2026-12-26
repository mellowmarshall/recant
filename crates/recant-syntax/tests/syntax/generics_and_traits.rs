use crate::check_harness::TempDir;
use recant_ast::diag::Code;
use recant_syntax::{parse_checked, parse_file_checked};

#[test]
fn generic_structs_enums_nested_arrays_and_mixed_const() {
    let src = r#"edition "2027"
struct Pair<T> { a: T, b: T }
struct Entry<K, V> { key: K, val: V }
struct Block<T, const N: usize> { items: [T; N] }
enum Choice<T> { Empty, Value(T) }

p32: Pair<u32>
p64: Pair<u64>
entry: Entry<u32, u64>
nested: Pair<Pair<u32>>
arr_pair: Pair<[u32; 4]>
blk: Block<u32, 3>
choice_u32: Choice<u32>
choice_pair: Choice<Pair<u32>>
out: u32

const fn scalar_bits<T>() -> u32 {
  return T::BITS
}

impl<T> Pair<T> {
  fn swap_fields(&mut self) {
    self.a <=> self.b
  }
}

impl<K, V> Entry<K, V> {
  fn touch(&mut self) {
    skip
  }
}

impl<T, const N: usize> Block<T, N> {
  fn reverse_ends(&mut self) {
    self.items[0] <=> self.items[N - 1]
  }
}

fn swap_any<T>(p: &mut Pair<T>) {
  cant p.swap_fields()
}

fn main() {
  cant swap_any(&mut p32)
  cant swap_any(&mut p64)
  cant swap_any(&mut nested)
  cant entry.touch()
  cant arr_pair.swap_fields()
  cant blk.reverse_ends()
  match choice_u32 {
    Choice::Empty => {},
    Choice::Value(v) => { out += v },
  }
  match choice_pair {
    Choice::Empty => {},
    Choice::Value(p) => { out += p.a },
  }
  out += scalar_bits::<u32>()
  out += scalar_bits::<u64>()
}
"#;
    parse_checked(src).unwrap();
}

#[test]
fn traits_impls_bounds_associated_consts_and_defaults() {
    let src = r#"edition "2027"
trait Step {
  const DELTA: u32;
  fn step(&mut self);
  fn step_twice(&mut self) {
    cant self.step()
    cant self.step()
  }
}

trait Tag {
  const ID: u32;
  const fn tag_id() -> u32;
}

struct AddStep { value: u32 }
struct XorStep { value: u32 }
struct Ring<const N: usize> { buf: [u32; N] }
struct Wrap<T> { inner: T }

adder: AddStep
xorer: XorStep
ring: Ring<2>
wrapped: Wrap<AddStep>
raw: u32
acc: u32

impl Step for AddStep {
  const DELTA: u32 = 3
  fn step(&mut self) {
    self.value += Self::DELTA
  }
}

impl Tag for AddStep {
  const ID: u32 = 11
  const fn tag_id() -> u32 {
    return 11
  }
}

impl Step for XorStep {
  const DELTA: u32 = 5
  fn step(&mut self) {
    self.value ^= Self::DELTA
  }
}

impl Step for u32 {
  const DELTA: u32 = 1
  fn step(&mut self) {
    self += Self::DELTA
  }
}

impl<const N: usize> Step for Ring<N> {
  const DELTA: u32 = N
  fn step(&mut self) {
    self.buf[0] += Self::DELTA
  }
}

impl<T: Step> Step for Wrap<T> {
  const DELTA: u32 = T::DELTA
  fn step(&mut self) {
    cant self.inner.step()
  }
}

fn run_twice<T: Step>(target: &mut T, total: &mut u32) {
  cant target.step_twice()
  total += T::DELTA
}

fn run_tagged<T: Step + Tag>(target: &mut T, total: &mut u32) {
  cant target.step()
  total += T::DELTA + T::ID + T::tag_id()
}

fn main() {
  cant run_twice(&mut adder, &mut acc)
  cant run_twice::<XorStep>(&mut xorer, &mut acc)
  cant run_twice(&mut ring, &mut acc)
  cant run_twice(&mut wrapped, &mut acc)
  cant run_twice(&mut raw, &mut acc)
  cant run_tagged(&mut adder, &mut acc)
  acc += AddStep::DELTA
}
"#;
    parse_checked(src).unwrap();
}

#[test]
fn cross_module_pub_trait_visibility_and_effects() {
    let dir = TempDir::new("generics-traits-vis");
    dir.write(
        "lib.rc",
        r#"edition "2027"
pub trait Step {
  const DELTA: u32;
  fn step(&mut self) needs [] fails [];
}

trait SecretStep {
  fn bump(&mut self);
}

pub struct Boxed<T> { value: T }

impl<T> Boxed<T> {
  pub fn touch(&mut self) {
    skip
  }
  fn private_touch(&mut self) {
    skip
  }
}

pub fn apply_twice<T: Step>(target: &mut T, out: &mut u32) needs [] fails [] {
  cant target.step()
  cant target.step()
  out += T::DELTA
}
"#,
    );

    let ok_flat = r#"edition "2027"
import "lib.rc"
struct Local { n: u32 }
loc: Local
bx: Boxed<u32>
total: u32
impl Step for Local {
  const DELTA: u32 = 4
  fn step(&mut self) needs [] fails [] {
    self.n += Self::DELTA
  }
}
fn main() needs [] fails [] {
  cant apply_twice(&mut loc, &mut total)
  cant bx.touch()
}
"#;
    let p_flat = dir.write("ok_flat.rc", ok_flat);
    parse_file_checked(&p_flat, ok_flat).unwrap();

    let ok_alias = r#"edition "2027"
import "lib.rc" as lib
struct Local { n: u32 }
loc: Local
bx: lib::Boxed<u32>
total: u32
impl lib::Step for Local {
  const DELTA: u32 = 4
  fn step(&mut self) needs [] fails [] {
    self.n += Self::DELTA
  }
}
fn main() needs [] fails [] {
  cant lib::apply_twice(&mut loc, &mut total)
  cant bx.touch()
}
"#;
    let p_alias = dir.write("ok_alias.rc", ok_alias);
    parse_file_checked(&p_alias, ok_alias).unwrap();

    let priv_bound = r#"edition "2027"
import "lib.rc"
fn bad<T: SecretStep>(x: &mut T) { cant x.bump() }
fn main() { skip }
"#;
    let p_priv_bound = dir.write("priv_bound.rc", priv_bound);
    let errs = parse_file_checked(&p_priv_bound, priv_bound).unwrap_err();
    assert!(errs.iter().any(|d| d.code == Code::PrivateItem), "{errs:?}");

    let priv_impl = r#"edition "2027"
import "lib.rc"
struct Local { n: u32 }
impl SecretStep for Local { fn bump(&mut self) { self.n += 1 } }
fn main() { skip }
"#;
    let p_priv_impl = dir.write("priv_impl.rc", priv_impl);
    let errs = parse_file_checked(&p_priv_impl, priv_impl).unwrap_err();
    assert!(errs.iter().any(|d| d.code == Code::PrivateItem), "{errs:?}");

    let priv_method = r#"edition "2027"
import "lib.rc"
bx: Boxed<u32>
fn main() { cant bx.private_touch() }
"#;
    let p_priv_method = dir.write("priv_method.rc", priv_method);
    let errs = parse_file_checked(&p_priv_method, priv_method).unwrap_err();
    assert!(errs.iter().any(|d| d.code == Code::PrivateItem), "{errs:?}");

    let narrower_effect_ok = r#"edition "2027"
trait Work {
  fn work(&mut self) needs [Memory] fails [Bounds];
}
struct Pure { v: u32 }
p: Pure
impl Work for Pure {
  fn work(&mut self) needs [] fails [] {
    self.v += 1
  }
}
fn main() { cant p.work() }
"#;
    parse_checked(narrower_effect_ok).unwrap();

    let wider_effect_err = r#"edition "2027"
trait Pure {
  fn work(&mut self) needs [] fails [];
}
struct S { v: u32 }
s: S
impl Pure for S {
  fn work(&mut self) needs [Burn] fails [] {
    burn self.v
  }
}
fn main() { cant s.work() }
"#;
    let errs = parse_checked(wider_effect_err).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::TraitMismatch),
        "{errs:?}"
    );

    let implicit_body_effect_err = r#"edition "2027"
trait Pure {
  fn work(&mut self) needs [] fails [];
}
struct S { v: u32 }
s: S
impl Pure for S {
  fn work(&mut self) {
    burn self.v
  }
}
fn main() { cant s.work() }
"#;
    let errs = parse_checked(implicit_body_effect_err).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::UndeclaredCapability),
        "{errs:?}"
    );

    let caller_effect_err = r#"edition "2027"
trait Burner {
  fn erase(&mut self) needs [Burn] fails [];
}
struct S { v: u32 }
s: S
impl Burner for S {
  fn erase(&mut self) needs [Burn] fails [] {
    burn self.v
  }
}
fn call_erase<T: Burner>(x: &mut T) needs [] fails [] {
  cant x.erase()
}
fn main() { cant call_erase(&mut s) }
"#;
    let errs = parse_checked(caller_effect_err).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::UndeclaredCapability),
        "{errs:?}"
    );
}

#[test]
fn trait_negative_diagnostics() {
    let cases: &[(&str, Code, &str)] = &[
        (
            "unknown-trait-impl",
            Code::UnknownTrait,
            r#"edition "2027"
struct S { v: u32 }
impl Missing for S {}
fn main() { skip }
"#,
        ),
        (
            "unknown-trait-bound",
            Code::UnknownTrait,
            r#"edition "2027"
fn f<T: Missing>(x: &mut T) { skip }
fn main() { skip }
"#,
        ),
        (
            "missing-method",
            Code::MissingTraitItem,
            r#"edition "2027"
trait Step {
  const DELTA: u32;
  fn step(&mut self);
}
struct S { v: u32 }
impl Step for S {
  const DELTA: u32 = 1
}
fn main() { skip }
"#,
        ),
        (
            "missing-const",
            Code::MissingTraitItem,
            r#"edition "2027"
trait Step {
  const DELTA: u32;
  fn step(&mut self);
}
struct S { v: u32 }
impl Step for S {
  fn step(&mut self) { self.v += 1 }
}
fn main() { skip }
"#,
        ),
        (
            "extra-item",
            Code::MissingTraitItem,
            r#"edition "2027"
trait Step {
  fn step(&mut self);
}
struct S { v: u32 }
impl Step for S {
  fn step(&mut self) { self.v += 1 }
  fn bonus(&mut self) { self.v += 2 }
}
fn main() { skip }
"#,
        ),
        (
            "borrow-mismatch",
            Code::TraitMismatch,
            r#"edition "2027"
trait Step {
  fn step(&mut self);
}
struct S { v: u32 }
impl Step for S {
  fn step(&self) { skip }
}
fn main() { skip }
"#,
        ),
        (
            "param-type-mismatch",
            Code::TraitMismatch,
            r#"edition "2027"
trait Step {
  fn step(&mut self, n: &u32);
}
struct S { v: u32 }
impl Step for S {
  fn step(&mut self, n: &u64) { skip }
}
fn main() { skip }
"#,
        ),
        (
            "const-type-mismatch",
            Code::TraitMismatch,
            r#"edition "2027"
trait Step {
  const DELTA: u32;
}
struct S { v: u32 }
impl Step for S {
  const DELTA: u64 = 1
}
fn main() { skip }
"#,
        ),
        (
            "const-fn-ret-mismatch",
            Code::TraitMismatch,
            r#"edition "2027"
trait Tag {
  const fn id() -> u32;
}
struct S { v: u32 }
impl Tag for S {
  const fn id() -> u64 { return 1 }
}
fn main() { skip }
"#,
        ),
        (
            "duplicate-impl",
            Code::DuplicateTraitImpl,
            r#"edition "2027"
trait Step { fn step(&mut self); }
struct S { v: u32 }
impl Step for S { fn step(&mut self) { self.v += 1 } }
impl Step for S { fn step(&mut self) { self.v += 2 } }
fn main() { skip }
"#,
        ),
        (
            "overlapping-generic-impl",
            Code::DuplicateTraitImpl,
            r#"edition "2027"
trait Step { fn step(&mut self); }
struct Wrap<T> { v: T }
impl<T> Step for Wrap<T> { fn step(&mut self) { skip } }
impl Step for Wrap<u32> { fn step(&mut self) { self.v += 1 } }
fn main() { skip }
"#,
        ),
        (
            "unsatisfied-bound",
            Code::GenericBound,
            r#"edition "2027"
trait Step { fn step(&mut self); }
struct Plain { v: u32 }
p: Plain
fn go<T: Step>(x: &mut T) { cant x.step() }
fn main() { cant go(&mut p) }
"#,
        ),
    ];

    for (tag, want, src) in cases {
        let errs = parse_checked(src).unwrap_err();
        assert!(
            errs.iter().any(|d| d.code == *want),
            "{tag}: expected {want:?}, got {errs:?}"
        );
    }
}

#[test]
fn generic_arity_and_recursion_limits() {
    let arity_cases: &[(&str, &str)] = &[
        (
            "wrong-struct-arity",
            r#"edition "2027"
struct Pair<T> { a: T, b: T }
p: Pair<u32, u64>
fn main() { skip }
"#,
        ),
        (
            "missing-struct-args",
            r#"edition "2027"
struct Pair<T> { a: T, b: T }
p: Pair
fn main() { skip }
"#,
        ),
        (
            "const-in-type-slot",
            r#"edition "2027"
struct Pair<T> { a: T, b: T }
p: Pair<4>
fn main() { skip }
"#,
        ),
        (
            "type-in-const-slot",
            r#"edition "2027"
struct Block<T, const N: usize> { items: [T; N] }
b: Block<u32, u32>
fn main() { skip }
"#,
        ),
        (
            "unresolved-type-param",
            r#"edition "2027"
x: u32
fn ghost<T>(v: &mut u32) { v += 1 }
fn main() { cant ghost(&mut x) }
"#,
        ),
        (
            "conflicting-inferred-type",
            r#"edition "2027"
a: u32
b: u64
fn same<T>(x: &mut T, y: &mut T) { skip }
fn main() { cant same(&mut a, &mut b) }
"#,
        ),
        (
            "generic-main",
            r#"edition "2027"
fn main<T>() { skip }
"#,
        ),
    ];

    for (tag, src) in arity_cases {
        let errs = parse_checked(src).unwrap_err();
        assert!(
            errs.iter().any(|d| d.code == Code::GenericArity),
            "{tag}: expected GenericArity, got {errs:?}"
        );
    }

    let recursion_cases: &[(&str, &str)] = &[
        (
            "direct-cyclic-struct",
            r#"edition "2027"
struct Node<T> { next: Node<T> }
n: Node<u32>
fn main() { skip }
"#,
        ),
        (
            "growing-cyclic-struct",
            r#"edition "2027"
struct Pair<T> { a: T, b: T }
struct Grow<T> { next: Grow<Pair<T>> }
g: Grow<u32>
fn main() { skip }
"#,
        ),
        (
            "polymorphic-recursion-depth-cap",
            r#"edition "2027"
struct Pair<T> { a: T, b: T }
x: u32
fn boom<T>(v: &mut T) {
  local p: Pair<T> {
    cant boom(&mut p)
    recant boom(&mut p)
  } delocal p
}
fn main() { cant boom(&mut x) }
"#,
        ),
    ];

    for (tag, src) in recursion_cases {
        let errs = parse_checked(src).unwrap_err();
        assert!(
            errs.iter().any(|d| d.code == Code::GenericRecursion),
            "{tag}: expected GenericRecursion, got {errs:?}"
        );
    }
}

#[test]
fn edition_2026_refuses_traits_and_generics_while_preserving_identifiers() {
    let legacy_ident = "edition \"2026\"\ntrait\nprocedure main\n  trait += 1\n";
    parse_checked(legacy_ident).unwrap();

    let rejected = [
        "edition \"2026\"\ntrait Step {\n  fn step(&mut self);\n}\nprocedure main\n  skip\n",
        "edition \"2026\"\npub trait Step {}\nprocedure main\n  skip\n",
        "edition \"2026\"\nstruct Pair<T> { T a, T b }\nprocedure main\n  skip\n",
        "edition \"2026\"\nenum Maybe<T> { None, Some(T) }\nprocedure main\n  skip\n",
        "edition \"2026\"\nprocedure id<T>(x)\n  skip\nprocedure main\n  skip\n",
        "edition \"2026\"\nimpl Step for Pair {}\nprocedure main\n  skip\n",
    ];
    for src in rejected {
        let errs = parse_checked(src).unwrap_err();
        assert!(
            errs.iter().any(|d| d.message.contains("2027")),
            "expected edition 2027 refusal for `{src}`, got {errs:?}"
        );
    }
}

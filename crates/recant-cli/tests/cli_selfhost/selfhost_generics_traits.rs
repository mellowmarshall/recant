use crate::cgen_helpers::width;
use crate::selfhost::{Main, root, run, stage1};
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_generics_traits_neg::{ModDir, file_run_parity};
use crate::selfhost_impl::run_parity;
use crate::support::{Temp, csv, recant};
use recant_cli::exit::Exit;

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_compiles_ed2027_generics_and_traits_spec_and_matches_runs() {
    let spec = root().join("spec/lang/ed2027/generics_and_traits.rc");
    let src = std::fs::read_to_string(&spec).expect("read spec file");
    file_run_parity(
        &spec,
        &src,
        &[vec![0; 14], vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0, 0, 0, 0]],
    );

    for fail_print in [
        "edition \"2027\"\nstruct Pair<T> { a: T, b: T }\np: Pair<u32>\nfn main() { p.a += 1 }\n",
        "edition \"2027\"\ntrait Step { fn step(&mut self); }\nstruct S { v: u32 }\ns: S\nimpl Step for S { fn step(&mut self) { self.v += 1 } }\nfn main() { cant s.step() }\n",
    ] {
        let f = Temp::with("print_refuse_w46.rc", fail_print);
        let o = run(stage1(Main::Print), f.path());
        assert_ne!(o.status.code(), Some(0), "{fail_print}");
        assert!(
            o.stdout.starts_with(b"refused "),
            "{}",
            String::from_utf8_lossy(&o.stdout)
        );
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_monomorphizes_generic_structs_enums_mixed_and_const_fns() {
    let src = r#"edition "2027"
struct Pair<T> { a: T, b: T }
struct Entry<K, V> { key: K, val: V }
struct Block<T, const N: usize> { items: [T; N] }
struct Padded<T, const N: usize> { items: [T; N + 1] }
enum Choice<T> { Empty, Value(T) }

p32: Pair<u32>
p64: Pair<u64>
entry: Entry<u32, u64>
nested: Pair<Pair<u32>>
blk: Block<u32, 3>
pad: Padded<u32, 3>
choice_u32: Choice<u32>
choice_u64: Choice<u64>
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
  cant blk.reverse_ends()
  pad.items[3] += 1
  match choice_u32 {
    Choice::Empty => {},
    Choice::Value(v) => { out += v },
  }
  match choice_u64 {
    Choice::Empty => {},
    Choice::Value(v) => { skip },
  }
  out += scalar_bits::<u32>()
  out += scalar_bits::<u64>()
}
"#;
    run_parity(
        src,
        7,
        &[
            (&[0; 21], &[0; 7]),
            (
                &[
                    3, 7, 1, 0, 2, 0, 5, 9, 0, 1, 2, 3, 4, 1, 11, 0, 0, 0, 0, 0, 0,
                ],
                &[10, 20, 30, 1, 2, 3, 4],
            ),
        ],
    );

    let arr_pair_src = "edition \"2027\"\nstruct Pair<T> { a: T, b: T }\narr_pair: Pair<[u32; 4]>\nimpl<T> Pair<T> { fn swap_fields(&mut self) { self.a <=> self.b } }\nfn main() { cant arr_pair.swap_fields() }\n";
    let f = Temp::with("arr_pair_w46.rc", arr_pair_src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{}", chk.err);
    let part = emitted(f.path()).expect("stage 1 accepts Pair<[u32; 4]>");
    let bin = native(&part);
    let mem = [1u32, 2, 3, 4, 5, 6, 7, 8];
    let mut s1_in = vec![0u32; width(&part) - mem.len()];
    s1_in.extend_from_slice(&mem);
    let (code, got) = exec(bin.bin.path(), &["--store", &csv(&s1_in)]);
    assert_eq!(code, Some(0), "{got}");
    let tail_words = |s: &str, k: usize| -> Vec<String> {
        let all: Vec<String> = s
            .trim()
            .trim_matches(['[', ']'])
            .split(',')
            .map(|x| x.trim().to_owned())
            .collect();
        all[all.len() - k..].to_vec()
    };
    let mut r_in = vec![0u32; 1];
    r_in.extend_from_slice(&mem);
    let r = recant(&[
        "run".as_ref(),
        f.path().as_os_str(),
        "--store".as_ref(),
        csv(&r_in).as_ref(),
    ]);
    assert_eq!(r.code, Exit::Ok, "{}", r.err);
    assert_eq!(tail_words(&got, mem.len()), tail_words(&r.out, mem.len()));
    let end = got.replace("] m [", ",").replace(['[', ']', ' '], "");
    let (bcode, back) = exec(bin.bin.path(), &["--backward", "--store", &end]);
    assert_eq!(bcode, Some(0), "{back}");
    assert_eq!(
        tail_words(&back, mem.len()),
        mem.iter().map(u32::to_string).collect::<Vec<_>>()
    );

    let param_cfn_src = r#"edition "2027"
trait Tag {
  const fn bump(a: u32) -> u32;
}
struct S { v: u32 }
x: u32
const fn id<T>(v: T) -> T {
  return v
}
const fn add_bits<T>(k: u32) -> u32 {
  return T::BITS + k
}
impl Tag for S {
  const fn bump(a: u32) -> u32 {
    return a + 3
  }
}
fn add_tagged<T: Tag>(o: &mut u32) {
  o += T::bump(4)
}
fn main() {
  x += id::<u32>(7)
  x += add_bits::<u32>(5)
  x += S::bump(2)
  cant add_tagged::<S>(&mut x)
}
"#;
    run_parity(param_cfn_src, 0, &[(&[0], &[]), (&[11], &[])]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_lowers_static_traits_defaults_bounds_ufcs_and_generic_methods() {
    let traits_src = r#"edition "2027"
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

trait Combine {
  fn mix<U: Step>(&mut self, other: &mut U);
}

struct AddStep { value: u32 }
struct XorStep { value: u32 }
struct Ring<const N: usize> { buf: [u32; N] }
struct Outer<const N: usize> { ring: Ring<N> }
struct Wrap<T> { inner: T }
struct Pair<T> { a: T, b: T }

adder: AddStep
xorer: XorStep
ring: Ring<2>
outer: Outer<2>
wrapped: Wrap<AddStep>
deep: Wrap<Wrap<AddStep>>
pair: Pair<u32>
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

fn run_twice<T: Step>(target: &mut T, total: &mut u32) {
  cant target.step_twice()
  total += T::DELTA
}

fn run_tagged<T: Step + Tag>(target: &mut T, total: &mut u32) {
  cant target.step()
  total += T::DELTA + T::ID + T::tag_id()
}

fn bump_ring<const N: usize>(r: &mut Ring<N>) {
  cant r.step()
}

fn bump_outer<const N: usize>(o: &mut Outer<N>) {
  cant o.ring.step()
}

fn main() {
  cant run_twice(&mut adder, &mut acc)
  cant run_twice::<XorStep>(&mut xorer, &mut acc)
  cant run_twice(&mut ring, &mut acc)
  cant run_twice(&mut wrapped, &mut acc)
  cant run_twice(&mut deep, &mut acc)
  cant run_twice(&mut raw, &mut acc)
  cant run_tagged(&mut adder, &mut acc)
  cant bump_ring(&mut ring)
  cant bump_outer(&mut outer)
  cant adder.mix(&mut xorer)
  cant pair.zip(&mut adder)
  acc += AddStep::DELTA
}
"#;
    run_parity(
        traits_src,
        4,
        &[
            (&[0; 8], &[0; 4]),
            (&[2, 9, 4, 1, 7, 3, 5, 10], &[1, 2, 3, 4]),
        ],
    );

    let mangling_src = r#"edition "2027"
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

s: S
a_val: A
buf: [u32; 2]
arr_s: arr_u32_2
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
  out += S::id()
}
"#;
    run_parity(
        mangling_src,
        2,
        &[(&[0, 0, 0, 0], &[0, 0]), (&[4, 5, 6, 7], &[11, 13])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_preserves_secret_effects_pub_traits_and_ed2026_compat() {
    let secret_src = r#"edition "2027"
struct Wrap<T> { pair: ([T; 2], u32) }
w: Wrap<secret u32>
arr: secret [u32; 2]
sec: secret u32
out: u32

fn bump_slice<T>(s: &mut [T]) {
  s[0] += 1
}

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
  cant bump_slice(&mut arr[0..2])
  out += w.pair.1
  out ^= declassify(w.pair.0[0])
  cant use_local(&sec, &mut out)
}
"#;
    run_parity(
        secret_src,
        6,
        &[(&[0, 0, 0], &[0; 6]), (&[3, 9, 5], &[7, 11, 2, 4, 0, 0])],
    );

    let effect_src = r#"edition "2027"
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
fn main() {
  cant p.work()
}
"#;
    run_parity(effect_src, 0, &[(&[0], &[]), (&[17], &[])]);

    let dir = ModDir::new("pub-trait");
    dir.write(
        "lib.rc",
        r#"edition "2027"
pub trait Step {
  const DELTA: u32;
  fn step(&mut self);
}
pub struct Counter { v: u32 }
impl Step for Counter {
  const DELTA: u32 = 4
  fn step(&mut self) {
    self.v += Self::DELTA
  }
}
"#,
    );
    let main_src = r#"edition "2027"
import "lib.rc"
c: Counter
acc: u32
fn run_it<T: Step>(x: &mut T, out: &mut u32) {
  cant x.step()
  out += T::DELTA
}
fn main() {
  cant run_it(&mut c, &mut acc)
}
"#;
    let main_path = dir.write("main.rc", main_src);
    file_run_parity(&main_path, main_src, &[vec![0, 0], vec![5, 10]]);

    let ed26_cmp = "edition \"2026\"\nu32 impl\nu32 y\nprocedure main\n  if\n    impl < 5\n  then\n    y += 1\n  fi\n    impl < 5\n";
    run_parity(ed26_cmp, 0, &[(&[2, 0], &[]), (&[9, 0], &[])]);

    let ed26_trait = "edition \"2026\"\ntrait\nprocedure main\n  trait += 1\n";
    run_parity(ed26_trait, 0, &[(&[0], &[]), (&[41], &[])]);

    let shifts = r#"edition "2027"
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
    run_parity(shifts, 0, &[(&[0], &[]), (&[7], &[])]);
}

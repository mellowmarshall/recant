use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir = Temp::new(tag).0.clone();
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn generics_and_traits_showcase_runs_both_engines_with_zero_burn() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/generics_and_traits.rc");
    let p = path.to_str().unwrap();
    let res = recant(&["test", p, "--engine", "both", "--zero-burn"]);
    assert_eq!(res.code, Exit::Ok, "{res:?}");
    let doc_dir = Dir::new("generics-traits-doc");
    let doc_res = recant(&["doc", p, "--out", doc_dir.0.to_str().unwrap()]);
    assert_eq!(doc_res.code, Exit::Ok, "{doc_res:?}");
    let doc_json = recant(&["doc", p, "--json"]);
    assert_eq!(doc_json.code, Exit::Ok, "{doc_json:?}");
    assert!(
        doc_json.out.contains("AddStep::DELTA"),
        "doc JSON should include trait impl assoc const AddStep::DELTA: {}",
        doc_json.out
    );
}

#[test]
fn zero_burn_reports_trait_and_generic_burns_once_and_catches_default_trait_burns() {
    let dir = Dir::new("generics-traits-zero-burn");
    let impl_burn = dir.write(
        "impl_burn.rc",
        r#"edition "2027"
trait Burner {
  fn erase(&mut self);
}
struct S { v: u32 }
s: S
impl Burner for S {
  fn erase(&mut self) {
    burn self.v
  }
}
fn main() {
  cant s.erase()
}
"#,
    );
    let r = recant(&["check", impl_burn.to_str().unwrap(), "--zero-burn"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    let burn_lines = r
        .err
        .lines()
        .filter(|l| l.contains("contains a burn/unburn instruction"))
        .count();
    assert_eq!(burn_lines, 1, "must report trait burn once: {}", r.err);

    let default_burn = dir.write(
        "default_burn.rc",
        r#"edition "2027"
trait Burner {
  fn erase(&mut self) {
    burn self
  }
}
x: u32
fn main() {
  x += 1
}
"#,
    );
    let r2 = recant(&["check", default_burn.to_str().unwrap(), "--zero-burn"]);
    assert_eq!(r2.code, Exit::Diagnostics, "{r2:?}");
    assert!(
        r2.err.contains("Burner::erase") && r2.err.contains("--zero-burn"),
        "expected uninstantiated trait default burn to be reported: {}",
        r2.err
    );
}

#[test]
fn generics_and_traits_forward_and_backward_execution_with_cross_module_pub_trait() {
    let dir = Dir::new("generics-traits-e2e");
    dir.write(
        "step_trait.rc",
        r#"edition "2027"

pub trait Step {
  const DELTA: u32;
  fn step(&mut self) needs [] fails [];
}

pub fn apply_twice<T: Step>(target: &mut T, acc: &mut u32) needs [] fails [] {
  cant target.step()
  cant target.step()
  acc += T::DELTA
}
"#,
    );

    let main_src = r#"edition "2027"
import "step_trait.rc"

struct AddStep { value: u32 }
struct XorStep { value: u32 }
struct Pair<T> { a: T, b: T }
struct Block<T, const N: usize> { items: [T; N] }
enum Choice<T> { Empty, Value(T) }

adder: AddStep
xorer: XorStep
p32: Pair<u32>
p64: Pair<u64>
nested: Pair<Pair<u32>>
arr_pair: Pair<[u32; 4]>
blk: Block<u32, 3>
choice: Choice<u32>
total: u32

impl Step for AddStep {
  const DELTA: u32 = 3
  fn step(&mut self) needs [] fails [] {
    self.value += Self::DELTA
  }
}

impl Step for XorStep {
  const DELTA: u32 = 5
  fn step(&mut self) needs [] fails [] {
    self.value ^= Self::DELTA
  }
}

impl<T> Pair<T> {
  fn swap_fields(&mut self) {
    self.a <=> self.b
  }
}

impl<T, const N: usize> Block<T, N> {
  fn swap_ends(&mut self) {
    self.items[0] <=> self.items[N - 1]
  }
}

#[budget(erased_bits <= 0)]
fn forward_step() {
  cant apply_twice(&mut adder, &mut total)
  cant apply_twice(&mut xorer, &mut total)
  cant p32.swap_fields()
  cant p64.swap_fields()
  cant nested.swap_fields()
  cant arr_pair.swap_fields()
  cant blk.swap_ends()
  match choice {
    Choice::Empty => {},
    Choice::Value(v) => { total += v },
  }
}

#[budget(erased_bits <= 0)]
fn main() {
  cant forward_step()
}

// run: [10, 7, 1, 2, 100, 0, 200, 0, 11, 12, 13, 14, 1, 9, 0, 0, 0] m [1, 2, 3, 4, 5, 6, 7, 8, 90, 91, 92] -> [16, 7, 2, 1, 200, 0, 100, 0, 13, 14, 11, 12, 1, 9, 17, 0, 0] m [5, 6, 7, 8, 1, 2, 3, 4, 92, 91, 90] with fuel 1024 with budget 1024
"#;
    let main_path = dir.write("main.rc", main_src);
    let p = main_path.to_str().unwrap();
    let res = recant(&["test", p, "--engine", "both", "--zero-burn"]);
    assert_eq!(res.code, Exit::Ok, "{res:?}");

    let roundtrip_src = main_src
        .replace(
            "fn main() {\n  cant forward_step()\n}",
            "fn main() {\n  cant forward_step()\n  recant forward_step()\n}",
        )
        .replace(
            "-> [16, 7, 2, 1, 200, 0, 100, 0, 13, 14, 11, 12, 1, 9, 17, 0, 0] m [5, 6, 7, 8, 1, 2, 3, 4, 92, 91, 90]",
            "-> [10, 7, 1, 2, 100, 0, 200, 0, 11, 12, 13, 14, 1, 9, 0, 0, 0] m [1, 2, 3, 4, 5, 6, 7, 8, 90, 91, 92]",
        );
    let rt_path = dir.write("roundtrip.rc", &roundtrip_src);
    let rt_res = recant(&[
        "test",
        rt_path.to_str().unwrap(),
        "--engine",
        "both",
        "--zero-burn",
    ]);
    assert_eq!(rt_res.code, Exit::Ok, "{rt_res:?}");
}

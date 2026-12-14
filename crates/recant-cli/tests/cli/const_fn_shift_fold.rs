//! Const fn calls in an imported module's const arguments and shift amounts
//! (#2080). The module `lib.rc` calls `put::<N, (9 - lg(N))>` and shifts by
//! amounts that `lg(N)` gives; it runs on R-MIR, PISA-T and native, forward
//! and backward, with and without a generic struct (which expands the module
//! in the generic type pass). Each folded amount builds the same R-MIR and
//! PISA-T code as the module written with literal amounts. Amounts at or past
//! 32 on a typed operand stay run-time shifts with the run-time results.

use crate::support::{Temp, recant, recant_native};
use recant_cli::exit::Exit;

const LIB: &str = r#"edition "2027"

/// `log2(n)` of a power of two `n >= 2`.
const fn lg(n: u32) -> u32 {
  n.max(2).next_power_of_two().ilog2()
}
STRUCT
/// Add `(x << H) + N` to `y`.
fn put<const N: u32, const H: u32>(x: &u32, y: &mut u32) {
  y += (x << H) + N
}

/// Shifts whose amounts are known once `N` is.
fn run<const N: u32>(x: &u32, s: &i32, y: &mut u32, z: &mut u32, w: &mut u32, v: &mut i32) {
  cant put::<N, (9 - LG)>(x, y)
  z += (x << (9 - LG)) + (x >> (LG - 1))
  w += (x << (lg(N) + 28)) + (x >> lg(N).wrapping_sub(5))
  v += (s >>$ (LG + 27)) + (s >>$ (lg(N) + 30)) + (s >>$ (LG - 1))
}
"#;

const MAIN: &str = r#"edition "2027"
import "lib.rc" as md
x: u32
s: i32
y: u32
z: u32
w: u32
v: i32
fn main() {
  cant md::run::<16>(&x, &s, &mut y, &mut z, &mut w, &mut v)
}
// run: [3, 0xFFFFFFC0, 0, 0, 0, 0] -> [3, 0xFFFFFFC0, 112, 96, 0, 0xFFFFFFF6]
// run: [0x80000001, 100, 0, 0, 0, 0] -> [0x80000001, 100, 48, 0x10000020, 0, 12]
"#;

/// The program importing `lib.rc` with `lg(N)` written as `lg`, its R-MIR and
/// its PISA-T build.
fn program(dir: &Temp, generic_struct: bool, lg: &str) -> (String, String) {
    let pair = if generic_struct {
        "\nstruct Pair<const N: u32> { a: [u32; N] }\n"
    } else {
        ""
    };
    std::fs::create_dir_all(dir.path()).unwrap();
    let lib = LIB.replace("STRUCT", pair).replace("LG", lg);
    std::fs::write(dir.path().join("lib.rc"), lib).unwrap();
    let main = dir.path().join("main.rc");
    std::fs::write(&main, MAIN).unwrap();
    let path = main.to_str().unwrap();
    let tmp = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("native-shift-fold");
    std::fs::create_dir_all(&tmp).unwrap();
    for engine in ["both", "native"] {
        let r = recant_native(&["test", path, "--engine", engine], &tmp, None);
        assert_eq!(r.code, Exit::Ok, "{lg} {engine}: {r:?}");
        assert!(r.out.contains("2/2 vectors"), "{lg} {engine}: {r:?}");
    }
    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    let build = recant(&["build", path, "--stats", "--json"]);
    assert_eq!(build.code, Exit::Ok, "{build:?}");
    (mir.out, build.out.replace(path, "main.rc"))
}

#[test]
fn const_fn_amounts_in_imported_modules_build_as_literals() {
    for generic_struct in [false, true] {
        let folded = program(&Temp::new("shift-fold"), generic_struct, "lg(N)");
        let literal = program(&Temp::new("shift-literal"), generic_struct, "4");
        assert_eq!(
            folded.0, literal.0,
            "R-MIR, generic struct {generic_struct}"
        );
        assert_eq!(
            folded.1, literal.1,
            "PISA-T, generic struct {generic_struct}"
        );
    }
}

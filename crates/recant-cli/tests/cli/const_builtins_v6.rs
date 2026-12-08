use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const KERNEL: &str = r#"edition "2027"

const LO: u32 = (0xF0 as u8).leading_ones() + (0x0F as u8).trailing_ones()
const MID: i64 = (-9223372036854775808 as i64).midpoint(9223372036854775807)
const UMID: u64 = (0xFFFFFFFFFFFFFFFF as u64).midpoint(0xFFFFFFFFFFFFFFFF)
const ROOT: u64 = (0xFFFFFFFFFFFFFFFF as u64).isqrt()
const DIGITS: u32 = (0xFFFFFFFFFFFFFFFF as u64).ilog10() + 1
const LOG3: u32 = (81 as u32).ilog(3)
const TILE: [u8; 6] = [1 as u8, 2].repeat::<3>()
const GRID: [[u8; 2]; 4] = [[1 as u8, 2], [3, 4]].repeat::<2>()
const MSG = b"AB".repeat::<3>()
const SUM: u32 = LO + DIGITS + LOG3 + (TILE[5] as u32) + (GRID[3][1] as u32) + MSG.len()
const fn aligned(n: u32) -> bool {
  n.is_multiple_of(4)
}
const assert aligned(8) && !aligned(9) && (0 as u32).is_multiple_of(0)
const assert MID == 0 && UMID == 0xFFFFFFFFFFFFFFFF && ROOT == 4294967295
const assert MSG == b"ABABAB" && (-3 as i32).midpoint(0) == -1

out: u32
total: u32
fn main() {
  out += SUM
  total += ROOT.count_ones() + UMID.count_ones()
}
// run: [0, 0] -> [44, 96]
"#;

#[test]
fn const_builtins_v6_kernel_runs_forward_and_backward_on_both_engines() {
    let file = Temp::with("const-builtins-v6.rc", KERNEL);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["check", path],
        vec!["test", path, "--engine", "both", "--opt"],
        vec!["fmt", "--check", path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let named = recant(&["run", path, "--named"]);
    assert_eq!(named.code, Exit::Ok, "{named:?}");
    assert_eq!(named.out.trim(), "[44, 96]\nout = 44\ntotal = 96");
}

#[test]
fn const_builtins_v6_reports_invalid_const_diagnostics() {
    for (declaration, message) in [
        (
            "const K = (5 as i32).is_multiple_of(2)",
            "requires an unsigned u8, u16, u32, or u64 receiver",
        ),
        (
            "const K = (-1 as i32).isqrt()",
            "of a negative integer is undefined",
        ),
        (
            "const K = (0 as u64).ilog10()",
            "of a non-positive integer is undefined",
        ),
        (
            "const K = (8 as u8).ilog(1)",
            "requires a base of at least 2",
        ),
        (
            "const K = (-5).midpoint(1)",
            "needs a typed integer receiver",
        ),
        (
            "const K = [1, 2].repeat::<0>()",
            "would produce a zero-length array",
        ),
        (
            "const K = [1, 2].repeat::<1000000000>()",
            "result exceeds 1024 scalar leaves",
        ),
        (
            "const K = b\"AB\".repeat::<1000000000>()",
            "result exceeds 1024 scalar leaves",
        ),
    ] {
        let source =
            format!("edition \"2027\"\n{declaration}\nout: u32\nfn main() {{\n  out += 1\n}}\n");
        let file = Temp::with("const-builtins-v6-invalid.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{declaration}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains("R-WF-017"), "{declaration}: {text}");
        assert!(text.contains(message), "{declaration}: {text}");
        assert!(!text.contains("panicked"), "{declaration}: {text}");
    }
}

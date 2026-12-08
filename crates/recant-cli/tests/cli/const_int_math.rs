use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const KERNEL: &str = r#"edition "2027"

const W8: u8 = (250 as u8).wrapping_add(10)
const N16: i16 = (-5 as i16).wrapping_neg()
const BIG: u64 = (0xFFFFFFFFFFFFFFFF as u64).wrapping_mul(0xFFFFFFFFFFFFFFFF)
const SAT: u8 = (200 as u8).saturating_add(100)
const LOW: i8 = (-128 as i8).saturating_sub(1)
const BLOCKS: u32 = (1000 as u32).div_ceil(64)
const ALIGNED: u32 = (1000 as u32).next_multiple_of(64)
const LE: [u8; 4] = (0xFF as u32).wrapping_add(1).to_le_bytes()
const fn pad(n: u32, k: u32) -> u32 {
  n.next_multiple_of(k).wrapping_sub(n)
}
const assert BIG == 1 && LOW == -128 && N16 == 5
const assert pad(1000, 64) == 24 && BLOCKS * 64 == ALIGNED
const assert 5.wrapping_sub(6) == 0xFFFFFFFF && (-128 as i8).wrapping_neg() == -128

out: u32
total: u32
fn main() {
  out += (W8 as u32) + N16.count_ones() + BIG.count_ones() + (LE[1] as u32)
  total += (SAT as u32) + BLOCKS + ALIGNED + pad(1000, 64)
}
// run: [0, 0] -> [8, 1319]
"#;

#[test]
fn const_int_math_kernel_runs_forward_and_backward_on_both_engines() {
    let file = Temp::with("const-int-math.rc", KERNEL);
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
    assert_eq!(named.out.trim(), "[8, 1319]\nout = 8\ntotal = 1319");
}

#[test]
fn const_int_math_reports_invalid_const_diagnostics() {
    for (declaration, message) in [
        (
            "const K = (5 as i32).div_ceil(2)",
            "requires an unsigned u8, u16, u32, or u64 receiver",
        ),
        ("const K = (5 as u32).div_ceil(0)", "zero divisor"),
        (
            "const K = (250 as u8).next_multiple_of(16)",
            "overflows the receiver type",
        ),
        (
            "const K = (-5).wrapping_add(1)",
            "needs a typed integer receiver",
        ),
        (
            "const K = (5 as u8).saturating_add(300)",
            "outside the scalar type range",
        ),
    ] {
        let source =
            format!("edition \"2027\"\n{declaration}\nout: u32\nfn main() {{\n  out += 1\n}}\n");
        let file = Temp::with("const-int-math-invalid.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{declaration}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains("R-WF-017"), "{declaration}: {text}");
        assert!(text.contains(message), "{declaration}: {text}");
        assert!(!text.contains("panicked"), "{declaration}: {text}");
    }
}

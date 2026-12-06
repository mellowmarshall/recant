use crate::bindgen_native::compile_with_c_flags;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

fn engine_cases(source: &str, cases: &[(u32, u32, u32)]) {
    let program =
        recant_syntax::parse_checked(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
    let mut source = source.to_owned();
    for &(lo, hi, total) in cases {
        let mut start = vec![0; program.vars.len()];
        start[0] = lo;
        start[1] = hi;
        let mut end = start.clone();
        end[2] = total;
        source += &format!("\n// run: {start:?} -> {end:?} with fuel 4096 with budget 4096\n");
    }
    let file = Temp::with("strided-boundaries.rc", &source);
    let path = file.path().to_str().unwrap();
    let result = recant(&["test", path, "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{source}: {result:?}");
    for lang in ["c", "rust"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        let mut body = String::new();
        for &(lo, hi, total) in cases {
            body += &if lang == "c" {
                format!(
                    "{{ KernelState s = {{0}}; s.lo = {lo}u; s.hi = {hi}u; assert(kernel_forward(&s) == 0); assert(s.acc == {total}u); assert(kernel_backward(&s) == 0); assert(s.acc == 0 && s.lo == {lo}u && s.hi == {hi}u); }}\n"
                )
            } else {
                format!(
                    "{{ let mut s = KernelState::default(); s.lo = {lo}; s.hi = {hi}; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.acc, {total}); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before); }}\n"
                )
            };
        }
        compile_with_c_flags(
            lang,
            &binding.out,
            &body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=undefined"],
        );
    }
}

#[test]
fn strided_loops_four_engine_boundaries() {
    for stride in [1usize, 2, 3, 5, u32::MAX as usize] {
        for inclusive in [false, true] {
            for order in 0..3 {
                let range = if inclusive { "lo..=hi" } else { "lo..hi" };
                let modifiers = match order {
                    0 => format!(".step_by({stride})"),
                    1 => format!(".step_by({stride}).rev()"),
                    _ => format!(".rev().step_by({stride})"),
                };
                let source = format!(
                    "edition \"2027\"\nlo: u32\nhi: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {{ for i in ({range}){modifiers} {{ acc rotl= 3; acc ^= i + 1 }} }}"
                );
                let cases: Vec<_> = [
                    (0, 0),
                    (5, 3),
                    (0, 1),
                    (0, 11),
                    (0, 12),
                    (2, 5),
                    (u32::MAX, u32::MAX),
                    (u32::MAX - 2, u32::MAX),
                    (u32::MAX - 10, u32::MAX),
                ]
                .into_iter()
                .map(|(lo, hi)| {
                    let values: Vec<u32> = if inclusive {
                        (lo..=hi).collect()
                    } else {
                        (lo..hi).collect()
                    };
                    let values: Vec<_> = match order {
                        0 => values.into_iter().step_by(stride).collect(),
                        1 => values.into_iter().step_by(stride).rev().collect(),
                        _ => values.into_iter().rev().step_by(stride).collect(),
                    };
                    let total = values
                        .into_iter()
                        .fold(0u32, |a, i| a.rotate_left(3) ^ i.wrapping_add(1));
                    (lo, hi, total)
                })
                .collect();
                engine_cases(&source, &cases);
            }
        }
    }
}

#[test]
fn strided_loops_showcase_and_tools() {
    let source = include_str!("../../../../spec/lang/ed2027/strided_loops.rc");
    let file = Temp::with("strided-showcase.rc", source);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["test", path, "--engine", "both"],
        vec!["fmt", "--check", path],
        vec!["lint", path, "--json"],
        vec!["doc", path, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    for lang in ["c", "rust"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; assert(kernel_forward(&s) == 0); assert(s.acc == 0 && s.n == 0 && s.lo == 0 && s.hi == 0); assert(kernel_backward(&s) == 0); assert(s.acc == 0 && s.n == 0 && s.lo == 0 && s.hi == 0);"
        } else {
            "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s, before); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        compile_with_c_flags(
            lang,
            &binding.out,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=undefined"],
        );
    }
}

#[test]
fn strided_loops_constant_sequences_on_four_engines() {
    for (range, values) in [
        ("(0..11).step_by(3)", vec![0u32, 3, 6, 9]),
        ("(0..11).step_by(3).rev()", vec![9, 6, 3, 0]),
        ("(0..=11).step_by(3).rev()", vec![9, 6, 3, 0]),
        ("(0..=12).step_by(3).rev()", vec![12, 9, 6, 3, 0]),
        ("(0..11).rev().step_by(3)", vec![10, 7, 4, 1]),
        ("(0..=11).rev().step_by(3)", vec![11, 8, 5, 2]),
        ("(5..3).step_by(3)", vec![]),
    ] {
        let total = values.iter().fold(0u32, |a, &i| a.rotate_left(3) ^ (i + 1));
        let source = format!(
            "edition \"2027\"\nlo: u32\nhi: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {{ for i in {range} {{ acc rotl= 3; acc ^= i + 1 }} }}"
        );
        engine_cases(&source, &[(0, 0, total)]);
        if values.is_empty() {
            continue;
        }
        let count = values.len();
        let last = count - 1;
        let folded = values.iter().fold(0u32, |a, &i| a * 16 + i);
        let source = format!(
            "edition \"2027\"\nstruct R {{ value: u32 }}\nconst fn folded() -> u32 {{ let mut a: u32 = 0; for i in {range} {{ a = a * 16 + i }}; a }}\nconst A: [R; {count}] = [R {{ value: i }} for i in {range}]\nconst B: [(u32, u32); {count}] = [(i, i + 1) for i in {range}]\nconst C: [[u32; {count}]; 2] = [[r + i for i in {range}] for r in (0..4).step_by(2)]\nlo: u32\nhi: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {{ acc += folded() + A[0].value + B[{last}].1 + C[1][{last}] }}"
        );
        let total = folded + values[0] + values[last] * 2 + 3;
        engine_cases(&source, &[(0, 0, total)]);
    }
}

#[test]
fn strided_loops_power_of_two_uses_no_pisa_multiply() {
    for modifiers in [".step_by(4)", ".step_by(4).rev()", ".rev().step_by(4)"] {
        let source = format!(
            "edition \"2027\"\nn: u32\nx: u32\nfn main() {{ for i in (0..n){modifiers} {{ x += i }} }}"
        );
        let file = Temp::with("strided-shift.rc", &source);
        let built = recant(&["build", file.path().to_str().unwrap()]);
        assert_eq!(built.code, Exit::Ok, "{built:?}");
        assert!(
            !built.out.to_ascii_lowercase().contains("mul"),
            "{}",
            built.out
        );
    }
}

#[test]
fn strided_loops_signed_and_wide_const_ranges() {
    let source = "edition \"2027\"\nconst fn signed() -> i64 { let mut a: i64 = 0; for i in (-5 as i64..=5 as i64).rev().step_by(3) { a += i }; a }\nconst fn wide() -> u32 { let mut a: u32 = 0; for i in (0..=u64::MAX).step_by(u64::MAX).rev() { a += 1 }; a }\nlo: u32\nhi: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() { acc += (signed() as u32) + wide() }";
    engine_cases(source, &[(0, 0, 4)]);
}

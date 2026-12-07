use crate::bindgen_native::compile_with_c_flags;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = include_str!("../../../../spec/lang/ed2027/bulk_composite_ops.rc");

#[test]
fn bulk_composite_ops_ed2027_record_and_enum_array_results() {
    let a = [7, 9, 0xffffffff, 0, 0, 0x80000000];
    let b = [3, 2, 1, 0, 3, 0];
    for op in ["<=>", "+=", "-=", "^="] {
        let mut result = Vec::new();
        for (x, y) in [
            (7u64, 3u64),
            (9, 2),
            (0xffffffff, 1),
            (0x8000000000000000, 3),
        ] {
            let value = match op {
                "+=" => x.wrapping_add(y),
                "-=" => x.wrapping_sub(y),
                "^=" => x ^ y,
                _ => y,
            };
            result.push(value as u32);
            if result.len() > 2 {
                result.push((value >> 32) as u32);
            }
        }
        let source = format!(
            "edition \"2027\"\nstruct P {{ x: u32, w: u64 }}\na: [P; 2]\nb: [P; 2]\nfn step<const N: u32>(dst: &mut [P; N], src: &mut [P; N]) {{ dst {op} src }}\nfn main() {{ cant step(&mut a, &mut b) }}"
        );
        run_arrays(
            &source,
            &[a, b].concat(),
            &[result, if op == "<=>" { a.to_vec() } else { b.to_vec() }].concat(),
        );
    }
    let source = "edition \"2027\"\nenum Phase { Idle, Active(u64) }\nstruct Pack { phases: [Phase; 2] }\na: Pack\nb: Pack\nfn step(dst: &mut Pack, src: &mut Pack) { dst <=> src }\nfn main() { cant step(&mut a, &mut b) }";
    let a = [1, 0, 7, 0, 3, 0];
    let b = [0, 1, 0, 11, 0, 5];
    run_arrays(source, &[a, b].concat(), &[b, a].concat());
}

fn run_arrays(source: &str, before: &[u32], after: &[u32]) {
    let parsed =
        recant_syntax::contracts::parse(source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    let vars = vec![0u32; parsed.program.vars.len()];
    let file = Temp::with(
        "bulk-composite.rc",
        &format!(
            "{source}\n// run: {vars:?} m {before:?} -> {vars:?} m {after:?} with fuel 10000 with budget 0\n"
        ),
    );
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{source}\n{result:?}");
}

fn check_bulk_array_dim(rank: usize) {
    for ty in ["u32", "i32", "u8", "i8", "u16", "i16", "u64", "i64", "bool"] {
        let (shape, len) = match rank {
            1 => (format!("[{ty}; 2]"), 2),
            2 => (format!("[[{ty}; 2]; 2]"), 4),
            _ => (format!("[[[{ty}; 2]; 2]; 2]"), 8),
        };
        let wide = matches!(ty, "u64" | "i64");
        let a: Vec<u64> = (0..len)
            .map(|i| {
                if ty == "bool" {
                    (i % 2) as u64
                } else if wide {
                    u64::MAX - i as u64
                } else {
                    12 + i as u64
                }
            })
            .collect();
        let b: Vec<u64> = (0..len)
            .map(|i| if ty == "bool" { 1 } else { 3 + i as u64 })
            .collect();
        let words = |values: &[u64]| -> Vec<u32> {
            values
                .iter()
                .flat_map(|v| {
                    if wide {
                        vec![*v as u32, (*v >> 32) as u32]
                    } else {
                        vec![*v as u32]
                    }
                })
                .collect()
        };
        for op in ["<=>", "+=", "-=", "^="] {
            if ty == "bool" && matches!(op, "+=" | "-=") {
                continue;
            }
            let result: Vec<_> = a
                .iter()
                .zip(&b)
                .map(|(a, b)| match op {
                    "+=" => a.wrapping_add(*b),
                    "-=" => a.wrapping_sub(*b),
                    "^=" => a ^ b,
                    _ => *b,
                })
                .collect();
            let before = [words(&a), words(&b)].concat();
            let after = [words(&result), words(if op == "<=>" { &a } else { &b })].concat();
            let source = format!(
                "edition \"2027\"\na: {shape}\nb: {shape}\n#[budget(erased_bits <= 0)]\nfn main() {{ a {op} b }}"
            );
            run_arrays(&source, &before, &after);
        }
    }
}

#[test]
fn bulk_composite_ops_ed2027_arrays_1d_on_both_engines() {
    check_bulk_array_dim(1);
}

#[test]
fn bulk_composite_ops_ed2027_arrays_2d_on_both_engines() {
    check_bulk_array_dim(2);
}

#[test]
fn bulk_composite_ops_ed2027_arrays_3d_on_both_engines() {
    check_bulk_array_dim(3);
}

#[test]
fn bulk_composite_ops_ed2027_showcase_and_bindgen() {
    let parsed = recant_syntax::contracts::parse(SHOWCASE).unwrap();
    let before = vec![0u32; parsed.program.vars.len()];
    let mut after = before.clone();
    let out = parsed
        .program
        .vars
        .iter()
        .position(|n| n.text == "out")
        .unwrap();
    after[out] = 30;
    let size = parsed
        .arrays
        .iter()
        .map(|a| a.base + a.len)
        .max()
        .unwrap_or(0);
    let mem = vec![0u32; size as usize];
    let file = Temp::with(
        "bulk-showcase.rc",
        &format!(
            "{SHOWCASE}\n// run: {before:?} m {mem:?} -> {after:?} m {mem:?} with fuel 10000 with budget 0\n"
        ),
    );
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let native_source = SHOWCASE
        .lines()
        .filter(|line| {
            !line.contains("Phase") && !line.contains("phases") && !line.starts_with("// run:")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let native_file = Temp::with("bulk-showcase-native.rc", &native_source);
    for lang in ["c", "rust"] {
        let binding = recant(&[
            "bindgen",
            native_file.path().to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "kernel",
        ]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; KernelState before = s; assert(kernel_forward(&s) == 0); assert(s.out == 30); s.out -= 30; assert(memcmp(&s, &before, sizeof s) == 0); s.out += 30; assert(kernel_backward(&s) == 0); assert(memcmp(&s, &before, sizeof s) == 0);"
        } else {
            "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, 30); s.out -= 30; assert_eq!(s, before); s.out += 30; assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        let code = if lang == "c" {
            format!("#include <string.h>\n{}", binding.out)
        } else {
            binding.out
        };
        compile_with_c_flags(
            lang,
            &code,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

#[test]
fn bulk_composite_ops_ed2027_bindgen_leaf_results_and_inverse() {
    for op in ["+=", "-=", "^=", "<=>"] {
        let source = format!(
            "edition \"2027\"\nstruct P {{ x: u32, w: u64 }}\nstruct Grid {{ p: P, mat: [[u64; 2]; 2], points: [P; 2] }}\na: Grid\nb: Grid\nfn main() {{ a {op} b }}"
        );
        let file = Temp::with("bulk-native.rc", &source);
        let calculate = |a: u64, b: u64| match op {
            "+=" => a.wrapping_add(b),
            "-=" => a.wrapping_sub(b),
            "^=" => a ^ b,
            _ => b,
        };
        for lang in ["c", "rust"] {
            let binding = recant(&[
                "bindgen",
                file.path().to_str().unwrap(),
                "--lang",
                lang,
                "--name",
                "kernel",
            ]);
            assert_eq!(binding.code, Exit::Ok, "{binding:?}");
            let mut body = if lang == "c" {
                "KernelState s = {0};\n".to_owned()
            } else {
                "let mut s = KernelState::default();\n".to_owned()
            };
            let values = [
                ("p.x", 25, 3, false),
                ("p.w", u64::MAX, 2, true),
                ("mat[0][0]", 0, 1, true),
                ("mat[1][1]", 0xffffffff, 1, true),
                ("points[0].x", 41, 7, false),
                ("points[1].w", 0x8000000000000000, 3, true),
            ];
            let literal = |n: u64, wide: bool| {
                format!(
                    "{n}{}",
                    if lang == "c" {
                        if wide { "ULL" } else { "u" }
                    } else if wide {
                        "u64"
                    } else {
                        "u32"
                    }
                )
            };
            for (path, a, b, wide) in values {
                body += &format!(
                    "s.a.{path} = {}; s.b.{path} = {};\n",
                    literal(a, wide),
                    literal(b, wide)
                );
            }
            body += if lang == "c" {
                "KernelState before = s; assert(kernel_forward(&s) == 0);\n"
            } else {
                "let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(()));\n"
            };
            for (path, a, b, wide) in values {
                for (side, value) in [
                    ("a", calculate(a, b)),
                    ("b", if op == "<=>" { a } else { b }),
                ] {
                    body += &if lang == "c" {
                        format!("assert(s.{side}.{path} == {});\n", literal(value, wide))
                    } else {
                        format!("assert_eq!(s.{side}.{path}, {});\n", literal(value, wide))
                    };
                }
            }
            body += if lang == "c" {
                "assert(kernel_backward(&s) == 0); assert(memcmp(&s, &before, sizeof s) == 0);\n"
            } else {
                "assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);\n"
            };
            let code = if lang == "c" {
                format!("#include <string.h>\n{}", binding.out)
            } else {
                binding.out
            };
            compile_with_c_flags(
                lang,
                &code,
                &body,
                &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
            );
        }
    }
}

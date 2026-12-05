use crate::bindgen_native::compile_with_c_flags;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

fn run_lines(src: &str, cases: &[(u32, u32, u32)]) -> String {
    let program = recant_syntax::parse_checked(src).unwrap();
    let mut out = src.to_owned();
    for &(lo, hi, total) in cases {
        let mut start = vec![0; program.vars.len()];
        start[0] = lo;
        start[1] = hi;
        let mut end = start.clone();
        end[2] = total;
        out += &format!("\n// run: {start:?} -> {end:?} with fuel 1024 with budget 1024\n");
    }
    out
}

#[test]
fn runtime_for_boundary_round_trips_on_both_engines_and_native() {
    for (range, inclusive, reversed) in [
        ("lo..hi", false, false),
        ("lo..=hi", true, false),
        ("(lo..hi).rev()", false, true),
        ("(lo..=hi).rev()", true, true),
    ] {
        let src = format!(
            "edition \"2027\"\nlo: u32\nhi: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {{ for i in {range} {{ acc += i + 1 }} }}"
        );
        let cases = [
            (0, 0),
            (5, 3),
            (0, 1),
            (0, 3),
            (2, 5),
            (u32::MAX, u32::MAX),
            (u32::MAX - 1, u32::MAX),
        ];
        let totals: Vec<_> = cases
            .iter()
            .map(|&(lo, hi)| {
                let values: Vec<_> = if lo > hi {
                    vec![]
                } else if inclusive {
                    (lo..=hi).collect()
                } else {
                    (lo..hi).collect()
                };
                let total = values
                    .iter()
                    .fold(0u32, |n, i| n.wrapping_add(i.wrapping_add(1)));
                (lo, hi, total)
            })
            .collect();
        let dir = Temp::new("runtime-for-boundaries");
        std::fs::create_dir_all(dir.path()).unwrap();
        let path = dir.path().join("main.rc");
        std::fs::write(&path, run_lines(&src, &totals)).unwrap();
        let result = recant(&["test", path.to_str().unwrap(), "--engine", "both"]);
        assert_eq!(result.code, Exit::Ok, "{range}: {result:?}");
        for lang in ["c", "rust"] {
            let binding = recant(&[
                "bindgen",
                path.to_str().unwrap(),
                "--lang",
                lang,
                "--name",
                "kernel",
            ]);
            assert_eq!(binding.code, Exit::Ok, "{binding:?}");
            let mut body = String::new();
            for &(lo, hi, total) in &totals {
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
        let ordered = src.replace("acc += i + 1", "acc rotl= 3; acc ^= i + 1");
        let expected = if reversed { 209u32 } else { 83u32 };
        std::fs::write(
            &path,
            run_lines(
                &ordered,
                &[(
                    0,
                    3,
                    if inclusive {
                        if reversed { 2257 } else { 668 }
                    } else {
                        expected
                    },
                )],
            ),
        )
        .unwrap();
        let result = recant(&["test", path.to_str().unwrap(), "--engine", "both"]);
        assert_eq!(result.code, Exit::Ok, "{range}: {result:?}");
    }
}

#[test]
fn runtime_for_showcase_and_native() {
    let source = include_str!("../../../../spec/lang/ed2027/runtime_for_loops.rc");
    let program = recant_syntax::parse_checked(source).unwrap();
    let zero = vec![0; program.vars.len()];
    let source = format!(
        "{source}\n// run: {zero:?} m [0,0,0,0,0,0,0,0] -> {zero:?} m [0,0,0,0,0,0,0,0] with fuel 4096 with budget 4096\n"
    );
    let dir = Temp::new("runtime-for-showcase");
    std::fs::create_dir_all(dir.path()).unwrap();
    let path = dir.path().join("main.rc");
    std::fs::write(&path, source).unwrap();
    let result = recant(&["test", path.to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for lang in ["c", "rust"] {
        let binding = recant(&[
            "bindgen",
            path.to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "kernel",
        ]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; assert(kernel_forward(&s) == 0); assert(s.acc == 0 && s.n == 0 && s.a[0] == 0 && s.a[3] == 0); assert(kernel_backward(&s) == 0); assert(s.acc == 0 && s.n == 0 && s.a[0] == 0 && s.a[3] == 0);"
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
fn runtime_for_padded_import_diagnostics() {
    let dir = Temp::new("runtime-for-imports");
    std::fs::create_dir_all(dir.path()).unwrap();
    let root = "edition \"2027\"\nimport \"middle.rc\" as mid\nfn main() { cant mid::bad() }\n";
    std::fs::write(dir.path().join("main.rc"), root).unwrap();
    std::fs::write(
        dir.path().join("middle.rc"),
        "edition \"2027\"\nimport \"leaf.rc\" as hidden\nfn bad() { cant hidden::bad() }\n",
    )
    .unwrap();
    for body in [
        "for i in 0..n { n += 1 }",
        "for i in 0..missing {}",
        "for i in 0..flag {}",
    ] {
        std::fs::write(
            dir.path().join("leaf.rc"),
            format!(
                "{}edition \"2027\"\nn: u32\nflag: bool\nfn bad() {{ {body} }}\n",
                "\n".repeat(80)
            ),
        )
        .unwrap();
        let errors =
            recant_syntax::parse_file_checked(&dir.path().join("main.rc"), root).expect_err(body);
        for error in errors {
            assert!(
                error.span.start <= error.span.end && error.span.end <= root.len(),
                "{error:?}"
            );
            assert!(
                !error.message.contains("$0::") && !error.message.contains("$1::"),
                "{error:?}"
            );
            assert!(error.message.contains("leaf.rc"), "{error:?}");
        }
    }
}

#[test]
fn runtime_for_imported_bounds_and_constants() {
    let dir = Temp::new("runtime-for-imported-success");
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(dir.path().join("leaf.rc"), format!("{}edition \"2027\"\nstruct Ring<const N: u32> {{ buf: [u32; N] }}\ntype Ring4 = Ring<4>\nimpl<const N: u32> Ring<N> {{ const CAPACITY = N }}\nfn scan<const N: u32>(n: &u32, acc: &mut u32) {{ for i in 0..n {{ acc += i }}; for j in (0..N).rev() {{ acc += 1 }}; for k in (0..Ring4::CAPACITY).rev() {{ acc += 1 }} }}\n", "\n".repeat(80))).unwrap();
    std::fs::write(dir.path().join("middle.rc"), "edition \"2027\"\nimport \"leaf.rc\" as hidden\nfn scan(n: &u32, acc: &mut u32) { cant hidden::scan::<4>(&n, &mut acc) }\n").unwrap();
    let source = "edition \"2027\"\nimport \"middle.rc\" as mid\nn: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() { n += 4; cant mid::scan(&n, &mut acc); assert acc == 14; recant mid::scan(&n, &mut acc); n -= 4 }\n";
    let path = dir.path().join("main.rc");
    std::fs::write(&path, source).unwrap();
    let program = recant_syntax::parse_file_checked(&path, source).unwrap();
    let zero = vec![0; program.vars.len()];
    std::fs::write(
        &path,
        format!("{source}\n// run: {zero:?} -> {zero:?} with fuel 256 with budget 256\n"),
    )
    .unwrap();
    let result = recant(&["test", path.to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn runtime_for_constant_extremes() {
    for range in [
        "0xFFFF_FFFF..=0xFFFF_FFFF",
        "(0xFFFF_FFFF..=0xFFFF_FFFF).rev()",
        "0xFFFF_FFFE..0xFFFF_FFFF",
        "(0..1).rev()",
        "(0..=0).rev()",
        "(~0..=~0).rev()",
    ] {
        let source = format!(
            "edition \"2027\"\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {{ for i in {range} {{ acc += 1 }} }}"
        );
        let program = recant_syntax::parse_checked(&source).unwrap();
        let start = vec![0; program.vars.len()];
        let mut end = start.clone();
        end[0] = 1;
        let file = Temp::with(
            "runtime-for-constant.rc",
            &format!("{source}\n// run: {start:?} -> {end:?}\n"),
        );
        let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
        assert_eq!(result.code, Exit::Ok, "{range}: {result:?}");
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
            let body = if lang == "c" {
                "KernelState s = {0}; assert(kernel_forward(&s) == 0); assert(s.acc == 1); assert(kernel_backward(&s) == 0); assert(s.acc == 0);"
            } else {
                "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.acc, 1); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
            };
            compile_with_c_flags(
                lang,
                &binding.out,
                body,
                &["-fsanitize=undefined", "-fno-sanitize-recover=undefined"],
            );
        }
    }
}

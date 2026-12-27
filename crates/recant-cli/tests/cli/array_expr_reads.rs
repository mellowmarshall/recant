#[cfg(feature = "opt-in")]
use crate::bindgen_native::{case, compile_with_c_flags};
use crate::support::{Temp, recant, recant_native};
#[cfg(feature = "opt-in")]
use recant_ast::runs::Outcome;
use recant_cli::exit::Exit;

const SHOWCASE: &str = include_str!("../../../../spec/lang/ed2027/array_expr_reads.rc");

fn vectors(
    source: &str,
    scalar: &[(&str, u32)],
    initial: &[u32],
    final_mem: &[u32],
    output: &[(&str, u32)],
) -> String {
    let parsed = recant_syntax::contracts::parse(source).unwrap();
    let words = |values: &[(&str, u32)]| {
        parsed
            .program
            .vars
            .iter()
            .map(|n| {
                values
                    .iter()
                    .find(|(name, _)| *name == n.text)
                    .map_or(0, |(_, v)| *v)
            })
            .collect::<Vec<_>>()
    };
    format!(
        "{source}\n// run: {:?} m {initial:?} -> {:?} m {final_mem:?} with fuel 4096 with budget 4096\n",
        words(scalar),
        words(output)
    )
}

#[test]
fn array_expr_reads_ed2027_showcase_runs_both_engines() {
    let parsed = recant_syntax::contracts::parse(SHOWCASE).unwrap();
    let count = parsed.arrays.iter().map(|a| a.base + a.len).max().unwrap() as usize;
    let initial = vec![0; count];
    let mut end = initial.clone();
    for (name, values) in [
        ("a", vec![5, 1]),
        ("b", vec![3, 2]),
        ("dst", vec![4, 0]),
        ("lhs", vec![0, 2, 0, 0]),
        ("rhs", vec![0, 0, 3, 0]),
        ("product", vec![6, 0, 0, 0]),
        ("w", vec![1, 1, 2, 0]),
        ("wide_dst", vec![1, 1, 0, 0]),
        ("s__a", vec![1, 0]),
        ("pts__x", vec![0, 1]),
    ] {
        let array = parsed.arrays.iter().find(|a| a.name == name).unwrap();
        end[array.base as usize..array.base as usize + values.len()].copy_from_slice(&values);
    }
    let source = vectors(
        SHOWCASE,
        &[("j", 1)],
        &initial,
        &end,
        &[("j", 1), ("out", 24), ("out64__lo", 4), ("out64__hi", 2)],
    );
    let file = Temp::with("array-expr-showcase.rc", &source);
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn array_expr_reads_nested_bounds_and_fi_run_forward_and_reverse() {
    let header = "edition \"2027\"\na: [u32; 2]\nb: [u32; 2]\ni: u32\nj: u32\nout: u32\n";
    for (body, before, after, out) in [
        ("out += b[a[i]]", vec![1, 0, 3, 7], vec![1, 0, 3, 7], 7),
        ("out += a[i + b[j]]", vec![3, 7, 1, 0], vec![3, 7, 1, 0], 7),
        (
            "if a[i] { out += 1 } fi b[j]",
            vec![5, 0, 3, 0],
            vec![5, 0, 3, 0],
            1,
        ),
        (
            "if a[i] { a[i] <=> b[j] } fi a[i]",
            vec![5, 0, 3, 0],
            vec![3, 0, 5, 0],
            0,
        ),
    ] {
        let source = vectors(
            &format!("{header}fn main() {{ {body} }}"),
            &[],
            &before,
            &after,
            &[("out", out)],
        );
        let file = Temp::with("array-expr-nested.rc", &source);
        let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
        assert_eq!(result.code, Exit::Ok, "{source}\n{result:?}");
    }
    for (body, memory, index) in [
        ("out += a[i]", "1,0,3,0", 2),
        ("out += a[i]", "1,0,3,0", u32::MAX),
        ("out += b[a[i]]", "2,0,3,0", 0),
        ("if a[i] { skip } fi b[j]", "5,0,0,0", 0),
    ] {
        let source = format!("{header}fn main() {{ {body} }}");
        let parsed = recant_syntax::parse_checked(&source).unwrap();
        let mut words = vec![0; parsed.vars.len()];
        words[0] = index;
        let store = format!(
            "{} m {memory}",
            words
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",")
        );
        let file = Temp::with("array-expr-stop.rc", &source);
        for engine in ["mir", "emu"] {
            for backward in [false, true] {
                let mut args = vec![
                    "run",
                    file.path().to_str().unwrap(),
                    "--engine",
                    engine,
                    "--store",
                    &store,
                ];
                if backward {
                    args.push("--backward");
                }
                let result = recant(&args);
                assert_eq!(result.code, Exit::Stop, "{body}: {result:?}");
                assert!(result.out.contains("SAssert"), "{result:?}");
            }
        }
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: per-feature bindgen native compile"]
fn array_expr_reads_bindgen_c99_ubsan_and_safe_rust() {
    let source = "edition \"2027\"\na: [u32; 2]\nb: [u32; 2]\ndst: [u32; 2]\ni: u32\nout: u32\nfn main() { out += b[a[i]]; dst[i] += a[i] * b[i]; if a[i] { out += 1 } fi b[i] }";
    let file = Temp::with("array-expr-bindgen.rc", source);
    let paths: Vec<String> = [
        "a[0]", "a[1]", "b[0]", "b[1]", "dst[0]", "dst[1]", "i", "out",
    ]
    .map(str::to_owned)
    .into();
    let before = [1, 0, 3, 7, 0, 0, 0, 0];
    let after = [1, 0, 3, 7, 3, 0, 0, 8];
    for lang in ["c", "rust"] {
        let bindings = recant(&[
            "bindgen",
            file.path().to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "kernel",
        ]);
        assert_eq!(bindings.code, Exit::Ok, "{bindings:?}");
        let mut body = case(lang, &paths, &before, &Outcome::Ok(after.into()), false)
            + &case(lang, &paths, &after, &Outcome::Ok(before.into()), true);
        for (index, value) in [(6, 2), (2, 0)] {
            for backward in [false, true] {
                let mut invalid = before;
                invalid[index] = value;
                body += &case(
                    lang,
                    &paths,
                    &invalid,
                    &Outcome::Stop("SAssert".into()),
                    backward,
                );
            }
        }
        compile_with_c_flags(
            lang,
            &bindings.out,
            &body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=undefined"],
        );
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: per-feature bindgen native compile"]
fn array_expr_reads_bindgen_showcase_wide_locals_shared_and_conditions() {
    let file = Temp::with("array-expr-showcase-native.rc", SHOWCASE);
    for lang in ["c", "rust"] {
        let bindings = recant(&[
            "bindgen",
            file.path().to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "kernel",
        ]);
        assert_eq!(bindings.code, Exit::Ok, "{bindings:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; s.j = 1; assert(kernel_forward(&s) == 0); assert(s.out == 24); assert(s.out64 == UINT64_C(8589934596)); assert(s.wide_dst[0] == UINT64_C(4294967297)); assert(s.product[0][0] == 6); assert(s.dst[0] == 4); assert(kernel_backward(&s) == 0); assert(s.out == 0 && s.out64 == 0 && s.j == 1); for (int k = 0; k < 2; k++) { assert(s.a[k] == 0 && s.b[k] == 0 && s.dst[k] == 0 && s.w[k] == 0 && s.wide_dst[k] == 0 && s.s.a[k] == 0 && s.pts[k].x == 0); for (int l = 0; l < 2; l++) { assert(s.lhs[k][l] == 0 && s.rhs[k][l] == 0 && s.product[k][l] == 0); } }"
        } else {
            "let mut s = KernelState::default(); s.j = 1; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, 24); assert_eq!(s.out64, 8589934596); assert_eq!(s.wide_dst[0], 4294967297); assert_eq!(s.product[0][0], 6); assert_eq!(s.dst[0], 4); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        compile_with_c_flags(
            lang,
            &bindings.out,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=undefined"],
        );
    }
}

#[test]
fn array_expr_reads_signed_wide_and_each_matrix_axis() {
    let source = "edition \"2027\"\na: [i64; 2]\nout: i64\nfn main() { out += a[0] + a[1]; local w: i64 = a[0] { out += w } delocal w = a[0] }";
    let source = vectors(
        source,
        &[],
        &[u32::MAX, u32::MAX, 2, 0],
        &[u32::MAX, u32::MAX, 2, 0],
        &[],
    );
    let file = Temp::with("array-expr-signed.rc", &source);
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let source = "edition \"2027\"\na: [[u32; 2]; 2]\ni: u32\nj: u32\nout: u32\nfn main() { out += a[i][j] }";
    let parsed = recant_syntax::parse_checked(source).unwrap();
    let file = Temp::with("array-expr-axis.rc", source);
    for index in [0, 1] {
        let mut words = vec![0; parsed.vars.len()];
        words[index] = 2;
        let store = format!(
            "{} m 0,0,0,0",
            words
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",")
        );
        for engine in ["mir", "emu"] {
            for backward in [false, true] {
                let mut args = vec![
                    "run",
                    file.path().to_str().unwrap(),
                    "--engine",
                    engine,
                    "--store",
                    &store,
                ];
                if backward {
                    args.push("--backward");
                }
                let result = recant(&args);
                assert_eq!(result.code, Exit::Stop, "{result:?}");
                assert!(result.out.contains("SAssert"), "{result:?}");
            }
        }
    }
}

#[test]
fn array_xor_with_an_operator_after_the_read_is_an_update_on_every_engine() {
    let header = "edition \"2027\"\nstruct R { a: [u32; 2] }\nmsg: [u32; 2]\nr: R\nw: u32\nat: u32\nmask: u32\nflag: bool\n";
    let program = |body: &str| format!("{header}fn main() {{\n{body}\n}}\n");
    let mir = |body: &str| {
        let file = Temp::with("array-xor-operand.rc", &program(body));
        let r = recant(&["mir", file.path().to_str().unwrap()]);
        assert_eq!(r.code, Exit::Ok, "{body}: {r:?}");
        r.out
    };
    for op in ["&", "+", "^", ">>"] {
        let read = format!("w ^= msg[at] {op} mask");
        assert_eq!(
            mir(&read),
            mir(&format!("w ^= (msg[at]) {op} mask")),
            "{op}"
        );
    }
    assert_eq!(
        mir("flag ^= msg[at] > mask"),
        mir("flag ^= (msg[at]) > mask")
    );
    assert_eq!(mir("w ^= r.a[at] & mask"), mir("w ^= (r.a[at]) & mask"));
    assert_ne!(mir("w ^= msg[at]"), mir("w ^= (msg[at])"));
    let tmp = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("native-array-xor");
    std::fs::create_dir_all(&tmp).expect("a temporary directory");
    for body in [
        "w ^= msg[at] & mask\nw ^= msg[at] + mask\nw ^= msg[at] ^ mask\nw ^= msg[at] >> mask\nflag ^= msg[at] > mask\nw ^= r.a[at] & mask\nw ^= msg[at]",
        "w ^= mask & msg[at]\nw ^= mask + msg[at]\nw ^= mask ^ msg[at]\nw ^= (msg[at]) >> mask\nflag ^= mask < msg[at]\nw ^= mask & r.a[at]\nw ^= msg[at]",
    ] {
        let source = vectors(
            &program(body),
            &[("at", 1), ("mask", 5)],
            &[0, 61, 0, 7],
            &[0, 61, 0, 7],
            &[("w", 70), ("at", 1), ("mask", 5), ("flag", 1)],
        );
        let file = Temp::with("array-xor-operand-run.rc", &source);
        for engine in ["both", "native"] {
            let path = file.path().to_str().unwrap();
            let r = recant_native(&["test", path, "--engine", engine], &tmp, None);
            assert_eq!(r.code, Exit::Ok, "{engine} {body}: {r:?}");
            assert!(r.out.contains("1/1 vectors"), "{engine}: {r:?}");
        }
    }
}

use crate::bindgen_native::compile_with_c_flags;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

fn run(source: &str, stop: bool) {
    let parsed =
        recant_syntax::contracts::parse(source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    let store = vec![0; parsed.program.vars.len()];
    let words = parsed
        .arrays
        .iter()
        .map(|a| a.base + a.len)
        .max()
        .unwrap_or(0);
    let mem = vec![0; words as usize];
    let end = if stop {
        "stop SAssert".into()
    } else {
        format!("{store:?} m {mem:?}")
    };
    let file = Temp::with(
        "const-arrays.rc",
        &format!(
            "{source}\n// run: {store:?} m {mem:?} -> {end} with fuel 100000 with budget 100000\n"
        ),
    );
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{source}\n{result:?}");
}

fn check_runtime_scalars_and_oob(cases: &[(&str, &str)]) {
    for &(ty, values) in cases {
        let source = format!(
            "edition \"2027\"\nconst K: [{ty}; 3] = [{values}]\nout: {ty}\ni: word\n#[budget(erased_bits <= 0)]\nfn step() {{ out ^= K[i] }}\nfn main() {{ for j in 0..3 {{ i += j; cant step(); recant step(); with {{ let x: {ty} = K[i] }} do {{ out ^= x; out ^= x }}; i -= j }} }}"
        );
        run(&source, false);
        run(&source.replace("for j in 0..3", "for j in 0..4"), true);
    }
}

#[test]
fn const_arrays_runtime_narrow_scalar_types_and_oob() {
    check_runtime_scalars_and_oob(&[
        ("u8", "255, 0, 42"),
        ("i8", "-128, 127, -1"),
        ("u16", "65535, 0, 2"),
        ("i16", "-32768, 32767, -1"),
        ("bool", "true, false, true"),
    ]);
}

#[test]
fn const_arrays_runtime_wide_scalar_types_and_oob() {
    check_runtime_scalars_and_oob(&[
        ("word", "1, 2, 3"),
        ("u32", "1, 2, 3"),
        ("i32", "-4, 2, -1"),
        ("u64", "18446744073709551615, 4294967297, 0"),
        ("i64", "i64::MIN, -1, 9223372036854775807"),
    ]);
}

fn check_bulk_and_expr(types: &[&str]) {
    for &ty in types {
        let source = format!(
            "edition \"2027\"\nconst K: [{ty}; 3] = [1; 3]\na: [{ty}; 3]\nout: {ty}\ni: u32\nfn bulk(buf: &mut [{ty}; 3]) {{ buf ^= K }}\n#[budget(erased_bits <= 0)]\nfn step() {{ a ^= K; cant bulk(&mut a); local b: [{ty}; 3] {{ b ^= K; b ^= K }} delocal b; local x: {ty} = K[i] {{ out ^= x; out ^= x }} delocal x = K[i] }}\nfn main() {{ cant step(); recant step() }}"
        );
        run(&source, false);
        if ty != "bool" {
            run(
                &source.replace("a ^= K; cant bulk(&mut a)", "a += K; a -= K"),
                false,
            );
        }
    }
}

#[test]
fn const_arrays_bulk_narrow_and_expression_contexts() {
    check_bulk_and_expr(&["u8", "i8", "u16", "i16", "bool"]);
    run(
        "edition \"2027\"\nconst K: [u32; 2] = [2, 5]\ni: u32\nout: u32\nfn main() { out += K[i] + 1; out -= K[i] + 1; if K[i] == 2 { out += 1; out -= 1 } fi K[i] == 2; for j in 0..K[i] { out += j; out -= j } }",
        false,
    );
}

#[test]
fn const_arrays_bulk_wide_contexts() {
    check_bulk_and_expr(&["word", "u32", "i32", "u64", "i64"]);
}

#[test]
fn const_arrays_showcase_native_bindings() {
    let source = include_str!("../../../../spec/lang/ed2027/const_arrays.rc");
    run(source, false);
    let file = Temp::with("const-arrays-showcase.rc", source);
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
            "KernelState s = {0}; assert(kernel_forward(&s) == 0); assert(s.out == 0 && s.acc == 0 && s.wide == 0); assert(kernel_backward(&s) == 0); assert(s.out == 0 && s.acc == 0 && s.wide == 0);"
        } else {
            "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s, before); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        compile_with_c_flags(
            lang,
            &binding.out,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

#[test]
fn const_arrays_imported_runtime_and_bulk() {
    let library = Temp::with(
        "const-array-lib.rc",
        "edition \"2027\"\nconst K: [u32; 2] = [3, 5]\n",
    );
    let path = library.path().file_name().unwrap().to_str().unwrap();
    let source = format!(
        "edition \"2027\"\nimport \"{path}\" as lib\na: [u32; len(lib::K)]\nout: u32\ni: u32\nfn step() {{ out ^= lib::K[i]; a ^= lib::K }}\nfn main() {{ cant step(); recant step() }}"
    );
    let file = Temp::with("const-array-import.rc", &source);
    let parsed = recant_syntax::contracts::parse_file(file.path(), &source).unwrap();
    let store = vec![0; parsed.program.vars.len()];
    let source = format!(
        "{source}\n// run: {store:?} m [0, 0] -> {store:?} m [0, 0] with fuel 4096 with budget 4096\n"
    );
    std::fs::write(file.path(), source).unwrap();
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn const_arrays_forward_values_match_literal_tables() {
    for (ty, values, expected) in [
        ("u8", "0, 255, 42", vec![0u64, 255, 42]),
        (
            "i8",
            "-128, 127, -1",
            vec![u64::from((-128i32) as u32), 127, u64::from(u32::MAX)],
        ),
        ("bool", "true, false, true", vec![1, 0, 1]),
        (
            "u64",
            "0, 4294967297, 18446744073709551615",
            vec![0, 4294967297, u64::MAX],
        ),
        (
            "i64",
            "i64::MIN, -1, 9223372036854775807",
            vec![i64::MIN as u64, u64::MAX, i64::MAX as u64],
        ),
    ] {
        let source = format!(
            "edition \"2027\"\nconst K: [{ty}; 3] = [{values}]\nout: {ty}\ni: u32\n#[budget(erased_bits <= 0)]\nfn main() {{ out ^= K[i] }}"
        );
        let parsed = recant_syntax::contracts::parse(&source).unwrap();
        let mut source = source;
        let wide = matches!(ty, "u64" | "i64");
        for (i, value) in expected.iter().enumerate() {
            let mut before = vec![0; parsed.program.vars.len()];
            before[if wide { 2 } else { 1 }] = i as u32;
            let mut after = before.clone();
            after[0] = *value as u32;
            if wide {
                after[1] = (value >> 32) as u32;
            }
            source.push_str(&format!(
                "\n// run: {before:?} -> {after:?} with fuel 4096 with budget 4096\n"
            ));
        }
        let file = Temp::with("const-array-values.rc", &source);
        let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
        assert_eq!(result.code, Exit::Ok, "{source}\n{result:?}");
    }
}

#[test]
fn const_arrays_maximum_table_runtime_round_trip() {
    run(
        "edition \"2027\"\nconst K: [u64; 1024] = [4294967297; 1024]\nout: u64\ni: u32\n#[budget(erased_bits <= 0)]\nfn main() { i += 1023; out ^= K[i]; out ^= K[i]; i -= 1023 }",
        false,
    );
}

#[test]
fn const_arrays_legacy_boolean_spelling_still_resolves_declared_constants() {
    let source = "edition \"2027\"\nconst true = 7\nconst X = true\nout: u32\nfn main() { out += X }\n// run: [0] -> [7] with fuel 64 with budget 64\n";
    let file = Temp::with("const-array-compat.rc", source);
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

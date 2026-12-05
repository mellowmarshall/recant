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
        "multi-dim.rc",
        &format!(
            "{source}\n// run: {store:?} m {mem:?} -> {end} with fuel 1000000 with budget 1000000\n"
        ),
    );
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{source}\n{result:?}");
}

#[test]
fn multi_dim_runtime_roundtrip_and_axis_bounds() {
    for ty in ["u32", "i32", "u8", "i8", "u16", "i16", "bool", "u64", "i64"] {
        let source = format!(
            "edition \"2027\"\nconst K: [[{ty}; 4]; 3] = [[1; 4]; 3]\nmat: [[{ty}; 4]; 3]\nx: {ty}\nr: u32\nc: u32\n#[budget(erased_bits <= 0)]\nfn step() {{ mat ^= K; mat[r][c] ^= 1; x <=> mat[r][c]; x ^= mat[r][c]; x ^= K[r][c] }}\nfn main() {{ cant step(); recant step() }}"
        );
        run(&source, false);
        for init in ["c += 4", "r += 3", "r += 0x40000000"] {
            run(
                &source.replace(
                    "cant step(); recant step()",
                    &format!("{init}; cant step()"),
                ),
                true,
            );
        }
        run(
            &source.replace("mat[r][c] ^= 1", "mat[r][c] <=> mat[r][c]"),
            true,
        );
    }
}

#[test]
fn multi_dim_showcase_and_native_layout() {
    run(
        include_str!("../../../../spec/lang/ed2027/multi_dim_arrays.rc"),
        false,
    );
    let source = "edition \"2027\"\nmat: [[u32; 4]; 3]\ng: [[i64; 3]; 2]\nfn main() { mat[2][3] += 7; g[1][2] += 4294967297; local scratch: [[u32; 2]; 2] { scratch[1][1] ^= 3; scratch[1][1] ^= 3 } delocal scratch }";
    let file = Temp::with("multi-dim-host.rc", source);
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
        assert!(!binding.out.contains("pub scratch"));
        let body = if lang == "c" {
            assert!(binding.out.contains("uint32_t mat[3][4];"));
            assert!(binding.out.contains("int64_t g[2][3];"));
            "KernelState s = {0}; s.mat[1][2] = 19; assert(kernel_forward(&s) == 0); assert(s.mat[1][2] == 19 && s.mat[2][3] == 7 && s.g[1][2] == 4294967297LL); assert(kernel_backward(&s) == 0); assert(s.mat[1][2] == 19 && s.mat[2][3] == 0 && s.g[1][2] == 0);"
        } else {
            assert!(binding.out.contains("pub mat: [[u32; 4]; 3]"));
            assert!(binding.out.contains("pub g: [[i64; 3]; 2]"));
            "let mut s = KernelState::default(); s.mat[1][2] = 19; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!((s.mat[1][2], s.mat[2][3], s.g[1][2]), (19, 7, 4294967297)); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        compile_with_c_flags(
            lang,
            &binding.out,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
        let file = Temp::with(
            "multi-dim-showcase.rc",
            include_str!("../../../../spec/lang/ed2027/multi_dim_arrays.rc"),
        );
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
            "KernelState s = {0}; assert(kernel_forward(&s) == 0); assert(s.out == 0 && s.grid[2][1] == 0); assert(kernel_backward(&s) == 0);"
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
fn multi_dim_transpose_matches_row_major_reference() {
    let source = "edition \"2027\"\nmat: [[u32; 3]; 3]\nfn transpose<const N: u32>(a: &mut [[u32; N]; N]) { for r in 0..N { for c in (r + 1)..N { a[r][c] <=> a[c][r] } } }\nfn main() { cant transpose(&mut mat) }";
    let parsed = recant_syntax::contracts::parse(source).unwrap();
    let store = vec![0; parsed.program.vars.len()];
    let file = Temp::with(
        "multi-dim-transpose.rc",
        &format!(
            "{source}\n// run: {store:?} m [1,2,3,4,5,6,7,8,9] -> {store:?} m [1,4,7,2,5,8,3,6,9] with fuel 1000000 with budget 1000000\n"
        ),
    );
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn multi_dim_imported_constant_matrix() {
    let library = Temp::with(
        "matrix-library.rc",
        "edition \"2027\"\nconst M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\n",
    );
    let name = library.path().file_name().unwrap().to_str().unwrap();
    let source = format!(
        "edition \"2027\"\nimport \"{name}\" as lib\nmat: [[u32; 2]; 2]\nr: u32\nc: u32\nx: u32\nfn step() {{ mat ^= lib::M; x ^= lib::M[r][c] }}\nfn main() {{ cant step(); recant step() }}"
    );
    let file = Temp::with("multi-dim-import.rc", &source);
    let parsed = recant_syntax::contracts::parse_file(file.path(), &source).unwrap();
    let store = vec![0; parsed.program.vars.len()];
    std::fs::write(file.path(), format!("{source}\n// run: {store:?} m [0,0,0,0] -> {store:?} m [0,0,0,0] with fuel 1000000 with budget 1000000\n")).unwrap();
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn multi_dim_constant_values_and_rank_three() {
    let source = "edition \"2027\"\nconst M: [[[u32; 2]; 2]; 2] = [[[1, 2], [3, 4]], [[5, 6], [7, 8]]]\ncube: [[[u32; 2]; 2]; 2]\nr: u32\nc: u32\nk: u32\nout: u32\nfn main() { r += 1; c += 1; k += 1; cube ^= M; out ^= M[r][c][k]; cube[1][0][1] += len(cube[0][0]) }";
    let parsed = recant_syntax::contracts::parse(source).unwrap();
    let store = vec![0; parsed.program.vars.len()];
    let mut end = store.clone();
    for (name, value) in [("r", 1), ("c", 1), ("k", 1), ("out", 8)] {
        end[parsed
            .program
            .vars
            .iter()
            .position(|n| n.text == name)
            .unwrap()] = value;
    }
    let file = Temp::with(
        "multi-dim-cube.rc",
        &format!(
            "{source}\n// run: {store:?} m [0,0,0,0,0,0,0,0] -> {end:?} m [1,2,3,4,5,8,7,8] with fuel 1000000 with budget 1000000\n"
        ),
    );
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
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
            "KernelState s = {0}; assert(kernel_forward(&s) == 0); assert(s.out == 8 && s.cube[1][0][1] == 8 && s.cube[0][1][0] == 3); assert(kernel_backward(&s) == 0); assert(s.out == 0 && s.cube[1][0][1] == 0);"
        } else {
            "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!((s.out, s.cube[1][0][1], s.cube[0][1][0]), (8, 8, 3)); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        compile_with_c_flags(
            lang,
            &binding.out,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
    for init in ["r += 2", "c += 2", "k += 2", "r += 0x80000000"] {
        let src = format!(
            "edition \"2027\"\nconst M: [[[u32; 2]; 2]; 2] = [[[1; 2]; 2]; 2]\nr: u32\nc: u32\nk: u32\nout: u32\nfn main() {{ {init}; out ^= M[r][c][k] }}"
        );
        run(&src, true);
    }
}

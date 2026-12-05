use crate::bindgen_native::compile_with_c_flags;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

fn run_source(source: &str, expected: Option<u32>, dirty: Option<usize>) {
    let parsed = recant_syntax::contracts::parse(source).unwrap();
    let before = vec![0; parsed.program.vars.len()];
    let mut after = before.clone();
    if let Some(value) = expected {
        after[0] = value;
    }
    let words = parsed
        .arrays
        .iter()
        .map(|a| a.base + a.len)
        .max()
        .unwrap_or(0);
    let mut memory = vec![0; words as usize];
    if let Some(index) = dirty {
        memory[index] = 1;
    }
    let end = expected.map_or_else(
        || "stop SAssert".into(),
        |_| format!("{after:?} m {memory:?}"),
    );
    let source = format!(
        "{source}\n// run: {before:?} m {memory:?} -> {end} with fuel 4096 with budget 4096\n"
    );
    let file = Temp::with("local-arrays-run.rc", &source);
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{source}\n{result:?}");
}

#[test]
fn local_arrays_all_scalar_lanes_round_trip_and_dirty_entry_exit() {
    for ty in [
        "word", "u32", "i32", "u16", "i16", "u8", "i8", "bool", "u64", "i64",
    ] {
        let value = if matches!(ty, "u64" | "i64") {
            "4294967297"
        } else {
            "1"
        };
        let body = format!("b[0] ^= {value}; b[0] <=> b[3]; b[3] ^= {value}");
        let source = format!(
            "edition \"2027\"\nout: u32\n#[budget(erased_bits <= 0)]\nfn step() {{ local b: [{ty}; 4] {{ {body} }} delocal b }}\nfn main() {{ cant step(); cant step(); recant step(); recant step() }}"
        );
        run_source(&source, Some(0), None);
        let dirty = source.replace(&body, &format!("b[3] ^= {value}"));
        run_source(&dirty, None, None);
        let lanes = if matches!(ty, "u64" | "i64") { 8 } else { 4 };
        for index in 0..lanes {
            run_source(&source, None, Some(index));
        }
    }
}

#[test]
fn local_arrays_record_recursion_and_sequential_reuse() {
    let header = "edition \"2027\"\nstruct Ring<const N: u32> { buf: [u32; N] }\nout: u32\n";
    for (binding, update) in [("b: [u32; 4]", "b[3]"), ("b: Ring<4>", "b.buf[3]")] {
        let step = format!("local {binding} {{ {update} += 1; {update} -= 1 }} delocal b");
        let source = format!(
            "{header}fn step() {{ {step} }}\nfn main() {{ cant step(); cant step(); recant step(); recant step() }}"
        );
        run_source(&source, Some(0), None);
        run_source(
            &source.replace(&format!("{update} -= 1"), "skip"),
            None,
            None,
        );
        run_source(
            &source.replace(&format!("{update} -= 1"), "cant step()"),
            None,
            None,
        );
    }
}

#[test]
fn local_arrays_borrows_records_and_with_specializations() {
    let source = "edition \"2027\"\nstruct Ring { buf: [u32; 4], wide: [u64; 2] }\nstruct Nested { ring: Ring }\nout: u32\nother: Ring\nimpl Ring { fn advance(&mut self) { self.buf[0] += 3; self.wide[1] += 4294967297 } }\nfn fill<const N: u32>(b: &mut [u32; N]) { b[0] += 7 }\nfn read<const N: u32>(b: &[u32; N], dst: &mut u32) { dst ^= b[0] }\nfn record(r: &Ring, dst: &mut u32) { dst ^= r.buf[0] }\nfn work(r: &mut Ring, dst: &mut u32) { local b: [u32; 4] { cant fill(&mut b); cant read(&b, &mut dst); recant fill(&mut b) } delocal b; cant r.advance(); cant record(&r, &mut dst); recant r.advance() }\n#[budget(erased_bits <= 0)]\nfn main() { with { let b: [u32; 4]; cant fill(&mut b) } do { cant read(&b, &mut out) }; with { let r: Ring; cant r.advance() } do { cant record(&r, &mut out) }; local r: Ring { cant work(&mut r, &mut out); cant work(&mut other, &mut out); cant r.advance(); r <=> other; cant record(&other, &mut out); r <=> other; recant r.advance(); cant fill(&mut r.buf); recant fill(&mut r.buf) } delocal r; local r: Nested { cant r.ring.advance(); recant r.ring.advance() } delocal r }";
    run_source(source, Some(7), None);
    let file = Temp::with("local-arrays-borrows.rc", source);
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
            "KernelState s = {0}; assert(kernel_forward(&s) == 0); assert(s.out == 7); assert(s.other.buf[0] == 0 && s.other.wide[1] == 0); assert(kernel_backward(&s) == 0); assert(s.out == 0);"
        } else {
            "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, 7); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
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
fn local_arrays_imported_storage_is_distinct() {
    for record in [false, true] {
        let adapt = |source: &str| {
            if record {
                source
                    .replacen("fn ", "struct Ring { buf: [u32; 4] }\nfn ", 1)
                    .replace("local b: [u32; 4]", "local b: Ring")
                    .replace("b[", "b.buf[")
            } else {
                source.to_owned()
            }
        };
        let dir = Temp::new("local-arrays-imports");
        std::fs::create_dir_all(dir.path()).unwrap();
        std::fs::write(dir.path().join("first.rc"), adapt("edition \"2027\"\nfn read(dst: &mut u32) { local b: [u32; 4] { b[0] += 3; dst ^= b[0]; b[0] -= 3 } delocal b }")).unwrap();
        std::fs::write(dir.path().join("second.rc"), adapt("edition \"2027\"\nimport \"first.rc\" as first\nfn read(dst: &mut u32) { local b: [u32; 4] { b[0] += 5; cant first::read(&mut dst); dst ^= b[0]; b[0] -= 5 } delocal b }")).unwrap();
        let path = dir.path().join("main.rc");
        let source = "edition \"2027\"\nimport \"second.rc\" as second\nout: u32\nfn main() { local b: [u32; 4] { b[0] += 7; cant second::read(&mut out); out ^= b[0]; b[0] -= 7 } delocal b }";
        let source = adapt(source);
        std::fs::write(&path, &source).unwrap();
        let parsed = recant_syntax::contracts::parse_file(&path, &source).unwrap();
        let before = vec![0; parsed.program.vars.len()];
        let mut after = before.clone();
        after[0] = 1;
        assert_eq!(parsed.arrays.len(), 3);
        let memory = vec![0; 12];
        std::fs::write(&path, format!("{source}\n// run: {before:?} m {memory:?} -> {after:?} m {memory:?} with fuel 4096 with budget 4096\n")).unwrap();
        let result = recant(&["test", path.to_str().unwrap(), "--engine", "both"]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
}

#[test]
fn local_arrays_showcase_and_host_abi_round_trip() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/local_arrays.rc");
    let source = std::fs::read_to_string(&path).unwrap();
    let checked = recant(&["check", path.to_str().unwrap()]);
    assert_eq!(checked.code, Exit::Ok, "{checked:?}");
    let parsed = recant_syntax::contracts::parse_file(&path, &source).unwrap();
    let before = vec![0; parsed.program.vars.len()];
    let mut after = before.clone();
    after[0] = 1;
    let words = parsed.arrays.iter().map(|a| a.base + a.len).max().unwrap();
    let memory = vec![0; words as usize];
    let layout = recant_syntax::host_layout::read_file(&path, &source).unwrap();
    assert_eq!(
        layout
            .globals
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>(),
        ["data", "out"]
    );
    assert!(words > 4);
    let file = Temp::with(
        "local-arrays-showcase.rc",
        &format!(
            "{source}\n// run: {before:?} m {memory:?} -> {after:?} m {memory:?} with fuel 4096 with budget 4096\n"
        ),
    );
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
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
            "KernelState s = {0}; s.data[0] = 19; assert(kernel_forward(&s) == 0); assert(s.out == 1 && s.data[0] == 19); assert(kernel_backward(&s) == 0); assert(s.out == 0 && s.data[0] == 19);"
        } else {
            "let mut s = KernelState::default(); s.data[0] = 19; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, 1); assert_eq!(s.data[0], 19); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        compile_with_c_flags(
            lang,
            &binding.out,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

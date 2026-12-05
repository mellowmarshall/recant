use crate::bindgen_native::compile_with_c_flags;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SHOWCASE: &str = include_str!("../../../../spec/lang/ed2027/composite_locals.rc");

#[test]
fn composite_locals_four_engines_showcase() {
    let parsed = recant_syntax::contracts::parse(SHOWCASE).unwrap();
    let before = vec![0; parsed.program.vars.len()];
    let mut after = before.clone();
    after[0] = 22;
    let words = parsed
        .arrays
        .iter()
        .map(|a| a.base + a.len)
        .max()
        .unwrap_or(0);
    let memory = vec![0; words as usize];
    let source = format!(
        "{SHOWCASE}\n// run: {before:?} m {memory:?} -> {after:?} m {memory:?} with fuel 4096 with budget 4096\n"
    );
    let file = Temp::with("composite-locals.rc", &source);
    let path = file.path().to_str().unwrap();
    let result = recant(&["test", path, "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{source}\n{result:?}");
    for lang in ["c", "rust"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; s.src.x = 9; assert(kernel_forward(&s) == 0); assert(s.out == 31 && s.src.x == 9); assert(kernel_backward(&s) == 0); assert(s.out == 0 && s.src.x == 9);"
        } else {
            "let mut s = KernelState::default(); s.src.x = 9; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, 31); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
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
fn composite_locals_wrong_delocal_stops_without_caller_changes() {
    let source = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nout: u32\nfn main() { local p: Point = Point { x: 1, y: 2 } { p.x += 4 } delocal p = Point { x: 6, y: 2 } }";
    let parsed = recant_syntax::contracts::parse(source).unwrap();
    let (module, _) = recant_mir::lower::lower_contracted(&parsed).unwrap();
    let checked = recant_mir::wf::check(&module).unwrap();
    let compiled = recant_backend::compile_mem(&checked, 0).unwrap();
    let mut words = vec![0; module.vars.len()];
    words[0] = 19;
    for backward in [false, true] {
        let dir = if backward {
            recant_mir::ir::Dir::Backward
        } else {
            recant_mir::ir::Dir::Forward
        };
        let state = recant_mir::interp::State::flat(module.vars.len(), &words).unwrap();
        let (stop, before) =
            recant_mir::interp::run_before_stop(&checked, dir, 4096, 4096, state).unwrap_err();
        assert_eq!(stop, recant_mir::interp::Stop::Assert);
        assert_eq!(before.state.unwrap().words()[0], 19);
        let dir = if backward {
            recant_emu::machine::Dir::Backward
        } else {
            recant_emu::machine::Dir::Forward
        };
        let recant_backend::exec::Outcome::Assert(at) =
            compiled.run(compiled.load(&words, dir), 1_000_000)
        else {
            panic!("expected SAssert");
        };
        assert_eq!(compiled.store(&at)[0], 19);
    }
    let native_source = source.replace("p.x += 4", "p.x += 4; out += p.x");
    let native_file = Temp::with("composite-locals-stop-caller.rc", &native_source);
    let path = native_file.path().to_str().unwrap();
    for lang in ["c", "rust"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; s.out = 19; assert(kernel_forward(&s) == 1); assert(s.out == 19); assert(kernel_backward(&s) == 1); assert(s.out == 19);"
        } else {
            "let mut s = KernelState::default(); s.out = 19; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Err(RecantStop::SAssert)); assert_eq!(s, before); assert_eq!(kernel_backward(&mut s), Err(RecantStop::SAssert)); assert_eq!(s, before);"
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
fn composite_locals_formatter_doc_lint() {
    let file = Temp::with("composite-locals-tools.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["fmt", "--check", path],
        vec!["doc", path, "--json"],
        vec!["lint", path, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
        assert!(!result.out.contains("manual-uncompute"), "{result:?}");
    }
}

#[test]
fn composite_locals_nested_and_indexed_copies_four_engines() {
    let source = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nstruct Bundle { p: Point, pair: (i8, (bool, i64)), wide: u64 }\nconst PTS: [Point; 2] = [Point { x: 3, y: 4 }; 2]\nout: u32\npoints: [Point; 2]\ni: u32\n#[budget(erased_bits <= 0)]\nfn main() { with { let p: Point = PTS[i]; let q: Point = points[i]; let b: Bundle = Bundle { p: p, pair: (-128, (true, -9223372036854775808)), wide: 18446744073709551615 }; let a: [Point; 2] = [p, q]; let nested: [[u32; 2]; 2] = [[1, 2], [3, 4]] } do { assert b.p.x == 3 && b.wide == 18446744073709551615 && b.pair.1.1 == -9223372036854775808; out += a[0].x + a[1].y + nested[1][1] }; local t: (u32, u64) = (3, 4294967297) { t.0 += 2; out += t.0 } delocal t = (5, 4294967297) }";
    let parsed = recant_syntax::contracts::parse(source).unwrap();
    let before = vec![0; parsed.program.vars.len()];
    let mut after = before.clone();
    after[0] = 12;
    let words = parsed
        .arrays
        .iter()
        .map(|a| a.base + a.len)
        .max()
        .unwrap_or(0);
    let memory = vec![0; words as usize];
    let source = format!(
        "{source}\n// run: {before:?} m {memory:?} -> {after:?} m {memory:?} with fuel 4096 with budget 4096\n"
    );
    let file = Temp::with("composite-locals-nested.rc", &source);
    let path = file.path().to_str().unwrap();
    let result = recant(&["test", path, "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for lang in ["c", "rust"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; s.i = 1; s.points[1].y = 8; assert(kernel_forward(&s) == 0); assert(s.out == 20); assert(kernel_backward(&s) == 0); assert(s.out == 0 && s.points[1].y == 8 && s.i == 1);"
        } else {
            "let mut s = KernelState::default(); s.i = 1; s.points[1].y = 8; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, 20); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        compile_with_c_flags(
            lang,
            &binding.out,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

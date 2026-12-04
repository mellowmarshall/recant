use crate::bindgen_native::compile_with_c_flags;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

#[test]
fn local_records_showcase_both_engines_and_native_round_trips() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/local_records_and_indexed_methods.rc");
    let file = path.to_str().unwrap();
    let result = recant(&["test", file, "--engine", "both", "--json"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let source = std::fs::read_to_string(&path).unwrap();
    let vectors = recant_syntax::runs::runs(&source).unwrap();
    let (profile, exit) = recant_cli::profile::profile(
        file,
        None,
        &crate::profile::opts(&vectors[1].start, 128, 128),
        false,
    )
    .unwrap();
    assert_eq!(exit, Exit::Ok);
    for level in [&profile.rmir, &profile.pisa] {
        assert!(level.finished());
        assert_eq!(level.get(recant_cli::profile::Class::Burn), 0);
    }
    for lang in ["c", "rust"] {
        let binding = recant(&["bindgen", file, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; s.i = 2; s.dx = 3; s.pts[2].x = 5; s.mesh.pts[2].x = 7; assert(kernel_forward(&s) == 0); assert(s.out == 17); assert(s.pts[2].x == 8); assert(kernel_backward(&s) == 0); assert(s.out == 0); assert(s.pts[2].x == 5); assert(s.mesh.pts[2].x == 7); assert(s.dx == 3 && s.i == 2);"
        } else {
            "let mut s = KernelState::default(); s.i = 2; s.dx = 3; s.pts[2].x = 5; s.mesh.pts[2].x = 7; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, 17); assert_eq!(s.pts[2].x, 8); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        compile_with_c_flags(
            lang,
            &binding.out,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
    for args in [
        vec!["doc", file, "--json"],
        vec!["doc", file, "--format", "md"],
        vec!["doc", file, "--format", "html"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert!(result.out.contains("Point::translate"));
    }
}

#[test]
fn local_records_imported_private_types_and_padded_diagnostics() {
    let dir = Temp::new("local-records-imports");
    std::fs::create_dir_all(dir.path()).unwrap();
    let leaf = "edition \"2027\"\nstruct Point { x: u32 }\nenum Mode { Idle, Add(u32) }\nimpl Point { fn add(&mut self, dx: &u32) { self.x += dx } }\nimpl Mode { fn step(self) { match self { Mode::Idle => {}, Mode::Add(value) => { value += 1 } } } }\n";
    std::fs::write(dir.path().join("leaf.rc"), leaf).unwrap();
    let mid = "edition \"2027\"\nimport \"leaf.rc\" as private\ntype Point = private::Point\ntype Mode = private::Mode\nfn process<const N: u32>(p: &mut [Point; N * 2], dx: &u32, out: &mut u32) { local tmp: Point { cant tmp.add(&dx); out += tmp.x; recant tmp.add(&dx) } delocal tmp; cant p[1].add(&dx) }\nfn inspect(out: &mut u32) { with { let tmp: Point; tmp.x += 2 } do { out += tmp.x } }\n";
    let mid_path = dir.path().join("mid.rc");
    std::fs::write(&mid_path, format!("{}{mid}", "\n".repeat(4096))).unwrap();
    let source = "edition \"2027\"\nimport \"mid.rc\" as lib\npts: [lib::Point; 4]\nmodes: [lib::Mode; 2]\ndx: u32\nout: u32\nfn main() { cant lib::process::<2>(&mut pts, &dx, &mut out); cant lib::inspect(&mut out); cant modes[1].step() }\n";
    let main = dir.path().join("main.rc");
    std::fs::write(&main, source).unwrap();
    for lang in ["c", "rust"] {
        let result = recant(&[
            "bindgen",
            main.to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "kernel",
        ]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; s.dx = 3; s.modes[1].tag = 1; s.modes[1].p0 = 9; assert(kernel_forward(&s) == 0); assert(s.pts[1].x == 3 && s.out == 5 && s.modes[1].p0 == 10); assert(kernel_backward(&s) == 0); assert(s.pts[1].x == 0 && s.out == 0 && s.modes[1].p0 == 9);"
        } else {
            "let mut s = KernelState::default(); s.dx = 3; s.modes[1].tag = 1; s.modes[1].p0 = 9; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.pts[1].x, 3); assert_eq!(s.out, 5); assert_eq!(s.modes[1].p0, 10); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        compile_with_c_flags(
            lang,
            &result.out,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
    let result = recant(&["doc", main.to_str().unwrap(), "--json"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for bad in [
        "cant p[1].absent()",
        "cant private::Point::add(&mut p[1], &p[0].x)",
    ] {
        std::fs::write(
            &mid_path,
            format!(
                "{}{}",
                "\n".repeat(4096),
                mid.replace("cant p[1].add(&dx)", bad)
            ),
        )
        .unwrap();
        let errors = recant_syntax::parse_file_checked(&main, source).unwrap_err();
        for error in &errors {
            assert!(
                error.span.start <= error.span.end && error.span.end <= source.len(),
                "{error:?}"
            );
            assert!(
                !error.message.contains("$0::") && !error.message.contains("$1::"),
                "{error:?}"
            );
        }
        let checked = recant(&["check", main.to_str().unwrap(), "--json"]);
        assert_eq!(checked.code, Exit::Diagnostics, "{checked:?}");
    }
}

#[test]
fn local_records_nonzero_delocal_and_bounds_stop_in_both_engines() {
    for body in [
        "local tmp: P { tmp.x += 1 } delocal tmp",
        "cant pts[2].bump()",
    ] {
        let source = format!(
            "edition \"2027\"\nstruct P {{ x: u32 }}\npts: [P; 2]\nimpl P {{ fn bump(&mut self) {{ self.x += 1 }} }}\nfn main() {{ {body} }}\n"
        );
        let program = recant_syntax::parse_checked(&source).unwrap();
        let store = vec![0; program.vars.len()];
        let memory = if body.starts_with("cant") {
            " m [0, 0]"
        } else {
            ""
        };
        let source = format!(
            "{source}// run: {store:?}{memory} -> stop SAssert with fuel 128 with budget 128\n"
        );
        let file = Temp::with("local-records-stop.rc", &source);
        let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
}

#[test]
fn local_records_nested_wide_and_enum_native_round_trips() {
    let source = "edition \"2027\"\nstruct Point { x: u32, wide: u64 }\nstruct Line { origin: Point }\nenum Mode { Idle, Add(u64) }\npts: [Line; 2]\nmodes: [Mode; 2]\nout: u64\nimpl Point { fn step(&mut self) { self.wide += 4294967297; self.x += 2 } }\nimpl Mode { fn step(self) { match self { Mode::Idle => {}, Mode::Add(value) => { value += 4294967297 } } } }\nfn read(p: &Point, dst: &mut u64) { dst += p.wide }\nfn main() { local tmp: Line { cant tmp.origin.step(); cant read(&tmp.origin, &mut out); recant tmp.origin.step() } delocal tmp; local tmp: Mode { tmp.tag ^= 1; cant tmp.step(); match tmp { Mode::Idle => {}, Mode::Add(value) => { out += value } }; recant tmp.step(); tmp.tag ^= 1 } delocal tmp; cant pts[1].origin.step(); cant read(&pts[1].origin, &mut out); cant modes[1].step() }\n";
    let file = Temp::with("local-records-wide.rc", source);
    let program = recant_syntax::parse_checked(source).unwrap();
    let before = vec![0; program.vars.len()];
    let mut after = before.clone();
    after[0] = 3;
    after[1] = 3;
    let mut memory = vec![0; 12];
    memory[7] = 1;
    let mut end = memory.clone();
    for (index, value) in [(1, 2), (4, 1), (5, 1), (9, 1), (11, 1)] {
        end[index] = value;
    }
    std::fs::write(file.path(), format!("{source}// run: {before:?} m {memory:?} -> {after:?} m {end:?} with fuel 128 with budget 128\n")).unwrap();
    let tested = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(tested.code, Exit::Ok, "{tested:?}");
    for lang in ["c", "rust"] {
        let result = recant(&[
            "bindgen",
            file.path().to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "kernel",
        ]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; s.modes[1].tag = 1; assert(kernel_forward(&s) == 0); assert(s.out == UINT64_C(12884901891)); assert(s.pts[1].origin.wide == UINT64_C(4294967297)); assert(s.modes[1].p0 == 1 && s.modes[1].p1 == 1); assert(kernel_backward(&s) == 0); assert(s.out == 0 && s.pts[1].origin.wide == 0 && s.pts[1].origin.x == 0 && s.modes[1].p0 == 0 && s.modes[1].p1 == 0 && s.modes[1].tag == 1);"
        } else {
            "let mut s = KernelState::default(); s.modes[1].tag = 1; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, 12884901891); assert_eq!(s.pts[1].origin.wide, 4294967297); assert_eq!(s.modes[1].p0, 1); assert_eq!(s.modes[1].p1, 1); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        compile_with_c_flags(
            lang,
            &result.out,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

#[test]
fn local_records_and_indexed_calls_meet_zero_erasure_budget() {
    let source = concat!(
        "edition \"2027\"\n",
        "struct Point { x: u32, y: u32 }\n",
        "pts: [Point; 4]\n",
        "i: u32\n",
        "sx: u32\n",
        "sy: u32\n",
        "out: u32\n",
        "impl Point {\n",
        "  #[budget(erased_bits <= 0)]\n",
        "  fn translate(&mut self, dx: &u32, dy: &u32) { self.x += dx; self.y += dy }\n",
        "}\n",
        "#[budget(erased_bits <= 0)]\n",
        "fn main() {\n",
        "  local tmp: Point {\n",
        "    tmp.x += sx\n",
        "    cant tmp.translate(&sx, &sy)\n",
        "    out += tmp.x\n",
        "    recant tmp.translate(&sx, &sy)\n",
        "    tmp.x -= sx\n",
        "  } delocal tmp\n",
        "  cant pts[i].translate(&sx, &sy)\n",
        "  recant Point::translate(&mut pts[i], &sx, &sy)\n",
        "}\n",
    );
    let file = Temp::with("local-records-zero-erasure.rc", source);
    let checked = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(checked.code, Exit::Ok, "{checked:?}");
}

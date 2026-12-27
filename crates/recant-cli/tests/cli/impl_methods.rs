use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::Path;

const LIBRARY: &str = "edition \"2027\"\nstruct Point { x: u32 }\nimpl Point { fn add(&mut self, dx: &u32) ensures self.x == old(self.x) + dx { self.x += dx } fn sum<const K: u32>(&self, out: &mut u32) { for i in 0..K { out += self.x } } fn init(p: &mut Point) { p.x += 2 } }\n";

#[test]
fn impl_methods_showcase_both_engines() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/impl_methods.rc");
    let result = recant(&["test", path.to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn impl_methods_imports_and_native_round_trips() {
    let dir = Temp::new("impl-methods-imports");
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(dir.path().join("leaf.rc"), LIBRARY).unwrap();
    std::fs::write(dir.path().join("mid.rc"), "edition \"2027\"\nimport \"leaf.rc\" as leaf\nstruct Mesh { origin: leaf::Point }\nimpl Mesh { fn add(&mut self, dx: &u32) { cant self.origin.add(&dx) } }\n").unwrap();
    let main = dir.path().join("main.rc");
    for (import, ty, call, value) in [
        (
            "import \"leaf.rc\"",
            "Point",
            "cant Point::init(&mut p); cant p.add(&dx); cant p.sum::<2>(&mut out)",
            9,
        ),
        (
            "import \"leaf.rc\" as geom",
            "geom::Point",
            "cant geom::Point::init(&mut p); cant p.add(&dx); cant geom::Point::sum::<2>(&p, &mut out)",
            9,
        ),
        (
            "import \"mid.rc\" as mid",
            "mid::Mesh",
            "cant p.add(&dx); cant p.origin.sum::<2>(&mut out)",
            7,
        ),
    ] {
        let src = format!(
            "edition \"2027\"\n{import}\np: {ty}\ndx: u32\nout: u32\nfn main() {{ {call} }}\n"
        );
        std::fs::write(&main, &src).unwrap();
        let program = recant_syntax::parse_file_checked(&main, &src).unwrap();
        let mut before = vec![0; program.vars.len()];
        before[0] = 4;
        before[1] = 3;
        let mut after = before.clone();
        after[0] = value;
        after[2] = value * 2;
        std::fs::write(
            &main,
            format!("{src}// run: {before:?} -> {after:?} with fuel 64 with budget 64\n"),
        )
        .unwrap();
        let result = recant(&["test", main.to_str().unwrap(), "--engine", "both"]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
}

#[test]
fn impl_methods_docs_preserve_method_contracts_and_receiver() {
    let file = Temp::with("impl-methods-doc.rc", LIBRARY);
    for format in ["json", "md", "html"] {
        let result = if format == "json" {
            recant(&["doc", file.path().to_str().unwrap(), "--json"])
        } else {
            recant(&["doc", file.path().to_str().unwrap(), "--format", format])
        };
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        for text in ["Point::add", "Point::sum", "Point::init", "old(self.x)"] {
            assert!(result.out.contains(text), "{format}: {text}: {result:?}");
        }
        assert!(
            result.out.contains(if format == "html" {
                "&amp;mut self"
            } else {
                "&mut self"
            }),
            "{result:?}"
        );
    }
}

#[test]
fn impl_methods_record_arrays_preserve_host_layout() {
    let src = "edition \"2027\"\nstruct Point { x: u32 }\nstruct Cloud { points: [Point; 2], sum: u32 }\ncloud: Cloud\ncounts: [u32; 3]\nimpl Cloud { fn translate<const K: u32>(&mut self, steps: &[u32; K]) { for i in 0..2 { self.points[i].x += K; self.sum += K } } }\nfn main() { cant cloud.translate(&counts) }\n";
    let parsed = recant_syntax::contracts::parse(src).unwrap();
    let before = vec![0; parsed.program.vars.len()];
    let mut after = before.clone();
    after[0] = 6;
    let file = Temp::with(
        "impl-methods-record-array.rc",
        &format!(
            "{src}// run: {before:?} m [4, 9, 0, 0, 0] -> {after:?} m [7, 12, 0, 0, 0] with fuel 64 with budget 64\n"
        ),
    );
    let tested = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(tested.code, Exit::Ok, "{tested:?}");
    let binding = recant(&[
        "bindgen",
        file.path().to_str().unwrap(),
        "--lang",
        "rust",
        "--name",
        "kernel",
    ]);
    assert_eq!(binding.code, Exit::Ok, "{binding:?}");
    assert!(binding.out.contains("pub points: [KernelPoint; 2]"));
}

#[test]
fn impl_methods_imported_enum_bare_receiver_round_trip() {
    let dir = Temp::new("impl-methods-enum");
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(dir.path().join("leaf.rc"), "edition \"2027\"\nenum Mode { Idle, Add(u32) }\nimpl Mode { fn step(self) { match self { Mode::Idle => {}, Mode::Add(value) => { value += 1 } } } }\n").unwrap();
    let main = dir.path().join("main.rc");
    std::fs::write(&main, "edition \"2027\"\nimport \"leaf.rc\" as lib\nmode: lib::Mode\nfn main() { cant mode.step() }\n// run: [1, 9] -> [1, 10] with fuel 16 with budget 16\n").unwrap();
    let tested = recant(&["test", main.to_str().unwrap(), "--engine", "both"]);
    assert_eq!(tested.code, Exit::Ok, "{tested:?}");
}

#[test]
fn impl_methods_doc_prices_generic_instantiations() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/impl_methods.rc");
    let result = recant(&["doc", path.to_str().unwrap(), "--json"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let sum = result
        .out
        .split_once("\"name\":\"Point::sum\"")
        .unwrap()
        .1
        .split_once("\"name\":\"Point::init\"")
        .unwrap()
        .0;
    assert!(sum.contains("\"cost\":{\"kind\":\"bounded\""), "{sum}");
    assert!(sum.contains("\"static_tier\":"), "{sum}");
    assert!(
        sum.contains("\"budgets\":[{\"class\":\"erased_bits\",\"limit\":0}]"),
        "{sum}"
    );
}

#[test]
fn impl_methods_import_diagnostics_are_anchored() {
    let dir = Temp::new("impl-methods-spans");
    std::fs::create_dir_all(dir.path()).unwrap();
    let leaf = dir.path().join("leaf.rc");
    let root = dir.path().join("root.rc");
    let src = "edition \"2027\"\nimport \"leaf.rc\" as leaf\np: leaf::Point\nfn main() { cant p.bad() }\n";
    for bad in [
        "fn bad(&self) { self.x += 1 }",
        "fn bad(&mut self) { cant self.missing() }",
        "fn bad(&mut self) { cant self.add(&self.x) } fn add(&mut self, x: &u32) { self.x += x }",
    ] {
        let lib = format!(
            "edition \"2027\"\n{}struct Point {{ x: u32 }}\nimpl Point {{ {bad} }}\n",
            "\n".repeat(4096)
        );
        std::fs::write(&leaf, lib).unwrap();
        std::fs::write(&root, src).unwrap();
        let ds = recant_syntax::parse_file_checked(&root, src).unwrap_err();
        assert!(ds.iter().any(|d| d.message.contains("leaf.rc")), "{ds:?}");
        assert!(
            ds.iter()
                .all(|d| d.span.start <= d.span.end && d.span.end <= src.len()),
            "{ds:?}"
        );
    }
    std::fs::write(&leaf, LIBRARY).unwrap();
    let orphan =
        "edition \"2027\"\nimport \"leaf.rc\"\nimpl Point { fn bad(&self) {} }\nfn main() {}\n";
    assert!(
        recant_syntax::parse_file_checked(&root, orphan)
            .unwrap_err()
            .iter()
            .any(|d| d.message.contains("defined in this module"))
    );
}

#[test]
fn impl_methods_header_only_contextual_impl_and_private_scope_errors() {
    let dir = Temp::new("impl-methods-contextual-private");
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(
        dir.path().join("field_lib.rc"),
        "edition \"2027\"\nstruct S { impl: u32 }\n",
    )
    .unwrap();
    let field_main = dir.path().join("field_main.rc");
    std::fs::write(
        &field_main,
        "edition \"2027\"\nimport \"field_lib.rc\"\ns: S\nfn main() { s.impl += 1 }\n// run: [3] -> [4] with fuel 16 with budget 16\n",
    )
    .unwrap();
    let tested = recant(&["test", field_main.to_str().unwrap(), "--engine", "both"]);
    assert_eq!(tested.code, Exit::Ok, "{tested:?}");

    std::fs::write(
        dir.path().join("leaf.rc"),
        "edition \"2027\"\nstruct P { x: u32 }\nimpl P { fn add(&mut self, dx: &u32) { self.x += dx } fn init(q: &mut P) { q.x += 1 } }\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("mid.rc"),
        "edition \"2027\"\nimport \"leaf.rc\" as leaf\nstruct W { inner: leaf::P }\n",
    )
    .unwrap();
    let main = dir.path().join("main.rc");
    for (call, want) in [
        (
            "cant w.inner.missing()",
            "unknown method `leaf::P::missing`",
        ),
        (
            "cant w.inner.init()",
            "associated function `leaf::P::init` has no self receiver; use `::`",
        ),
        ("cant w.inner.add()", "`leaf::P::add`"),
        ("cant w.inner.add(&mut dx)", "`leaf::P::add`"),
        ("cant w.inner.add(&w.inner.x)", "`leaf::P::add`"),
    ] {
        let src = format!(
            "edition \"2027\"\nimport \"mid.rc\" as mid\nw: mid::W\ndx: u32\nfn main() {{ {call} }}\n"
        );
        std::fs::write(&main, &src).unwrap();
        let ds = recant_syntax::parse_file_checked(&main, &src).unwrap_err();
        assert!(
            ds.iter().any(|d| d.message.contains(want)),
            "{call}: {ds:?}"
        );
        assert!(
            ds.iter().all(|d| !d.message.contains("$0::")),
            "{call}: {ds:?}"
        );
    }
}

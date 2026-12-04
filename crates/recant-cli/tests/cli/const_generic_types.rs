use crate::bindgen_native::compile_with_c_flags;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::Path;

const LIBRARY: &str = "edition \"2027\"\nstruct Ring<const N: u32> { buf: [u32; N], head: u32 }\nimpl<const N: u32> Ring<N> { fn write_xor(&mut self, v: &u32) { self.buf[self.head] ^= v } fn repeat<const K: u32>(&mut self, v: &u32) { for i in 0..K { cant self.write_xor(v) } } }\n";

#[test]
fn const_generic_types_enum_payload_round_trip() {
    let file = Temp::with(
        "generic-enum.rc",
        "edition \"2027\"\nstruct Pair<const N: u32> { x: u32, y: u32 }\nenum Packet<const N: u32> { Empty, Data(Pair<N>) }\np: Packet<2>\nimpl<const N: u32> Packet<N> { fn add(&mut self) { match self { Packet::Empty => {}, Packet::Data(value) => { value.x += N } } } }\nfn main() { cant p.add() }\n// run: [1, 9, 3] -> [1, 11, 3] with fuel 32 with budget 32\n",
    );
    let run = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(run.code, Exit::Ok, "{run:?}");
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
            "KernelState s = {0}; s.p.tag = 1; s.p.p0 = 9; s.p.p1 = 3; assert(kernel_forward(&s) == 0); assert(s.p.p0 == 11); assert(kernel_backward(&s) == 0); assert(s.p.p0 == 9); assert(s.p.p1 == 3);"
        } else {
            "let mut s = KernelState::default(); s.p.tag = 1; s.p.p0 = 9; s.p.p1 = 3; let before = s.clone(); assert_eq!(kernel_forward(&mut s),Ok(())); assert_eq!(s.p.p0,11); assert_eq!(kernel_backward(&mut s),Ok(())); assert_eq!(s,before);"
        };
        compile_with_c_flags(lang, &binding.out, body, &["-fsanitize=undefined"]);
    }
}

#[test]
fn const_generic_types_showcase_both_engines_and_native_hosts() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/const_generic_types.rc");
    let result = recant(&["test", path.to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for lang in ["c", "rust"] {
        let bindings = recant(&[
            "bindgen",
            path.to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "kernel",
        ]);
        assert_eq!(bindings.code, Exit::Ok, "{bindings:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; s.x = 11; s.r.buf[1] = 19; assert(kernel_forward(&s) == 0); assert(s.x == 11); assert(s.r.buf[1] == 19); assert(kernel_backward(&s) == 0); assert(s.x == 11); assert(s.r.buf[1] == 19);"
        } else {
            "let mut s = KernelState::default(); s.x = 11; s.r.buf[1] = 19; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s, before); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        compile_with_c_flags(lang, &bindings.out, body, &["-fsanitize=undefined"]);
    }
}

#[test]
fn const_generic_types_imported_native_round_trips() {
    let dir = Temp::new("generic-type-imports");
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(
        dir.path().join("leaf.rc"),
        format!("{}{LIBRARY}", "\n".repeat(80)),
    )
    .unwrap();
    std::fs::write(dir.path().join("mid.rc"),"edition \"2027\"\nimport \"leaf.rc\" as leaf\ntype Small = leaf::Ring<4>\nstruct Wrap { r: leaf::Ring<4> }\n").unwrap();
    let main = dir.path().join("main.rc");
    for (import, ty, field) in [
        ("import \"leaf.rc\"", "Ring<4>", "r"),
        ("import \"leaf.rc\" as geom", "geom::Ring<4>", "r"),
        ("import \"mid.rc\"", "Small", "r"),
        ("import \"mid.rc\"", "Wrap", "r.r"),
    ] {
        let src = format!(
            "edition \"2027\"\n{import}\nr: {ty}\nx: u32\nfn main() {{ cant {field}.repeat::<3>(&x) }}\n"
        );
        std::fs::write(&main, &src).unwrap();
        for lang in ["c", "rust"] {
            let binding = recant(&[
                "bindgen",
                main.to_str().unwrap(),
                "--lang",
                lang,
                "--name",
                "kernel",
            ]);
            assert_eq!(binding.code, Exit::Ok, "{src}: {binding:?}");
            let body = if lang == "c" {
                format!(
                    "KernelState s = {{0}}; s.{field}.head = 2; s.{field}.buf[2] = 11; s.x = 7; assert(kernel_forward(&s) == 0); assert(s.{field}.buf[2] == 12); assert(kernel_backward(&s) == 0); assert(s.{field}.buf[2] == 11); assert(s.{field}.head == 2); assert(s.x == 7);"
                )
            } else {
                format!(
                    "let mut s = KernelState::default(); s.{field}.head = 2; s.{field}.buf[2] = 11; s.x = 7; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.{field}.buf[2], 12); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
                )
            };
            compile_with_c_flags(lang, &binding.out, &body, &["-fsanitize=undefined"]);
        }
    }
}

#[test]
fn const_generic_types_doc_signatures_and_costs() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/const_generic_types.rc");
    for format in ["json", "md", "html"] {
        let mut args = vec!["doc", path.to_str().unwrap()];
        if format == "json" {
            args.push("--json");
        } else {
            args.extend(["--format", format]);
        }
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        for signature in [
            "struct Ring<const N: u32>",
            "enum Choice<const N: u32>",
            "impl<const N: u32> Ring<N>",
            "fn repeat<const K: u32>",
        ] {
            let text = if format == "html" {
                signature.replace('<', "&lt;").replace('>', "&gt;")
            } else {
                signature.to_owned()
            };
            assert!(result.out.contains(&text), "{text}: {result:?}");
        }
        assert!(result.out.contains("erased_bits"), "{result:?}");
    }
}

#[cfg(feature = "opt-in")]
use crate::support::Temp;
use crate::support::recant;
use recant_cli::exit::Exit;

fn example() -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/tuples.rc")
        .to_str()
        .unwrap()
        .to_owned()
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: per-feature bindgen native compile"]
fn tuples_bindgen_nested_wide_arrays() {
    let file = Temp::with(
        "tuple-wide-arrays.rc",
        "edition \"2027\"\nstruct Node { pos: (u64, i64) }\nnode: Node\na: [((u32, u64), i64); 2]\nfn main() { a[0].0.0 += 3; a[1].0.1 += 4294967297; a[1].1 -= 4294967297; node.pos.0 += a[1].0.1; node.pos.1 += a[1].1 }",
    );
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
            "KernelState s = {0}; s.a[1].f0.f1 = UINT64_MAX; s.a[1].f1 = INT64_MIN; assert(kernel_forward(&s) == 0); assert(s.a[0].f0.f0 == 3); assert(s.a[1].f0.f1 == UINT64_C(4294967296)); assert(s.a[1].f1 == INT64_MAX - INT64_C(4294967296)); assert(s.node.pos.f0 == s.a[1].f0.f1 && s.node.pos.f1 == s.a[1].f1); assert(kernel_backward(&s) == 0); assert(s.a[0].f0.f0 == 0 && s.a[1].f0.f1 == UINT64_MAX && s.a[1].f1 == INT64_MIN); assert(s.node.pos.f0 == 0 && s.node.pos.f1 == 0);"
        } else {
            "let mut s = KernelState::default(); s.a[1].f0.f1 = u64::MAX; s.a[1].f1 = i64::MIN; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.a[0].f0.f0, 3); assert_eq!(s.a[1].f0.f1, 4294967296); assert_eq!(s.a[1].f1, i64::MAX - 4294967296); assert_eq!((s.node.pos.f0,s.node.pos.f1), (s.a[1].f0.f1,s.a[1].f1)); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s,before);"
        };
        native_host(lang, &bindings.out, body);
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: per-feature bindgen native compile"]
fn tuples_bindgen_avoids_user_struct_name_collisions() {
    let file = Temp::with(
        "tuple-collision.rc",
        "edition \"2027\"\nstruct Tuple287533322C75363429 { x: u32 }\nstruct Tuple287533322C75363429_1 { y: u32 }\na: Tuple287533322C75363429\nb: Tuple287533322C75363429_1\np: (u32, u64)\narr: [(u32, u64); 2]\nfn main() { a.x += 1; b.y += 2; p.0 += 3; p.1 += 4; arr[1].0 += 5 }\n",
    );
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
            "KernelState s = {0}; assert(kernel_forward(&s) == 0); assert(s.a.x == 1 && s.b.y == 2 && s.p.f0 == 3 && s.p.f1 == 4 && s.arr[1].f0 == 5); assert(kernel_backward(&s) == 0); assert(s.a.x == 0 && s.b.y == 0 && s.p.f0 == 0 && s.p.f1 == 0 && s.arr[1].f0 == 0);"
        } else {
            "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!((s.a.x, s.b.y, s.p.f0, s.p.f1, s.arr[1].f0), (1, 2, 3, 4, 5)); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        native_host(lang, &bindings.out, body);
    }
}

#[test]
fn tuples_ed2027_run_vectors_on_mir_and_pisa_t() {
    let result = recant(&["test", &example(), "--engine", "both", "--json"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: per-feature bindgen native compile"]
fn tuples_bindgen_native_forward_and_reverse() {
    for lang in ["c", "rust"] {
        let bindings = recant(&["bindgen", &example(), "--lang", lang, "--name", "kernel"]);
        assert_eq!(bindings.code, Exit::Ok, "{bindings:?}");
        let body = if lang == "c" {
            "KernelState s = {0};\nassert(kernel_forward(&s) == 0);\nassert(s.p.f0 == 3 && s.p.f1 == 5);\nassert(s.q.f0 == 5 && s.q.f1 == 3);\nassert(s.nested.f0.f1 == 5 && s.nested.f1 == UINT64_C(4294967297));\nassert(s.wide.f0 == UINT64_C(4294967297) && s.wide.f1 == -INT64_C(4294967297));\nassert(s.other_pairs[0].f1 == 13 && s.other_pairs[1].f1 == 17);\nassert(s.data.f0[0] == 7 && s.data.f1 == 2 && s.out == 63);\nassert(kernel_backward(&s) == 0);\nassert(s.p.f0 == 0 && s.p.f1 == 0 && s.q.f0 == 0 && s.q.f1 == 0);\nassert(s.wide.f0 == 0 && s.wide.f1 == 0 && s.nested.f0.f1 == 0 && s.nested.f1 == 0);\nassert(s.node.pos.f1 == 0 && s.data.f0[0] == 0 && s.data.f1 == 0 && s.out == 0);\nfor (int i = 0; i < 4; i++) { assert(s.pairs[i].f0 == 0 && s.pairs[i].f1 == 0 && s.other_pairs[i].f0 == 0 && s.other_pairs[i].f1 == 0); }"
        } else {
            "let mut s = KernelState::default(); let before = s.clone();\nassert_eq!(kernel_forward(&mut s), Ok(()));\nassert_eq!((s.p.f0, s.p.f1, s.q.f0, s.q.f1), (3, 5, 5, 3));\nassert_eq!((s.nested.f0.f1, s.nested.f1), (5, 4294967297));\nassert_eq!((s.wide.f0, s.wide.f1), (4294967297, -4294967297));\nassert_eq!((s.other_pairs[0].f1, s.other_pairs[1].f1), (13, 17));\nassert_eq!((s.data.f0[0], s.data.f1, s.out), (7, 2, 63));\nassert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        native_host(lang, &bindings.out, body);
    }
}

#[cfg(feature = "opt-in")]
fn native_host(lang: &str, bindings: &str, body: &str) {
    if lang == "c" {
        crate::bindgen_native::compile_with_c_flags(
            lang,
            bindings,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=undefined"],
        );
    } else {
        let source = Temp::with(
            "tuple-host.rs",
            &format!(
                "#![forbid(unsafe_code)]\n{}\nfn main() {{ {body} }}",
                bindings
            ),
        );
        let binary = Temp::new("tuple-host");
        crate::bindgen_native::native(
            std::process::Command::new("rustc")
                .args([
                    "--edition",
                    "2021",
                    "-D",
                    "warnings",
                    "--crate-name",
                    "tuples_host",
                ])
                .arg(source.path())
                .arg("-o")
                .arg(binary.path()),
        );
        crate::bindgen_native::native(&mut std::process::Command::new(binary.path()));
    }
}

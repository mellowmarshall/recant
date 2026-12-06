use crate::bindgen_native::{compile_with_c_flags, native};
use crate::support::{examples_dir, recant};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};
use std::process::Command;

fn showcase() -> PathBuf {
    examples_dir().join("../ed2027/stdlib_showcase.rc")
}

#[test]
fn stdlib_ed2027_docs_preserve_module_items_and_budgets() {
    for (module, item, description, minimum_budgets) in [
        (
            "bits",
            "gray_encode",
            "Reversible 32-bit word operations.",
            7,
        ),
        ("vec", "Vec3::dot_acc", "Integer vectors", 12),
        ("fixed", "PidState::step", "Signed Q16.16", 6),
        (
            "crypto",
            "ChaChaQuad::quarter_round",
            "Secret-safe constant-power",
            4,
        ),
        ("ring", "Ring::advance", "Reversible ring storage", 7),
        (
            "slice",
            "prefix_sum",
            "Reversible operations on bounded slices",
            6,
        ),
        ("dsp", "haar_forward", "Lossless integer lifting", 4),
        ("hash", "chacha20_block", "Reversible ChaCha20 blocks", 4),
        (
            "search",
            "binary_search_acc",
            "Reversible prefix queries",
            6,
        ),
        (
            "matrix",
            "matmul_acc",
            "Reversible signed matrix operations",
            10,
        ),
        ("codec", "zigzag_encode_u64", "Reversible word codecs", 15),
        ("bignum", "mod_add_limbs", "", 9),
        ("galois", "gf256_inv_acc", "", 14),
        ("sort", "sort8_u32", "", 10),
        ("sort_showcase", "main", "", 1),
        ("galois_showcase", "main", "", 1),
        ("bignum_showcase", "main", "", 1),
        ("codec_showcase", "main", "Reversible codec pipeline", 1),
        ("matrix_showcase", "main", "Reversible matrix products", 1),
        ("stdlib_v2_showcase", "main", "Wave 9 standard library", 1),
        (
            "stdlib_showcase",
            "main",
            "Edition 2027 standard library",
            1,
        ),
    ] {
        let path = if module.ends_with("showcase") {
            examples_dir().join(format!("../ed2027/{module}.rc"))
        } else {
            examples_dir().join(format!("scoped/{module}.rc"))
        };
        for format in ["json", "md", "html"] {
            let mut args = vec!["doc", path.to_str().unwrap()];
            if format == "json" {
                args.push("--json");
            } else {
                args.extend(["--format", format]);
            }
            let result = recant(&args);
            assert_eq!(result.code, Exit::Ok, "{path:?}: {result:?}");
            assert!(result.out.contains(item), "{result:?}");
            assert!(result.out.contains(description), "{result:?}");
            assert!(
                result.out.matches("erased_bits").count() >= minimum_budgets,
                "{module} {format}: {result:?}"
            );
            assert!(!result.out.contains("$0::"), "{result:?}");
        }
    }
}

#[test]
fn stdlib_ed2027_showcase_runs_both_engines_and_native_round_trips() {
    let path = showcase();
    let file = path.to_str().unwrap();
    let tested = recant(&["test", file, "--engine", "both"]);
    assert_eq!(tested.code, Exit::Ok, "{tested:?}");
    for lang in ["c", "rust"] {
        let binding = recant(&["bindgen", file, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; s.word=42; s.peek=5; s.p.x=1; s.p.y=2; s.delta.x=3; s.delta.y=4; s.q.raw=UINT32_C(4294967293); s.quad.a=0x11111111; s.quad.b=0x01020304; s.quad.c=0x9b8d6f43; s.quad.d=0x01234567; s.r.head=3; s.r.buf[3]=9; s.checksum.acc=8;
             KernelState before=s;
             assert(kernel_forward(&s)==0); assert(s.word==63 && s.peek==51 && s.p.x==4 && s.p.y==6 && s.out==UINT32_C(4294967294)); assert(s.quad.a==0xea2a92f4 && s.quad.b==0xcb1cf8ce && s.quad.c==0x4581472e && s.quad.d==0x5881c4bb); assert(s.r.head==0 && s.r.buf[3]==54 && s.checksum.acc==55);
             assert(kernel_backward(&s)==0); assert(memcmp(&s,&before,sizeof(s))==0);"
        } else {
            "let mut s=KernelState::default(); s.word=42; s.peek=5; s.p.x=1; s.p.y=2; s.delta.x=3; s.delta.y=4; s.q.raw=4294967293; s.quad.a=0x11111111; s.quad.b=0x01020304; s.quad.c=0x9b8d6f43; s.quad.d=0x01234567; s.r.head=3; s.r.buf[3]=9; s.checksum.acc=8;
             let before=s.clone(); assert_eq!(kernel_forward(&mut s),Ok(())); assert_eq!((s.word,s.peek,s.p.x,s.p.y,s.out),(63,51,4,6,4294967294)); assert_eq!((s.quad.a,s.quad.b,s.quad.c,s.quad.d),(0xea2a92f4,0xcb1cf8ce,0x4581472e,0x5881c4bb)); assert_eq!((s.r.head,s.r.buf[3],s.checksum.acc),(0,54,55)); assert_eq!(kernel_backward(&mut s),Ok(())); assert_eq!(s,before);"
        };
        let bindings = if lang == "c" {
            format!("#include <string.h>\n{}", binding.out)
        } else {
            binding.out
        };
        compile_with_c_flags(
            lang,
            &bindings,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

#[test]
fn stdlib_ed2027_sources_are_canonical() {
    let formatter = Path::new(env!("CARGO_BIN_EXE_recant")).with_file_name("recant-fmt");
    let mut command = Command::new(formatter);
    command.arg("--check");
    for module in [
        "bits", "vec", "fixed", "crypto", "ring", "slice", "dsp", "hash", "search", "matrix",
        "codec", "bignum", "galois", "sort",
    ] {
        command.arg(examples_dir().join(format!("scoped/{module}.rc")));
    }
    command.arg(showcase());
    command.arg(examples_dir().join("../ed2027/galois_showcase.rc"));
    command.arg(examples_dir().join("../ed2027/sort_showcase.rc"));
    command.arg(examples_dir().join("../ed2027/bignum_showcase.rc"));
    command.arg(examples_dir().join("../ed2027/codec_showcase.rc"));
    command.arg(examples_dir().join("../ed2027/matrix_showcase.rc"));
    command.arg(examples_dir().join("../ed2027/stdlib_v2_showcase.rc"));
    command.arg(examples_dir().join("../ed2027/self_and_slices.rc"));
    native(&mut command);
}

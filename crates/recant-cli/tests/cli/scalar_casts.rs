use crate::bindgen_native::{compile_with_c_flags, golden};
use crate::support::{Temp, recant};
use recant_ast::runs::Outcome;
use recant_cli::exit::Exit;

#[test]
fn scalar_casts_showcase_runs_forward_and_backward() {
    let source = include_str!("../../../../spec/lang/ed2027/scalar_casts.rc");
    let file = Temp::with("scalar-casts.rc", source);
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

fn bits(value: u64, ty: &str) -> u64 {
    match ty {
        "bool" => u64::from(value != 0),
        "u8" => value & 255,
        "i8" => value as i8 as i64 as u64,
        "u16" => value & 65535,
        "i16" => value as i16 as i64 as u64,
        "u32" | "word" => value as u32 as u64,
        "i32" => value as i32 as i64 as u64,
        _ => value,
    }
}

#[test]
fn scalar_casts_all_pairs_mir_pisa_c99_ubsan_and_safe_rust() {
    let types = [
        "bool", "u8", "i8", "u16", "i16", "u32", "i32", "u64", "i64", "word",
    ];
    for source_ty in types {
        let mut source = format!("edition \"2027\"; source: {source_ty};\n");
        for target in types {
            source += &format!("dest_{target}: {target};\n");
        }
        source += "fn main() {\n";
        for target in types {
            source += &format!("dest_{target} ^= source as {target}\n");
        }
        source += "}\n";
        let file = Temp::with("scalar-pairs.rc", &source);
        let path = file.path().to_str().unwrap();
        let mut c = String::new();
        let mut rust = String::new();
        for raw in [
            0,
            1,
            127,
            128,
            255,
            32768,
            65535,
            0x80000000,
            0x100000000,
            u64::MAX,
        ] {
            let value = bits(raw, source_ty);
            let mut start = vec![value as u32];
            if source_ty.ends_with("64") {
                start.push((value >> 32) as u32);
            }
            let source_words = start.len();
            for target in types {
                start.extend(vec![0; if target.ends_with("64") { 2 } else { 1 }]);
            }
            let mut expected = start[..source_words].to_vec();
            for target in types {
                let converted = bits(value, target);
                expected.push(converted as u32);
                if target.ends_with("64") {
                    expected.push((converted >> 32) as u32);
                }
            }
            assert_eq!(
                golden(path, &start, false, 1000, 1000),
                Outcome::Ok(expected.clone()),
                "{source_ty} {raw}"
            );
            assert_eq!(
                golden(path, &expected, true, 1000, 1000),
                Outcome::Ok(start),
                "{source_ty} {raw} backward"
            );
            c += &format!(
                "{{ KernelState s = {{0}}; s.source = ({})UINT64_C({value}); assert(kernel_forward(&s) == 0);\n",
                c_type(source_ty)
            );
            rust += &format!(
                "{{ let mut s = KernelState::default(); s.source = {}; assert_eq!(kernel_forward(&mut s), Ok(()));\n",
                rust_value(value, source_ty)
            );
            for target in types {
                let converted = bits(value, target);
                c += &format!(
                    "assert(s.dest_{target} == ({})UINT64_C({converted}));\n",
                    c_type(target)
                );
                rust += &format!(
                    "assert_eq!(s.dest_{target}, {});\n",
                    rust_value(converted, target)
                );
            }
            c += "assert(kernel_backward(&s) == 0);\n";
            rust += "assert_eq!(kernel_backward(&mut s), Ok(()));\n";
            for target in types {
                c += &format!("assert(s.dest_{target} == 0);\n");
                rust += &format!("assert_eq!(s.dest_{target}, {});\n", rust_value(0, target));
            }
            c += &format!(
                "assert(s.source == ({})UINT64_C({value})); }}\n",
                c_type(source_ty)
            );
            rust += &format!(
                "assert_eq!(s.source, {}); }}\n",
                rust_value(value, source_ty)
            );
        }
        for (lang, body) in [("c", c), ("rust", rust)] {
            let bind = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
            assert_eq!(bind.code, Exit::Ok, "{bind:?}");
            compile_with_c_flags(
                lang,
                &bind.out,
                &body,
                &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
            );
        }
    }
}

fn c_type(ty: &str) -> &str {
    match ty {
        "u64" => "uint64_t",
        "i64" => "int64_t",
        _ => "uint32_t",
    }
}

fn rust_value(value: u64, ty: &str) -> String {
    let host = if ty.ends_with("64") { ty } else { "u32" };
    format!("{value}u64 as {host}")
}

#[test]
fn scalar_casts_constants_and_raw_narrow_store_words() {
    let source = r#"edition "2027";
const NEG32 = -1 as u32;
const NEG64 = -1 as u64;
const SIGN = 255 as i8;
const LOW = 0x1_0000_0005 as u32;
const ZERO = 0 as bool;
const ONE = 5 as bool;
flag: bool; small: i8; byte: u8; short: u16;
out: u32; wide: u64;
fn main() {
  out ^= NEG32
  out ^= SIGN as u32
  out ^= LOW
  out ^= ZERO as u32
  out ^= ONE as u32
  out ^= flag as u32
  out ^= small as u16 as u32
  out ^= byte as u32
  out ^= short as u32
  wide ^= NEG64
  wide ^= small as i64 as u64
}
"#;
    let file = Temp::with("scalar-raw.rc", source);
    let path = file.path().to_str().unwrap();
    let start = vec![2, 128, 0x1234, 0x12345, 0, 0, 0];
    let expected = vec![
        2,
        128,
        0x1234,
        0x12345,
        5 ^ 1 ^ 1 ^ 128 ^ 0x34 ^ 0x2345,
        127,
        0,
    ];
    assert_eq!(
        golden(path, &start, false, 1000, 1000),
        Outcome::Ok(expected.clone())
    );
    assert_eq!(
        golden(path, &expected, true, 1000, 1000),
        Outcome::Ok(start)
    );
}

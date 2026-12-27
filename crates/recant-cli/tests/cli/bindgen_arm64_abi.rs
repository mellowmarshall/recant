#![doc = "ARM64 (`aarch64`) and portable co-processor ABI, layout assertions, wire framing, two-TU C calling convention, and `no_std` cross-target build verification (#1130, #2426)."]

use crate::bindgen_native::{golden, native};
use crate::bindgen_vectors::{Dir, bindgen_ok, file_layout, word_index};
use crate::support::{Temp, recant};
use recant_ast::runs::Outcome;
use recant_cli::exit::Exit;
use std::process::Command;

const KERNEL: &str = r#"edition "2027"
enum Mode { Idle, Active(u32), Boost { hi: u64, tag: u32 } }
struct Frame { tag: u32, stamp: u64, crc: u32 }
frame: Frame
mode: Mode
acc: i64
lanes: [u32; 4]
wide: [u64; 2]
fn main() {
  frame.tag += 3
  frame.stamp += 0x1_0000_0005
  frame.crc ^= frame.tag
  match mode {
    Mode::Idle => { lanes[0] += 7 },
    Mode::Active(v) => { v += 11 },
    Mode::Boost { hi, tag } => { hi += 9; tag += 2 },
  }
  acc -= 13
  lanes[2] += frame.tag
  wide[1] ^= frame.stamp
}
"#;

const CGEN_KERNEL: &str = r#"edition "2027"
x: u64
y: i64
z: u32
fn main() {
  x += 0x0000_0002_0000_0005
  y -= 17
  z ^= 0x5a5a_00ff
}
"#;

#[test]
#[ignore = "audit: non-core bindgen host execution"]
fn bindgen_target_flag_validation_and_abi_metadata() {
    let src = Temp::with("arm64-target-flag.rc", KERNEL);
    let p = src.path().to_str().unwrap();

    let a64_c = bindgen_ok(src.path(), "c", "coproc", &["--target", "aarch64"]);
    let arm64_c = bindgen_ok(src.path(), "c", "coproc", &["--target", "arm64"]);
    assert_eq!(a64_c, arm64_c, "arm64 alias must match aarch64");
    for needle in [
        "extern \"C\"",
        "__ORDER_LITTLE_ENDIAN__",
        "coproc_ABI_VERSION = 1",
        "coproc_ABI_MAGIC = 0x52434E54",
        "coproc_ABI_TARGET_ID = 1",
        "coproc_ABI_PTR_BITS = 64",
        "coproc_ABI_STATE_ALIGN = 8",
        "coproc_pack_le",
        "coproc_unpack_le",
        "coproc_DEFINE_ABI_SYMBOLS",
        "coproc_abi_forward",
    ] {
        assert!(a64_c.contains(needle), "C header missing {needle}");
    }

    let x64_c = bindgen_ok(src.path(), "c", "coproc", &["--target", "x86_64"]);
    assert!(
        x64_c.contains("coproc_ABI_TARGET_ID = 2") && x64_c.contains("coproc_ABI_PTR_BITS = 64")
    );
    let m4_c = bindgen_ok(src.path(), "c", "coproc", &["--target", "thumbv7em"]);
    assert!(m4_c.contains("coproc_ABI_TARGET_ID = 3") && m4_c.contains("coproc_ABI_PTR_BITS = 32"));

    let a64_rs = bindgen_ok(src.path(), "rust", "coproc", &["--target", "aarch64"]);
    let arm64_rs = bindgen_ok(src.path(), "rust", "coproc", &["--target", "arm64"]);
    assert_eq!(a64_rs, arm64_rs);
    for needle in [
        "pub const ABI_VERSION: u32 = 1;",
        "pub const ABI_MAGIC: u32 = 0x52434E54;",
        "pub const ABI_TARGET: &str = \"aarch64\";",
        "pub const ABI_STATE_ALIGN: usize = 8;",
        "target_endian = \"little\"",
        "pub fn coproc_pack_le",
        "pub fn coproc_unpack_le",
    ] {
        assert!(a64_rs.contains(needle), "Rust bindings missing {needle}");
    }

    for bad in [
        vec!["bindgen", p, "--lang", "c", "--target", "sparc64"],
        vec![
            "bindgen", p, "--lang", "c", "--target", "aarch64", "--target", "x86_64",
        ],
        vec!["bindgen", p, "--lang", "python", "--target", "aarch64"],
        vec!["bindgen", p, "--lang", "ts", "--target", "thumbv7em"],
    ] {
        let r = recant(&bad);
        assert_eq!(r.code, Exit::Usage, "{bad:?}: {r:?}");
    }
}

#[test]
#[ignore = "audit: non-core bindgen host execution"]
fn bindgen_arm64_c99_rust_cross_abi_framing_and_execution_parity() {
    let dir = Dir::new("bindgen-arm64-parity");
    let rc = dir.write("coproc.rc", KERNEL);
    let c_hdr = bindgen_ok(&rc, "c", "coproc", &["--target", "aarch64"]);
    let rs_src = bindgen_ok(&rc, "rust", "coproc", &["--target", "aarch64"]);

    let hdr_path = dir.write("coproc.h", &c_hdr);
    let start_bin = dir.path().join("c_start.bin");
    let fwd_bin = dir.path().join("c_fwd.bin");

    let (_, paths) = file_layout(&rc);
    let mut start_words = vec![0u32; paths.len()];
    let set_word = |w: &mut [u32], path: &str, v: u32| w[word_index(&paths, path)] = v;
    let set_wide = |w: &mut [u32], path: &str, v: u64| {
        let idx = word_index(&paths, path);
        w[idx] = v as u32;
        w[idx + 1] = (v >> 32) as u32;
    };
    set_word(&mut start_words, "frame.tag", 10);
    set_wide(&mut start_words, "frame.stamp", 0x0000_0001_ffff_fffd);
    set_word(&mut start_words, "frame.crc", 0xaa);
    set_word(&mut start_words, "mode.tag", 2);
    set_word(&mut start_words, "mode.p0", 0xffff_fffe);
    set_word(&mut start_words, "mode.p1", 2);
    set_word(&mut start_words, "mode.p2", 40);
    set_wide(&mut start_words, "acc", 5);
    set_word(&mut start_words, "lanes[0]", 100);
    set_word(&mut start_words, "lanes[1]", 200);
    set_word(&mut start_words, "lanes[2]", 300);
    set_word(&mut start_words, "lanes[3]", 400);
    set_wide(&mut start_words, "wide[0]", 0x5566_7788_1122_3344);
    set_wide(&mut start_words, "wide[1]", 0x0506_0708_0102_0304);
    let Outcome::Ok(want_fwd) = golden(rc.to_str().unwrap(), &start_words, false, 4096, 4096)
    else {
        panic!("expected Ok forward golden");
    };
    assert_eq!(
        golden(rc.to_str().unwrap(), &want_fwd, true, 4096, 4096),
        Outcome::Ok(start_words.clone())
    );
    assert_eq!(want_fwd[word_index(&paths, "frame.tag")], 13);
    assert_eq!(want_fwd[word_index(&paths, "lanes[2]")], 313);

    let kernel_c = dir.write(
        "kernel_tu.c",
        &format!(
            "#define coproc_DEFINE_ABI_SYMBOLS\n#include \"{}\"\n",
            hdr_path.display()
        ),
    );
    let driver_c = dir.write(
        "driver_tu.c",
        &format!(
            "#include <assert.h>\n#include <stdio.h>\n#include <string.h>\n\
             #include \"{}\"\n\
             extern int coproc_abi_forward(CoprocState *s);\n\
             extern int coproc_abi_backward(CoprocState *s);\n\
             extern int coproc_abi_pack_le(const CoprocState *s, uint8_t *buf, size_t len);\n\
             extern int coproc_abi_unpack_le(CoprocState *s, const uint8_t *buf, size_t len);\n\
             static void write_all(const char *p, const uint8_t *b, size_t n) {{\n\
               FILE *f = fopen(p, \"wb\"); assert(f != NULL);\n\
               assert(fwrite(b, 1, n, f) == n); assert(fclose(f) == 0);\n\
             }}\n\
             int main(void) {{\n\
               CoprocState s;\n\
               memset(&s, 0, sizeof s);\n\
               assert(sizeof(CoprocFrame) == 24 && offsetof(CoprocFrame, stamp) == 8 && offsetof(CoprocFrame, crc) == 16);\n\
               assert(sizeof(CoprocState) == (size_t)coproc_ABI_STATE_SIZE);\n\
               s.frame.tag = 10u;\n\
               s.frame.stamp = UINT64_C(0x00000001fffffffd);\n\
               s.frame.crc = 0xaau;\n\
               s.mode.tag = 2u;\n\
               s.mode.p0 = UINT32_C(0xfffffffe);\n\
               s.mode.p1 = 2u;\n\
               s.mode.p2 = 40u;\n\
               s.acc = 5LL;\n\
               s.lanes[0] = 100u; s.lanes[1] = 200u; s.lanes[2] = 300u; s.lanes[3] = 400u;\n\
               s.wide[0] = UINT64_C(0x5566778811223344);\n\
               s.wide[1] = UINT64_C(0x0506070801020304);\n\
               CoprocState orig = s;\n\
               uint8_t buf[coproc_ABI_FRAME_BYTES];\n\
               assert(coproc_abi_pack_le(&s, buf, sizeof buf) == coproc_OK);\n\
               write_all(\"{}\", buf, sizeof buf);\n\
               assert(coproc_abi_forward(&s) == coproc_OK);\n\
               assert(s.frame.tag == 13u);\n\
               assert(s.frame.stamp == UINT64_C(0x0000000300000002));\n\
               assert(s.frame.crc == (0xaau ^ 13u));\n\
               assert(s.mode.tag == 2u && s.mode.p0 == 7u && s.mode.p1 == 3u && s.mode.p2 == 42u);\n\
               assert(s.acc == -8LL);\n\
               assert(s.lanes[0] == 100u && s.lanes[2] == 313u);\n\
               assert(s.wide[1] == (UINT64_C(0x0506070801020304) ^ UINT64_C(0x0000000300000002)));\n\
               uint8_t fbuf[coproc_ABI_FRAME_BYTES];\n\
               assert(coproc_abi_pack_le(&s, fbuf, sizeof fbuf) == coproc_OK);\n\
               write_all(\"{}\", fbuf, sizeof fbuf);\n\
               assert(coproc_abi_backward(&s) == coproc_OK);\n\
               assert(memcmp(&s, &orig, sizeof s) == 0);\n\
               assert(coproc_abi_unpack_le(&s, fbuf, sizeof fbuf - 1) == coproc_SCheck);\n\
               uint8_t bad[coproc_ABI_FRAME_BYTES];\n\
               memcpy(bad, fbuf, sizeof bad);\n\
               bad[0] ^= 0xffu;\n\
               assert(coproc_abi_unpack_le(&s, bad, sizeof bad) == coproc_SCheck);\n\
               assert(memcmp(&s, &orig, sizeof s) == 0);\n\
               memcpy(bad, fbuf, sizeof bad);\n\
               bad[16 + coproc_ABI_WORD_COUNT * 4] = 9u;\n\
               assert(coproc_abi_unpack_le(&s, bad, sizeof bad) == coproc_SCheck);\n\
               assert(memcmp(&s, &orig, sizeof s) == 0);\n\
               return 0;\n\
             }}\n",
            hdr_path.display(),
            start_bin.display(),
            fwd_bin.display(),
        ),
    );
    let kernel_o = dir.path().join("kernel_tu.o");
    let driver_o = dir.path().join("driver_tu.o");
    let c_bin = dir.path().join("coproc_c_bin");
    let cflags = [
        "-std=c99",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-pedantic",
        "-fsanitize=undefined",
        "-fno-sanitize-recover=all",
    ];
    native(
        Command::new("cc")
            .args(cflags)
            .arg("-c")
            .arg(&kernel_c)
            .arg("-o")
            .arg(&kernel_o),
    );
    native(
        Command::new("cc")
            .args(cflags)
            .arg("-c")
            .arg(&driver_c)
            .arg("-o")
            .arg(&driver_o),
    );
    native(
        Command::new("cc")
            .args(["-fsanitize=undefined", "-fno-sanitize-recover=all"])
            .arg(&kernel_o)
            .arg(&driver_o)
            .arg("-o")
            .arg(&c_bin),
    );
    native(&mut Command::new(&c_bin));

    let rs_host = dir.write(
        "host.rs",
        &format!(
            "#![forbid(unsafe_code)]\n{rs_src}\n\
             fn main() {{\n\
               assert_eq!(ABI_TARGET, \"aarch64\");\n\
               assert_eq!(core::mem::size_of::<CoprocFrame>(), 24);\n\
               assert_eq!(core::mem::align_of::<CoprocFrame>(), 8);\n\
               assert_eq!(core::mem::offset_of!(CoprocFrame, stamp), 8);\n\
               assert_eq!(core::mem::offset_of!(CoprocFrame, crc), 16);\n\
               assert_eq!(core::mem::size_of::<CoprocState>(), ABI_STATE_SIZE);\n\
               assert_eq!(core::mem::align_of::<CoprocState>(), ABI_STATE_ALIGN);\n\
               let mut s = CoprocState::default();\n\
               s.frame.tag = 10;\n\
               s.frame.stamp = 0x0000_0001_ffff_fffd;\n\
               s.frame.crc = 0xaa;\n\
               s.mode.tag = 2;\n\
               s.mode.p0 = 0xffff_fffe;\n\
               s.mode.p1 = 2;\n\
               s.mode.p2 = 40;\n\
               s.acc = 5;\n\
               s.lanes = [100, 200, 300, 400];\n\
               s.wide = [0x5566_7788_1122_3344, 0x0506_0708_0102_0304];\n\
               let orig = s.clone();\n\
               let mut rs_start = [0u8; ABI_FRAME_BYTES];\n\
               assert_eq!(coproc_pack_le(&s, &mut rs_start), Ok(ABI_FRAME_BYTES));\n\
               let c_start = std::fs::read({:?}).unwrap();\n\
               assert_eq!(rs_start.as_slice(), c_start.as_slice(), \"C vs Rust start frame\");\n\
               assert_eq!(coproc_forward(&mut s), Ok(()));\n\
               let mut rs_fwd = [0u8; ABI_FRAME_BYTES];\n\
               assert_eq!(coproc_pack_le(&s, &mut rs_fwd), Ok(ABI_FRAME_BYTES));\n\
               let c_fwd = std::fs::read({:?}).unwrap();\n\
               assert_eq!(rs_fwd.as_slice(), c_fwd.as_slice(), \"C vs Rust forward frame\");\n\
               let mut cross = CoprocState::default();\n\
               assert_eq!(coproc_unpack_le(&mut cross, &c_fwd), Ok(()));\n\
               assert_eq!(coproc_backward(&mut cross), Ok(()));\n\
               assert_eq!(cross, orig);\n\
               let mut bad = c_fwd.clone();\n\
               bad[0] ^= 0xff;\n\
               assert_eq!(coproc_unpack_le(&mut cross, &bad), Err(RecantStop::SCheck));\n\
               assert_eq!(cross, orig);\n\
               assert_eq!(coproc_unpack_le(&mut cross, &c_fwd[..ABI_FRAME_BYTES - 1]), Err(RecantStop::SCheck));\n\
               assert_eq!(cross, orig);\n\
             }}\n",
            start_bin,
            fwd_bin,
        ),
    );
    let rs_bin = dir.path().join("coproc_rs_bin");
    native(
        Command::new("rustc")
            .args([
                "--edition",
                "2024",
                "-D",
                "warnings",
                "--crate-name",
                "coproc_rs_host",
            ])
            .arg(&rs_host)
            .arg("-o")
            .arg(&rs_bin),
    );
    native(&mut Command::new(&rs_bin));
}

#[test]
#[ignore = "audit: non-core bindgen host execution"]
fn bindgen_no_std_cross_compiles_for_aarch64_x86_64_and_thumbv7em() {
    let dir = Dir::new("bindgen-nostd-targets");
    let rc = dir.write("coproc.rc", KERNEL);
    for (target_flag, rustc_triple) in [
        ("aarch64", "aarch64-unknown-linux-gnu"),
        ("x86_64", "x86_64-unknown-linux-gnu"),
        ("thumbv7em", "thumbv7em-none-eabihf"),
    ] {
        let bindings = bindgen_ok(&rc, "rust", "coproc", &["--target", target_flag]);
        let lib = dir.write(
            &format!("lib_{target_flag}.rs"),
            &format!("#![no_std]\n#![forbid(unsafe_code)]\n{bindings}\n"),
        );
        let rlib = dir.path().join(format!("libcoproc_{target_flag}.rlib"));
        native(
            Command::new("rustc")
                .args([
                    "--edition",
                    "2024",
                    "--crate-type",
                    "rlib",
                    "--target",
                    rustc_triple,
                    "-D",
                    "warnings",
                    "--crate-name",
                    "coproc_nostd",
                ])
                .arg(&lib)
                .arg("-o")
                .arg(&rlib),
        );
    }

    let cgen_rc = dir.write("wide64.rc", CGEN_KERNEL);
    let cgen_c = dir.path().join("wide64.c");
    let cgen_bin = dir.path().join("wide64_bin");
    let built = recant(&[
        "build",
        cgen_rc.to_str().unwrap(),
        "--emit",
        "c",
        "-o",
        cgen_c.to_str().unwrap(),
    ]);
    assert_eq!(built.code, Exit::Ok, "{built:?}");
    let c_text = std::fs::read_to_string(&cgen_c).unwrap();
    assert!(c_text.contains("RC_ABI_VERSION") && c_text.contains("RC_TARGET_AARCH64"));
    native(
        Command::new("cc")
            .args([
                "-std=c99",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-pedantic",
                "-O2",
            ])
            .arg(&cgen_c)
            .arg("-o")
            .arg(&cgen_bin),
    );
    let fwd = Command::new(&cgen_bin)
        .args(["--store", "1,0,10,0,0"])
        .output()
        .unwrap();
    assert!(fwd.status.success(), "{fwd:?}");
    let fwd_line = String::from_utf8(fwd.stdout).unwrap();
    let trimmed = fwd_line
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .replace(' ', "");
    let bwd = Command::new(&cgen_bin)
        .args(["--backward", "--store", &trimmed])
        .output()
        .unwrap();
    assert!(bwd.status.success(), "{bwd:?}");
    assert_eq!(
        String::from_utf8(bwd.stdout).unwrap().trim(),
        "[1, 0, 10, 0, 0]"
    );
}

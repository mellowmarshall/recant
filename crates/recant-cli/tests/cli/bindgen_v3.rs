use crate::bindgen_native::native;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};
use std::process::Command;

const DRIFT: &str = "edition \"2027\"
const LIMIT: u32 = 9
x: u32
y: u32
fn main() { x += 3; x += 4; x ^= 0; y += x }
";

const MODES: &str = "edition \"2027\"
enum Mode { Idle, Active, Done }
const DEFAULT_MODE: Mode = Mode::Active
const MODES: [Mode; 2] = [Mode::Idle, Mode::Done]
struct Cfg { mode: Mode, limit: u16 }
const CFG: Cfg = Cfg { mode: Mode::Done, limit: 7 }
const PAIR: (Mode, u8) = (Mode::Active, 9)
x: u32
fn main() { x += 5 }
";

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir = Temp::new(tag).0.clone();
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn bindgen(src: &Path, lang: &str, out: &Path, extra: &[&str]) -> crate::support::Ran {
    let mut args = vec![
        "bindgen",
        src.to_str().unwrap(),
        "--lang",
        lang,
        "--name",
        "kernel",
        "--out",
        out.to_str().unwrap(),
    ];
    args.extend(extra);
    recant(&args)
}

fn stamp(path: &Path) -> (Vec<u8>, std::time::SystemTime) {
    (
        std::fs::read(path).unwrap(),
        std::fs::metadata(path).unwrap().modified().unwrap(),
    )
}

#[test]
fn bindgen_check_accepts_current_and_refuses_drift_without_writing() {
    let dir = Dir::new("bindgen-v3-check");
    let src = dir.write("kernel.rc", DRIFT);
    for (lang, ext) in [("c", "h"), ("rust", "rs"), ("ts", "ts"), ("python", "py")] {
        let out = dir.0.join(format!("kernel.{ext}"));
        let made = bindgen(&src, lang, &out, &[]);
        assert_eq!(made.code, Exit::Ok, "{lang}: {made:?}");
        let before = stamp(&out);
        let fresh = bindgen(&src, lang, &out, &["--check"]);
        assert_eq!(fresh.code, Exit::Ok, "{lang}: {fresh:?}");
        assert!(fresh.out.is_empty(), "{lang}: {fresh:?}");
        assert_eq!(stamp(&out), before, "{lang}");

        let mut drifted = String::from_utf8(before.0.clone()).unwrap();
        drifted.insert_str(drifted.find('\n').unwrap() + 1, "drift\n");
        std::fs::write(&out, &drifted).unwrap();
        let held = stamp(&out);
        let stale = bindgen(&src, lang, &out, &["--check"]);
        assert_eq!(stale.code, Exit::Diagnostics, "{lang}: {stale:?}");
        assert!(
            stale.err.contains(out.to_str().unwrap())
                && stale.err.contains("out of date from line 2"),
            "{lang}: {stale:?}"
        );
        assert_eq!(stamp(&out), held, "{lang}");

        std::fs::remove_file(&out).unwrap();
        let missing = bindgen(&src, lang, &out, &["--check"]);
        assert_eq!(missing.code, Exit::Diagnostics, "{lang}: {missing:?}");
        assert!(
            missing.err.contains("binding file is missing"),
            "{lang}: {missing:?}"
        );
        assert!(!out.exists(), "{lang}");
    }
}

#[test]
fn bindgen_check_honors_consts_and_opt_and_needs_out() {
    let dir = Dir::new("bindgen-v3-flags");
    let src = dir.write("kernel.rc", DRIFT);
    let out = dir.0.join("kernel.h");
    for (made, checked) in [
        (vec![], vec!["--consts"]),
        (vec![], vec!["--opt"]),
        (vec!["--consts", "--opt"], vec!["--opt"]),
    ] {
        assert_eq!(bindgen(&src, "c", &out, &made).code, Exit::Ok);
        let before = stamp(&out);
        let mut args = checked.clone();
        args.push("--check");
        let stale = bindgen(&src, "c", &out, &args);
        assert_eq!(
            stale.code,
            Exit::Diagnostics,
            "{made:?} {checked:?}: {stale:?}"
        );
        assert_eq!(stamp(&out), before);
        let mut same = made.clone();
        same.push("--check");
        assert_eq!(bindgen(&src, "c", &out, &same).code, Exit::Ok, "{made:?}");
    }
    let src = src.to_str().unwrap();
    let usage = recant(&["bindgen", src, "--lang", "c", "--check"]);
    assert_eq!(usage.code, Exit::Usage, "{usage:?}");
    assert!(
        usage.err.contains("--check requires --out FILE"),
        "{usage:?}"
    );
    let same = recant(&["bindgen", src, "--lang", "c", "--out", src, "--check"]);
    assert_eq!(same.code, Exit::Usage, "{same:?}");
    let not_file = bindgen(Path::new(src), "c", &dir.0, &["--check"]);
    assert_eq!(not_file.code, Exit::Io, "{not_file:?}");
    assert!(recant(&["man"]).out.contains(".B \\-\\-check"));
    for shell in ["bash", "zsh"] {
        let out = recant(&["completions", shell]).out;
        assert!(
            out.contains("--consts --check") || out.contains("'--check["),
            "{shell}"
        );
    }
    let fish = recant(&["completions", "fish"]).out;
    assert!(fish.contains("from bindgen' -l check "), "{fish}");
}

#[test]
fn bindgen_unit_enum_consts_compile_and_run_in_c99() {
    let dir = Dir::new("bindgen-v3-enum-c");
    let src = dir.write("kernel.rc", MODES);
    let header = dir.0.join("kernel.h");
    let made = bindgen(&src, "c", &header, &["--consts"]);
    assert_eq!(made.code, Exit::Ok, "{made:?}");
    let main = dir.write(
        "main.c",
        "#include <assert.h>\n#include \"kernel.h\"\nint main(void) {\n\
         assert(kernel_DEFAULT_MODE == 1u);\n\
         assert(kernel_MODES[0] == 0u && kernel_MODES[1] == 2u);\n\
         assert(kernel_CFG.mode == 2u && kernel_CFG.limit == 7u);\n\
         assert(kernel_PAIR._0 == 1u && kernel_PAIR._1 == 9u);\n\
         KernelState s = {0};\n s.x = 10u;\n\
         if (kernel_forward(&s) != kernel_OK || s.x != 15u) return 1;\n\
         if (kernel_backward(&s) != kernel_OK || s.x != 10u) return 2;\n\
         return 0;\n}\n",
    );
    let binary = dir.0.join("host-c");
    native(
        Command::new("cc")
            .args(["-std=c99", "-Wall", "-Wextra", "-Werror"])
            .arg(&main)
            .arg("-o")
            .arg(&binary),
    );
    native(&mut Command::new(&binary));
}

#[test]
fn bindgen_unit_enum_consts_compile_and_run_in_rust() {
    let dir = Dir::new("bindgen-v3-enum-rust");
    let src = dir.write("kernel.rc", MODES);
    let lib = dir.0.join("kernel.rs");
    let made = bindgen(&src, "rust", &lib, &["--consts"]);
    assert_eq!(made.code, Exit::Ok, "{made:?}");
    let main = dir.write(
        "main.rs",
        "#![forbid(unsafe_code)]\nuse kernel::*;\nfn main() {\n\
         assert_eq!(DEFAULT_MODE, 1);\nassert_eq!(MODES, [0, 2]);\n\
         assert_eq!(CFG, Cfg { mode: 2, limit: 7 });\nassert_eq!(PAIR, (1, 9));\n\
         let mut s = KernelState { x: 10, recant_slots: [0], recant_flags: [0] };\n\
         kernel_forward(&mut s).unwrap();\nassert_eq!(s.x, 15);\n\
         kernel_backward(&mut s).unwrap();\nassert_eq!(s.x, 10);\n}\n",
    );
    let rlib = dir.0.join("libkernel.rlib");
    let flags = ["--edition", "2021", "-D", "warnings"];
    native(
        Command::new("rustc")
            .args(flags)
            .args(["--crate-type", "rlib", "--crate-name", "kernel"])
            .arg(&lib)
            .arg("-o")
            .arg(&rlib),
    );
    let mut extern_arg = std::ffi::OsString::from("kernel=");
    extern_arg.push(&rlib);
    native(
        Command::new("rustc")
            .args(flags)
            .args(["--crate-name", "host", "--extern"])
            .arg(extern_arg)
            .arg(&main)
            .arg("-o")
            .arg(dir.0.join("host-rust")),
    );
    native(&mut Command::new(dir.0.join("host-rust")));
}

#[test]
fn bindgen_accepts_payload_enums_and_enum_state_in_c_and_rust() {
    let dir = Dir::new("bindgen-v3-enum-reject");
    let base = "edition \"2027\"\nenum Mode { Idle, Active, Done }\nstruct Cfg { mode: Mode, limit: u16 }\nx: u32\n";
    for extra in [
        "enum Msg { Ping, Val { x: u32 } }",
        "mode: Mode",
        "modes: [Mode; 2]",
        "cfg: Cfg",
    ] {
        let src = dir.write(
            "kernel.rc",
            &format!("{base}{extra}\nfn main() {{ x += 5 }}\n"),
        );
        let src = src.to_str().unwrap();
        assert_eq!(recant(&["check", src]).code, Exit::Ok, "{extra}");
        for (lang, body) in [
            (
                "c",
                "KernelState s = {0}; assert(kernel_forward(&s) == 0 && s.x == 5); assert(kernel_backward(&s) == 0 && s.x == 0);",
            ),
            (
                "rust",
                "let mut s = KernelState::default(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.x, 5); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, KernelState::default());",
            ),
        ] {
            let r = recant(&["bindgen", src, "--lang", lang, "--name", "kernel"]);
            assert_eq!(r.code, Exit::Ok, "{extra} {lang}: {r:?}");
            crate::bindgen_native::compile(lang, &r.out, body);
        }
    }
}

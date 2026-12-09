use crate::support::{Temp, csv, recant};
use recant_ast::runs::{Outcome, outcome};
use recant_cli::exit::Exit;
use std::process::Command;

pub(super) fn native(command: &mut Command) {
    recant_meter::charge(recant_meter::Unit::Child, 1);
    let result = command.output().expect("native tool available");
    assert!(
        result.status.success(),
        "{command:?}: {}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

pub(super) fn golden(file: &str, words: &[u32], backward: bool, fuel: u32, budget: u32) -> Outcome {
    let store = csv(words);
    let fuel = fuel.to_string();
    let budget = budget.to_string();
    let mut args = vec!["run", file, "--engine", "emu", "--store", &store];
    if backward {
        args.push("--backward");
    }
    let emu = recant(&args);
    assert!(matches!(emu.code, Exit::Ok | Exit::Stop), "{emu:?}");
    let expected = outcome(emu.out.trim()).expect("emulator outcome");
    let engine = args.iter().position(|a| *a == "emu").expect("engine");
    args[engine] = "mir";
    args.extend(["--fuel", &fuel, "--budget", &budget]);
    let mir = recant(&args);
    assert_eq!(
        outcome(mir.out.trim()).expect("MIR outcome"),
        expected,
        "{file}: {mir:?}"
    );
    expected
}

pub(super) fn case(
    lang: &str,
    paths: &[String],
    words: &[u32],
    expected: &Outcome,
    backward: bool,
) -> String {
    assert_eq!(paths.len(), words.len());
    let rust = lang == "rust";
    let mut text = if rust {
        "{ let mut s = KernelState::default();\n".to_string()
    } else {
        "{ KernelState s = {0};\n".to_string()
    };
    for (path, w) in paths.iter().zip(words) {
        text += &format!("s.{path} = {w}{};\n", if rust { "u32" } else { "u" });
    }
    let dir = if backward { "backward" } else { "forward" };
    if rust {
        text += "let before = s.clone();\n";
        text += &format!("let status = kernel_{dir}(&mut s);\n");
    } else {
        text += &format!("int status = kernel_{dir}(&s);\n");
    }
    let want = match expected {
        Outcome::Ok(ws) => {
            text += if rust {
                "assert_eq!(status, Ok(()));\n"
            } else {
                "assert(status == 0);\n"
            };
            ws
        }
        Outcome::Stop(stop) => {
            let code = match stop.as_str() {
                "SAssert" => 1,
                "SMem" => 2,
                "SHorizon" => 3,
                "SParked" => 4,
                "SNull" => 5,
                "SCheck" => 6,
                _ => panic!("unsupported expected stop {stop}"),
            };
            text += &if rust {
                format!("assert_eq!(status, Err(RecantStop::{stop}));\nassert_eq!(s, before);\n")
            } else {
                format!("assert(status == {code});\n")
            };
            words
        }
    };
    if rust && matches!(expected, Outcome::Ok(_)) {
        text += "let _ = before;\n";
    }
    for (path, w) in paths.iter().zip(want) {
        text += &if rust {
            format!("assert_eq!(s.{path}, {w}u32);\n")
        } else {
            format!("assert(s.{path} == {w}u);\n")
        };
    }
    text + "}\n"
}

pub(super) fn compile(lang: &str, bindings: &str, body: &str) {
    compile_with_c_flags(lang, bindings, body, &[]);
}

pub(super) fn compile_with_c_flags(lang: &str, bindings: &str, body: &str, c_flags: &[&str]) {
    let binary = Temp::new("bindgen-native");
    if lang == "c" {
        let header = Temp::with("bindings.h", bindings);
        let source = Temp::with(
            "host.c",
            &format!(
                "#include <assert.h>\n#include \"{}\"\nint main(void) {{\n{body}return 0;\n}}\n",
                header.path().display()
            ),
        );
        native(
            Command::new("cc")
                .args(["-std=c99", "-Wall", "-Wextra", "-Werror"])
                .args(c_flags)
                .arg(source.path())
                .arg("-o")
                .arg(binary.path()),
        );
    } else {
        let source = Temp::with(
            "host.rs",
            &format!("#![forbid(unsafe_code)]\n{bindings}\nfn main() {{\n{body}}}\n"),
        );
        native(
            Command::new("rustc")
                .args([
                    "--edition",
                    "2024",
                    "-D",
                    "warnings",
                    "--crate-name",
                    "bindgen_host",
                ])
                .arg(source.path())
                .arg("-o")
                .arg(binary.path()),
        );
    }
    native(&mut Command::new(binary.path()));
}

#[derive(Default)]
pub(super) struct NativeBatch {
    count: usize,
    c_headers: Vec<Temp>,
    c_body: String,
    rust_mods: String,
    rust_calls: String,
}

impl NativeBatch {
    pub(super) fn next_id(&mut self) -> usize {
        let id = self.count;
        self.count += 1;
        id
    }

    pub(super) fn push(
        &mut self,
        prefix: &str,
        c_header: &str,
        c_body: &str,
        rs: &str,
        rs_body: &str,
    ) {
        self.c_headers
            .push(Temp::with(&format!("{prefix}.h"), c_header));
        self.c_body += c_body;
        self.rust_mods += &format!("pub mod {prefix} {{\n{rs}\npub fn run() {{\n{rs_body}}}\n}}\n");
        self.rust_calls += &format!("{prefix}::run();\n");
    }

    pub(super) fn finish(self) {
        if self.count == 0 {
            return;
        }
        let mut c_src = String::from("#include <assert.h>\n#include <string.h>\n");
        for h in &self.c_headers {
            c_src += &format!("#include \"{}\"\n", h.path().display());
        }
        c_src += &format!("int main(void) {{\n{}return 0;\n}}\n", self.c_body);
        let c_file = Temp::with("bindgen_batch.c", &c_src);
        let c_bin = Temp::new("bindgen-c-batch");
        native(
            Command::new("cc")
                .args([
                    "-std=c99",
                    "-Wall",
                    "-Wextra",
                    "-Werror",
                    "-fsanitize=undefined",
                    "-fno-sanitize-recover=all",
                ])
                .arg(c_file.path())
                .arg("-o")
                .arg(c_bin.path()),
        );
        native(&mut Command::new(c_bin.path()));

        let rs_file = Temp::with(
            "bindgen_batch.rs",
            &format!(
                "#![forbid(unsafe_code)]\n{}\nfn main() {{\n{}}}\n",
                self.rust_mods, self.rust_calls
            ),
        );
        let rs_bin = Temp::new("bindgen-rs-batch");
        native(
            Command::new("rustc")
                .args([
                    "--edition",
                    "2024",
                    "-D",
                    "warnings",
                    "--crate-name",
                    "bindgen_batch_host",
                ])
                .arg(rs_file.path())
                .arg("-o")
                .arg(rs_bin.path()),
        );
        native(&mut Command::new(rs_bin.path()));
    }
}

fn format_u32_list(vals: &[u32], rust: bool) -> String {
    let mut out = String::new();
    for (i, v) in vals.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        if rust {
            if i == 0 {
                out += &format!("{v}u32");
            } else {
                out += &format!("{v}");
            }
        } else {
            out += &format!("{v}u");
        }
    }
    out
}

pub(super) fn emit_field_init(
    body: &mut String,
    fields: &[(&str, usize)],
    values: &[u32],
    rust: bool,
) {
    let mut off = 0;
    for &(name, len) in fields {
        if len == 0 {
            let v = values[off];
            *body += &format!("s.{name}={v}{};", if rust { "u32" } else { "u" });
            off += 1;
        } else {
            let list = format_u32_list(&values[off..off + len], rust);
            if rust {
                *body += &format!("s.{name}=[{list}];");
            } else {
                *body += &format!(
                    "{{static const uint32_t v[]={{{list}}};(void)sizeof(struct{{int ok:(sizeof(v)==sizeof(s.{name}))?1:-1;}});memcpy(s.{name},v,sizeof(s.{name}));}}"
                );
            }
            off += len;
        }
    }
}

pub(super) fn emit_field_check(
    body: &mut String,
    fields: &[(&str, usize)],
    values: &[u32],
    rust: bool,
) {
    let mut off = 0;
    for &(name, len) in fields {
        if len == 0 {
            let v = values[off];
            *body += &if rust {
                format!("assert_eq!(s.{name},{v}u32);")
            } else {
                format!("assert(s.{name}=={v}u);")
            };
            off += 1;
        } else {
            let list = format_u32_list(&values[off..off + len], rust);
            if rust {
                *body += &format!("assert_eq!(&s.{name}[..],&[{list}][..]);");
            } else {
                *body += &format!(
                    "{{static const uint32_t v[]={{{list}}};(void)sizeof(struct{{int ok:(sizeof(v)==sizeof(s.{name}))?1:-1;}});assert(memcmp(s.{name},v,sizeof(s.{name}))==0);}}"
                );
            }
            off += len;
        }
    }
}

#[test]
fn bindgen_checks_arithmetic_and_reverses_both_native_languages() {
    let file = Temp::with(
        "native-arithmetic.rc",
        "a b y out\nprocedure main
       out += ((a /$ b) + (a %$ b)) >>$ y",
    );
    let path = file.path().to_str().unwrap();
    let paths = ["a", "b", "y", "out"].map(str::to_string);
    for lang in ["c", "rust"] {
        let bind = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(bind.code, Exit::Ok, "{bind:?}");
        let mut body = String::new();
        for start in [
            [7, 2, 0, 9],
            [(-7i32) as u32, 3, 32, 7],
            [7, (-3i32) as u32, 1, 3],
            [0, 0, 1, 71],
            [0x8000_0000, u32::MAX, 0, 61],
        ] {
            let expected = golden(path, &start, false, 100, 100);
            body += &case(lang, &paths, &start, &expected, false);
            match &expected {
                Outcome::Ok(words) => {
                    body += &case(lang, &paths, words, &Outcome::Ok(start.to_vec()), true)
                }
                Outcome::Stop(_) => body += &case(lang, &paths, &start, &expected, true),
            }
        }
        compile(lang, &bind.out, &body);
    }
}

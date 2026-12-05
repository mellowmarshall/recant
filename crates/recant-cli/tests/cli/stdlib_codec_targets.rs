use crate::bindgen_native::native;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::process::Command;

pub(super) struct Vector {
    before: Vec<u64>,
    after: Option<Vec<u64>>,
}

pub(super) fn good(before: &[u64], after: &[u64]) -> Vector {
    Vector {
        before: before.to_vec(),
        after: Some(after.to_vec()),
    }
}

pub(super) fn bad(before: &[u64]) -> Vector {
    Vector {
        before: before.to_vec(),
        after: None,
    }
}

pub(super) fn suite(fields: &[(&str, &str, usize)], call: &str, cases: &[Vector]) {
    let mut source = String::from("edition \"2027\"\nimport \"std/codec.rc\" as lib\n");
    let mut paths = Vec::new();
    let mut scalars = 0;
    let mut widths = Vec::new();
    for &(name, ty, len) in fields {
        if len == 0 {
            source += &format!("{name}: {ty}\n");
            paths.push(name.to_owned());
            widths.push(ty == "u64");
            scalars += 1;
        } else {
            source += &format!("{name}: [{ty}; {len}]\n");
            paths.extend((0..len).map(|i| format!("{name}[{i}]")));
            widths.extend((0..len).map(|_| ty == "u64"));
        }
    }
    let calls = format!("cant lib::{call}");
    let inverse_calls = calls
        .lines()
        .rev()
        .map(|line| line.replace("cant lib::", "recant lib::"))
        .collect::<Vec<_>>()
        .join("\n");
    let inverse_source =
        format!("{source}#[budget(erased_bits <= 0)]\nfn main() {{ {inverse_calls} }}\n");
    source += &format!("#[budget(erased_bits <= 0)]\nfn main() {{ {calls} }}\n");
    let file = Temp::with("stdlib-codec.rc", &source);
    let parsed = recant_syntax::contracts::parse_file(file.path(), &source)
        .unwrap_or_else(|d| panic!("{source}\n{d:?}"));
    let words = parsed
        .arrays
        .iter()
        .map(|a| a.base + a.len)
        .max()
        .unwrap_or(0) as usize;
    let state = |values: &[u64]| {
        assert_eq!(values.len(), paths.len());
        let lanes = |range: std::ops::Range<usize>| {
            let mut words = Vec::new();
            for i in range {
                words.push(values[i] as u32);
                if widths[i] {
                    words.push((values[i] >> 32) as u32);
                }
            }
            words
        };
        let mut store = lanes(0..scalars);
        store.resize(parsed.program.vars.len(), 0);
        let mut memory = lanes(scalars..values.len());
        memory.resize(words, 0);
        format!("{store:?} m {memory:?}")
    };
    let mut bodies = [String::new(), String::new()];
    for case in cases {
        let expected = case
            .after
            .as_ref()
            .map_or_else(|| "stop SAssert".to_owned(), |v| state(v));
        source += &format!(
            "// run: {} -> {expected} with fuel 65536 with budget 65536\n",
            state(&case.before)
        );
        for (j, rust) in [false, true].into_iter().enumerate() {
            let body = &mut bodies[j];
            *body += if rust {
                "{ let mut s=KernelState::default();"
            } else {
                "{ KernelState s={0};"
            };
            for ((path, value), wide) in paths.iter().zip(&case.before).zip(&widths) {
                let literal = literal(*value, rust, *wide);
                *body += &format!("s.{path}={literal};");
            }
            *body += if rust {
                "let before=s.clone();"
            } else {
                "KernelState before=s;"
            };
            if let Some(after) = &case.after {
                *body += if rust {
                    "assert_eq!(kernel_forward(&mut s),Ok(()));"
                } else {
                    "assert(kernel_forward(&s)==0);"
                };
                for ((path, value), wide) in paths.iter().zip(after).zip(&widths) {
                    let literal = literal(*value, rust, *wide);
                    *body += &if rust {
                        format!("assert_eq!(s.{path},{literal});")
                    } else {
                        format!("assert(s.{path}=={literal});")
                    };
                }
                *body += if rust {
                    "assert_eq!(kernel_backward(&mut s),Ok(()));assert_eq!(s,before);"
                } else {
                    "assert(kernel_backward(&s)==0);assert(memcmp(&s,&before,sizeof(s))==0);"
                };
            } else {
                *body += if rust {
                    "assert_eq!(kernel_forward(&mut s),Err(RecantStop::SAssert));assert_eq!(s,before);"
                } else {
                    "assert(kernel_forward(&s)==1);assert(memcmp(&s,&before,sizeof(s))==0);"
                };
            }
            *body += "}\n";
        }
    }
    std::fs::write(file.path(), source).unwrap();
    let checked = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(checked.code, Exit::Ok, "{call}: {checked:?}");
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{call}: {result:?}");
    let mut inverse = inverse_source;
    for case in cases {
        if let Some(after) = &case.after {
            inverse += &format!(
                "// run: {} -> {} with fuel 65536 with budget 65536\n",
                state(after),
                state(&case.before)
            );
        }
    }
    let inverse_file = Temp::with("stdlib-codec-inverse.rc", &inverse);
    let result = recant(&[
        "test",
        inverse_file.path().to_str().unwrap(),
        "--engine",
        "both",
    ]);
    assert_eq!(result.code, Exit::Ok, "recant {call}: {result:?}");
    for (j, lang) in ["c", "rust"].into_iter().enumerate() {
        for (path, reverse) in [(file.path(), false), (inverse_file.path(), true)] {
            let binding = recant(&[
                "bindgen",
                path.to_str().unwrap(),
                "--lang",
                lang,
                "--name",
                "kernel",
            ]);
            assert_eq!(binding.code, Exit::Ok, "{call}: {binding:?}");
            let text = if lang == "c" {
                format!("#include <string.h>\n{}", binding.out)
            } else {
                binding.out
            };
            let body = if reverse {
                bodies[j]
                    .replace("kernel_forward", "kernel_reverse_call")
                    .replace("kernel_backward", "kernel_forward")
                    .replace("kernel_reverse_call", "kernel_backward")
            } else {
                bodies[j].clone()
            };
            compile(lang, &text, &body);
        }
    }
}

fn literal(value: u64, rust: bool, wide: bool) -> String {
    match (rust, wide) {
        (true, true) => format!("{value}u64"),
        (true, false) => format!("{value}u32"),
        (false, true) => format!("UINT64_C({value})"),
        (false, false) => format!("UINT32_C({value})"),
    }
}

pub(super) fn compile(lang: &str, bindings: &str, body: &str) {
    let binary = Temp::new("codec-native");
    if lang == "c" {
        let header = Temp::with("codec.h", bindings);
        let source = Temp::with(
            "codec.c",
            &format!(
                "#include <assert.h>\n#include \"{}\"\nint main(void) {{{body}return 0;}}",
                header.path().display()
            ),
        );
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
                .arg(source.path())
                .arg("-o")
                .arg(binary.path()),
        );
    } else {
        let source = Temp::with(
            "codec.rs",
            &format!("#![forbid(unsafe_code)]\n{bindings}\nfn main() {{{body}}}"),
        );
        native(
            Command::new("rustc")
                .args([
                    "--edition",
                    "2021",
                    "-D",
                    "warnings",
                    "--crate-name",
                    "codec_host",
                ])
                .arg(source.path())
                .arg("-o")
                .arg(binary.path()),
        );
    }
    native(&mut Command::new(binary.path()));
}

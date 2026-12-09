use crate::bindgen_native::NativeBatch;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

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

pub(super) fn suite(
    batch: &mut NativeBatch,
    fields: &[(&str, &str, usize)],
    call: &str,
    cases: &[Vector],
) {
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
    for (path, reverse) in [(file.path(), false), (inverse_file.path(), true)] {
        let id = batch.next_id();
        let c_prefix = format!("k{id}");
        let c_state = format!("K{id}State");
        let c_bind = recant(&[
            "bindgen",
            path.to_str().unwrap(),
            "--lang",
            "c",
            "--name",
            &c_prefix,
        ]);
        assert_eq!(c_bind.code, Exit::Ok, "{call}: {c_bind:?}");
        let rs_bind = recant(&[
            "bindgen",
            path.to_str().unwrap(),
            "--lang",
            "rust",
            "--name",
            "kernel",
        ]);
        assert_eq!(rs_bind.code, Exit::Ok, "{call}: {rs_bind:?}");
        let swap_dir = |body: &str| {
            if reverse {
                body.replace("kernel_forward", "kernel_reverse_call")
                    .replace("kernel_backward", "kernel_forward")
                    .replace("kernel_reverse_call", "kernel_backward")
            } else {
                body.to_owned()
            }
        };
        let c_body = swap_dir(&bodies[0])
            .replace("KernelState", &c_state)
            .replace("kernel_", &format!("{c_prefix}_"));
        let rs_body = swap_dir(&bodies[1]);
        batch.push(&c_prefix, &c_bind.out, &c_body, &rs_bind.out, &rs_body);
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

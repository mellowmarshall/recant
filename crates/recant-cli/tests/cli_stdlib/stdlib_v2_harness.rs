use crate::bindgen_native::{NativeBatch, emit_field_check, emit_field_init};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

pub(super) struct Vector {
    before: Vec<u32>,
    after: Option<Vec<u32>>,
}

pub(super) fn good(before: &[u32], after: &[u32]) -> Vector {
    Vector {
        before: before.to_vec(),
        after: Some(after.to_vec()),
    }
}

pub(super) fn bad(before: &[u32]) -> Vector {
    Vector {
        before: before.to_vec(),
        after: None,
    }
}

pub(super) fn suite(
    batch: &mut NativeBatch,
    module: &str,
    fields: &[(&str, &str, usize)],
    call: &str,
    cases: &[Vector],
) {
    let field_lens: Vec<(&str, usize)> = fields.iter().map(|&(n, _, l)| (n, l)).collect();
    let mut source = format!("edition \"2027\"\nimport \"std/{module}.rc\" as lib\n");
    let mut total_values = 0;
    let mut scalars = 0;
    for &(name, ty, len) in fields {
        if len == 0 {
            source += &format!("{name}: {ty}\n");
            total_values += 1;
            scalars += 1;
        } else {
            source += &format!("{name}: [{ty}; {len}]\n");
            total_values += len;
        }
    }
    source += &format!("#[budget(erased_bits <= 0)]\nfn main() {{ cant lib::{call} }}\n");
    let inverse_source = source.replace("cant lib::", "recant lib::");
    let file = Temp::with("stdlib-v2.rc", &source);
    let parsed = recant_syntax::contracts::parse_file(file.path(), &source)
        .unwrap_or_else(|d| panic!("{source}\n{d:?}"));
    let words = parsed
        .arrays
        .iter()
        .map(|a| a.base + a.len)
        .max()
        .unwrap_or(0) as usize;
    let state = |values: &[u32]| {
        assert_eq!(values.len(), total_values);
        let mut store = values[..scalars].to_vec();
        store.resize(parsed.program.vars.len(), 0);
        let mut memory = values[scalars..].to_vec();
        memory.resize(words, 0);
        format!("{store:?} m {memory:?}")
    };
    let id = batch.next_id();
    let c_prefix = format!("k{id}");
    let c_state = format!("K{id}State");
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
            *body += &if rust {
                "{ let mut s=KernelState::default();".to_owned()
            } else {
                format!("{{ {c_state} s={{0}};")
            };
            emit_field_init(body, &field_lens, &case.before, rust);
            *body += &if rust {
                "let before=s.clone();".to_owned()
            } else {
                format!("{c_state} before=s;")
            };
            if let Some(after) = &case.after {
                *body += &if rust {
                    "assert_eq!(kernel_forward(&mut s),Ok(()));".to_owned()
                } else {
                    format!("assert({c_prefix}_forward(&s)==0);")
                };
                emit_field_check(body, &field_lens, after, rust);
                *body += &if rust {
                    "assert_eq!(kernel_backward(&mut s),Ok(()));assert_eq!(s,before);".to_owned()
                } else {
                    format!(
                        "assert({c_prefix}_backward(&s)==0);assert(memcmp(&s,&before,sizeof(s))==0);"
                    )
                };
            } else {
                *body += &if rust {
                    "assert_eq!(kernel_forward(&mut s),Err(RecantStop::SAssert));assert_eq!(s,before);".to_owned()
                } else {
                    format!("assert({c_prefix}_forward(&s)==1);(void)before;")
                };
            }
            *body += "}\n";
        }
    }
    std::fs::write(file.path(), source).unwrap();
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
    let inverse_file = Temp::with("stdlib-v2-inverse.rc", &inverse);
    let result = recant(&[
        "test",
        inverse_file.path().to_str().unwrap(),
        "--engine",
        "both",
    ]);
    assert_eq!(result.code, Exit::Ok, "recant {call}: {result:?}");
    let c_bind = recant(&[
        "bindgen",
        file.path().to_str().unwrap(),
        "--lang",
        "c",
        "--name",
        &c_prefix,
    ]);
    assert_eq!(c_bind.code, Exit::Ok, "{call}: {c_bind:?}");
    let rs_bind = recant(&[
        "bindgen",
        file.path().to_str().unwrap(),
        "--lang",
        "rust",
        "--name",
        "kernel",
    ]);
    assert_eq!(rs_bind.code, Exit::Ok, "{call}: {rs_bind:?}");
    batch.push(&c_prefix, &c_bind.out, &bodies[0], &rs_bind.out, &bodies[1]);
}

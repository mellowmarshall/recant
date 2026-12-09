use crate::bindgen_native::{NativeBatch, compile_with_c_flags};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

struct Vector {
    before: Vec<u32>,
    after: Option<Vec<u32>>,
}

fn good(before: &[u32], after: &[u32]) -> Vector {
    Vector {
        before: before.to_vec(),
        after: Some(after.to_vec()),
    }
}

fn bad(before: &[u32]) -> Vector {
    Vector {
        before: before.to_vec(),
        after: None,
    }
}

fn suite(
    batch: &mut NativeBatch,
    fields: &[(&str, &str, usize, usize)],
    call: &str,
    cases: &[Vector],
) {
    let mut source = String::from("edition \"2027\"\nimport \"std/matrix.rc\" as lib\n");
    let mut paths = Vec::new();
    let mut scalars = 0;
    for &(name, ty, rows, cols) in fields {
        if rows == 0 {
            source += &format!("{name}: {ty}\n");
            paths.push(name.to_owned());
            scalars += 1;
        } else if cols == 0 {
            source += &format!("{name}: [{ty}; {rows}]\n");
            paths.extend((0..rows).map(|i| format!("{name}[{i}]")));
        } else {
            source += &format!("{name}: [[{ty}; {cols}]; {rows}]\n");
            paths.extend(
                (0..rows).flat_map(|r| (0..cols).map(move |c| format!("{name}[{r}][{c}]"))),
            );
        }
    }
    source += &format!("#[budget(erased_bits <= 0)]\nfn main() {{ cant lib::{call} }}\n");
    let inverse_source = source.replace("cant lib::", "recant lib::");
    let file = Temp::with("stdlib-matrix.rc", &source);
    let parsed = recant_syntax::contracts::parse_file(file.path(), &source)
        .unwrap_or_else(|d| panic!("{source}\n{d:?}"));
    let words = parsed
        .arrays
        .iter()
        .map(|a| a.base + a.len)
        .max()
        .unwrap_or(0) as usize;
    let state = |values: &[u32]| {
        assert_eq!(values.len(), paths.len());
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
            for (path, value) in paths.iter().zip(&case.before) {
                *body += &format!("s.{path}={value}{};", if rust { "u32" } else { "u" });
            }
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
                for (path, value) in paths.iter().zip(after) {
                    *body += &if rust {
                        format!("assert_eq!(s.{path},{value}u32);")
                    } else {
                        format!("assert(s.{path}=={value}u);")
                    };
                }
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
                    format!(
                        "assert({c_prefix}_forward(&s)==1);assert(memcmp(&s,&before,sizeof(s))==0);"
                    )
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
    let inverse_file = Temp::with("stdlib-matrix-inverse.rc", &inverse);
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

fn words(values: &[i32]) -> Vec<u32> {
    values.iter().map(|&v| v as u32).collect()
}

#[test]
fn stdlib_matrix_showcase_all_targets() {
    let path = crate::support::examples_dir().join("../ed2027/matrix_showcase.rc");
    let file = path.to_str().unwrap();
    for args in [
        vec!["check", file],
        vec!["test", file, "--engine", "both"],
        vec!["fmt", "--check", file],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        if args[0] == "test" {
            assert!(result.out.contains("1/1 vectors passed"), "{result:?}");
        }
    }
    let mut paths = ["dst_row", "src_row", "scale", "trace"]
        .map(str::to_owned)
        .to_vec();
    for (name, rows, cols) in [("a", 2, 3), ("b", 3, 2), ("out", 2, 2)] {
        paths.extend((0..rows).flat_map(|r| (0..cols).map(move |c| format!("{name}[{r}][{c}]"))));
    }
    let before = words(&[
        0, 1, -2, 7, 1, -2, 3, -4, 5, -6, 7, -8, -9, 10, 11, -12, 1, 2, 3, 4,
    ]);
    let after = words(&[
        0, 1, -2, 496, 1, -2, 3, -4, 5, -6, 7, -8, -9, 10, 11, -12, 331, -378, -136, 158,
    ]);
    for lang in ["c", "rust"] {
        let binding = recant(&["bindgen", file, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        let body = crate::bindgen_native::case(
            lang,
            &paths,
            &before,
            &recant_ast::runs::Outcome::Ok(after.clone()),
            false,
        ) + &crate::bindgen_native::case(
            lang,
            &paths,
            &after,
            &recant_ast::runs::Outcome::Ok(before.clone()),
            true,
        );
        compile_with_c_flags(
            lang,
            &binding.out,
            &body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

#[test]
fn stdlib_matrix_transposes_and_accumulates() {
    let mut batch = NativeBatch::default();
    for (ty, call) in [("u32", "transpose"), ("i32", "transpose_i32")] {
        suite(
            &mut batch,
            &[("mat", ty, 2, 2)],
            &format!("{call}(&mut mat)"),
            &[good(&words(&[1, -2, 3, -4]), &words(&[1, 3, -2, -4]))],
        );
        suite(
            &mut batch,
            &[("mat", ty, 1, 1)],
            &format!("{call}(&mut mat)"),
            &[good(&[u32::MAX], &[u32::MAX])],
        );
    }
    suite(
        &mut batch,
        &[("src", "i32", 2, 3), ("dst", "i32", 3, 2)],
        "transpose_into(&src, &mut dst)",
        &[good(
            &words(&[1, -2, 3, -4, 5, -6, 7, 8, 9, 10, 11, 12]),
            &words(&[1, -2, 3, -4, 5, -6, 8, 4, 7, 15, 14, 6]),
        )],
    );
    suite(
        &mut batch,
        &[("dst", "i32", 2, 3), ("src", "i32", 2, 3)],
        "add_assign(&mut dst, &src)",
        &[good(
            &words(&[7, 8, 9, 10, 11, 12, 1, -2, 3, -4, 5, -6]),
            &words(&[8, 6, 12, 6, 16, 6, 1, -2, 3, -4, 5, -6]),
        )],
    );
    suite(
        &mut batch,
        &[("out", "i32", 0, 0), ("mat", "i32", 2, 2)],
        "trace_acc(&mat, &mut out)",
        &[good(&words(&[7, 1, -2, 3, -4]), &words(&[4, 1, -2, 3, -4]))],
    );
    batch.finish();
}

#[test]
fn stdlib_matrix_rectangular_products_preserve_inputs() {
    let mut batch = NativeBatch::default();
    suite(
        &mut batch,
        &[
            ("mat", "i32", 2, 3),
            ("v", "i32", 3, 0),
            ("out", "i32", 2, 0),
        ],
        "matvec_acc(&mat, &v, &mut out)",
        &[good(
            &words(&[1, -2, 3, -4, 5, -6, -2, 3, -4, 7, -8]),
            &words(&[1, -2, 3, -4, 5, -6, -2, 3, -4, -13, 39]),
        )],
    );
    suite(
        &mut batch,
        &[("a", "i32", 2, 3), ("b", "i32", 3, 2), ("out", "i32", 2, 2)],
        "matmul_acc(&a, &b, &mut out)",
        &[good(
            &words(&[1, -2, 3, -4, 5, -6, 7, -8, -9, 10, 11, -12, 1, 2, 3, 4]),
            &words(&[
                1, -2, 3, -4, 5, -6, 7, -8, -9, 10, 11, -12, 59, -62, -136, 158,
            ]),
        )],
    );
    batch.finish();
}

#[test]
fn stdlib_matrix_swaps_equal_indices_and_bounds() {
    let mut batch = NativeBatch::default();
    for (call, bound, swapped) in [
        ("swap_rows", 2, [-4, 5, -6, 1, -2, 3]),
        ("swap_cols", 3, [-2, 1, 3, 5, -4, -6]),
    ] {
        let memory = words(&[1, -2, 3, -4, 5, -6]);
        let mut cases = vec![good(
            &[vec![0, 1], memory.clone()].concat(),
            &[vec![0, 1], words(&swapped)].concat(),
        )];
        for i in 0..bound {
            let same = [vec![i, i], memory.clone()].concat();
            cases.push(good(&same, &same));
        }
        for indices in [[bound, 0], [0, bound], [bound, bound], [u32::MAX, 0]] {
            cases.push(bad(&[indices.to_vec(), memory.clone()].concat()));
        }
        suite(
            &mut batch,
            &[
                ("first", "u32", 0, 0),
                ("second", "u32", 0, 0),
                ("mat", "i32", 2, 3),
            ],
            &format!("{call}(&mut mat, &first, &second)"),
            &cases,
        );
    }
    batch.finish();
}

#[test]
fn stdlib_matrix_shear_rejects_alias_and_bounds() {
    let mut batch = NativeBatch::default();
    let memory = words(&[1, -2, 3, -4, 5, -6]);
    let mut cases = vec![good(
        &[words(&[0, 1, -2]), memory.clone()].concat(),
        &words(&[0, 1, -2, 9, -12, 15, -4, 5, -6]),
    )];
    for indices in [[0, 0], [1, 1], [2, 0], [0, 2], [u32::MAX, 1]] {
        cases.push(bad(&[indices.to_vec(), vec![2], memory.clone()].concat()));
    }
    suite(
        &mut batch,
        &[
            ("dst", "u32", 0, 0),
            ("src", "u32", 0, 0),
            ("scale", "i32", 0, 0),
            ("mat", "i32", 2, 3),
        ],
        "row_shear_add(&mut mat, &dst, &src, &scale)",
        &cases,
    );
    batch.finish();
}

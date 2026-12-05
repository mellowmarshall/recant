use crate::bindgen_native::{compile_with_c_flags, native};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::process::Command;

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

fn suite(fields: &[(&str, usize)], call: &str, cases: &[Vector]) {
    run_suite(fields, "cant", call, cases);
    let inverse: Vec<_> = cases
        .iter()
        .filter_map(|v| v.after.as_ref().map(|after| good(after, &v.before)))
        .collect();
    if !inverse.is_empty() {
        run_suite(fields, "recant", call, &inverse);
    }
}

fn run_suite(fields: &[(&str, usize)], direction: &str, call: &str, cases: &[Vector]) {
    let mut source = String::from("edition \"2027\"\nimport \"std/bignum.rc\" as lib\n");
    let mut paths = Vec::new();
    let mut scalars = 0;
    for &(name, count) in fields {
        if count == 0 {
            source += &format!("{name}: u32\n");
            paths.push(name.to_owned());
            scalars += 1;
        } else {
            source += &format!("{name}: [u32; {count}]\n");
            paths.extend((0..count).map(|i| format!("{name}[{i}]")));
        }
    }
    source += &format!("#[budget(erased_bits <= 0)]\nfn main() {{ {direction} lib::{call} }}\n");
    let file = Temp::with("stdlib-bignum.rc", &source);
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
    let mut bodies = [String::new(), String::new()];
    for case in cases {
        let expected = case
            .after
            .as_ref()
            .map_or_else(|| "stop SAssert".to_owned(), |v| state(v));
        source += &format!(
            "// run: {} -> {expected} with fuel 4000000 with budget 4000000\n",
            state(&case.before)
        );
        for (j, rust) in [false, true].into_iter().enumerate() {
            let body = &mut bodies[j];
            *body += if rust {
                "{ let mut s=KernelState::default();"
            } else {
                "{ KernelState s={0};"
            };
            for (path, value) in paths.iter().zip(&case.before) {
                *body += &format!("s.{path}={value}{};", if rust { "u32" } else { "u" });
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
                for (path, value) in paths.iter().zip(after) {
                    *body += &if rust {
                        format!("assert_eq!(s.{path},{value}u32);")
                    } else {
                        format!("assert(s.{path}=={value}u);")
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
    std::fs::write(file.path(), &source).unwrap();
    let engine = if call.starts_with("mul_acc_limbs") {
        "mir"
    } else {
        "both"
    };
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", engine]);
    assert_eq!(result.code, Exit::Ok, "{call}: {result:?}");
    if engine == "mir" {
        pisa_product(
            file.path().to_str().unwrap(),
            &source,
            parsed.program.vars.len(),
        );
    }
    for (j, lang) in ["c", "rust"].into_iter().enumerate() {
        let binding = recant(&[
            "bindgen",
            file.path().to_str().unwrap(),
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
        compile_native(
            lang,
            &text,
            &bodies[j],
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

fn pisa_product(file: &str, source: &str, vars: usize) {
    use recant_ast::runs::{Outcome, outcome, runs};
    for run in runs(source).unwrap() {
        let mut checks = vec![(run.start.clone(), run.want.clone(), false)];
        if let Outcome::Ok(end) = &run.want {
            checks.push((end.clone(), Outcome::Ok(run.start), true));
        }
        for (start, expected, backward) in checks {
            let store = format!(
                "{} m {}",
                crate::support::csv(&start[..vars]),
                crate::support::csv(&start[vars..])
            );
            let mut args = vec![
                "run", file, "--engine", "emu", "--steps", "20000000", "--store", &store,
            ];
            if backward {
                args.push("--backward");
            }
            let result = recant(&args);
            assert_eq!(
                result.code,
                if matches!(expected, Outcome::Ok(_)) {
                    Exit::Ok
                } else {
                    Exit::Stop
                },
                "{result:?}"
            );
            assert_eq!(outcome(result.out.trim()).unwrap(), expected, "{result:?}");
        }
    }
}
fn compile_native(lang: &str, bindings: &str, body: &str, flags: &[&str]) {
    if lang == "c" {
        compile_with_c_flags(lang, bindings, body, flags);
    } else {
        let source = Temp::with(
            "bignum.rs",
            &format!("#![forbid(unsafe_code)]\n{bindings}\nfn main() {{ {body} }}"),
        );
        let binary = Temp::new("bignum-native");
        native(
            Command::new("rustc")
                .args([
                    "--edition",
                    "2021",
                    "-D",
                    "warnings",
                    "--crate-name",
                    "bignum_host",
                ])
                .arg(source.path())
                .arg("-o")
                .arg(binary.path()),
        );
        native(&mut Command::new(binary.path()));
    }
}

fn pair(flag: u32, a: &[u32], b: &[u32]) -> Vec<u32> {
    [vec![flag], a.to_vec(), b.to_vec()].concat()
}

#[test]
fn stdlib_bignum_add_sub_wrap_and_predicates() {
    for n in [1, 4, 8] {
        let zero = vec![0; n];
        let max = vec![u32::MAX; n];
        let mut one = zero.clone();
        one[0] = 1;
        let mut high = zero.clone();
        high[n - 1] = 1;
        let fields = [("flag", 0), ("a", n), ("b", n)];
        let addition = [
            good(&pair(0, &max, &one), &pair(1, &zero, &one)),
            good(&pair(6, &zero, &high), &pair(6, &high, &high)),
            good(&pair(9, &one, &max), &pair(8, &zero, &max)),
        ];
        suite(
            &fields,
            &format!("add_limbs::<{n}>(&mut a, &b, &mut flag)"),
            &addition,
        );
        let subtraction: Vec<_> = addition
            .iter()
            .map(|v| good(v.after.as_ref().unwrap(), &v.before))
            .chain([good(&pair(0, &zero, &one), &pair(1, &max, &one))])
            .collect();
        suite(
            &fields,
            &format!("sub_limbs::<{n}>(&mut a, &b, &mut flag)"),
            &subtraction,
        );
        suite(
            &[("a", n), ("b", n)],
            &format!("add_limbs_wrap::<{n}>(&mut a, &b)"),
            &[
                good(
                    &[max.clone(), one.clone()].concat(),
                    &[zero.clone(), one.clone()].concat(),
                ),
                good(
                    &[one.clone(), max.clone()].concat(),
                    &[zero.clone(), max.clone()].concat(),
                ),
            ],
        );
        let inputs = [
            (&zero, &zero),
            (&one, &one),
            (&zero, &one),
            (&one, &zero),
            (&max, &high),
            (&high, &max),
            (&one, &high),
        ];
        for (method, equal) in [("cmp_lt_limbs", false), ("eq_limbs", true)] {
            let cases: Vec<_> = inputs
                .iter()
                .map(|(a, b)| {
                    let predicate = if equal {
                        a == b
                    } else {
                        a.iter().rev().cmp(b.iter().rev()).is_lt()
                    };
                    good(&pair(10, a, b), &pair(10 ^ u32::from(predicate), a, b))
                })
                .collect();
            suite(
                &fields,
                &format!("{method}::<{n}>(&a, &b, &mut flag)"),
                &cases,
            );
        }
        let cases: Vec<_> = [&zero, &one, &high, &max]
            .iter()
            .map(|a| {
                good(
                    &[vec![7], a.to_vec()].concat(),
                    &[vec![7 ^ u32::from(a.iter().all(|x| *x == 0))], a.to_vec()].concat(),
                )
            })
            .collect();
        suite(
            &[("flag", 0), ("a", n)],
            &format!("is_zero_limbs::<{n}>(&a, &mut flag)"),
            &cases,
        );
    }
}

#[test]
fn stdlib_bignum_rotate_every_limb_boundary() {
    for n in [1, 4, 8] {
        let mut cases = Vec::new();
        for bit in 0..32 * n {
            let mut before = vec![0; n];
            before[bit / 32] = 1 << (bit % 32);
            let mut after = vec![0; n];
            let next = (bit + 1) % (32 * n);
            after[next / 32] = 1 << (next % 32);
            cases.push(good(&before, &after));
        }
        suite(&[("a", n)], &format!("rotl1_limbs::<{n}>(&mut a)"), &cases);
    }
}

#[test]
fn stdlib_bignum_widening_product_accumulates() {
    for n in [1, 4, 8] {
        let max = vec![u32::MAX; n];
        let zero = vec![0; n * 2];
        let mut squared = vec![u32::MAX; n * 2];
        squared[..n].fill(0);
        squared[0] = 1;
        squared[n] = u32::MAX - 1;
        let mut accumulated = squared.clone();
        accumulated[0] = 0;
        let mut patterned = vec![0; n];
        patterned[0] = 0x12345678;
        patterned[n - 1] |= 0x87654321;
        let mut one = vec![0; n];
        one[0] = 1;
        let mut identity = patterned.clone();
        identity.resize(2 * n, 0);
        let cases = [
            good(
                &[max.clone(), max.clone(), zero.clone()].concat(),
                &[max.clone(), max.clone(), squared].concat(),
            ),
            good(
                &[max.clone(), max.clone(), vec![u32::MAX; 2 * n]].concat(),
                &[max.clone(), max.clone(), accumulated].concat(),
            ),
            good(
                &[patterned.clone(), one.clone(), zero].concat(),
                &[patterned, one, identity].concat(),
            ),
        ];
        suite(
            &[("a", n), ("b", n), ("out", 2 * n)],
            &format!("mul_acc_limbs::<{n}, {}>(&a, &b, &mut out)", 2 * n),
            &cases,
        );
    }
    suite(
        &[("a", 1), ("b", 1), ("out", 1)],
        "mul_acc_limbs::<1, 1>(&a, &b, &mut out)",
        &[bad(&[1, 1, 0])],
    );
}

#[test]
fn stdlib_bignum_modular_add_and_inverse() {
    for n in [1, 4, 8] {
        let mut modulus = vec![u32::MAX; n];
        modulus[n - 1] >>= 1;
        modulus[0] -= 18;
        let zero = vec![0; n];
        let mut one = zero.clone();
        one[0] = 1;
        let mut two = zero.clone();
        two[0] = 2;
        let mut pm1 = modulus.clone();
        pm1[0] -= 1;
        let mut pm2 = modulus.clone();
        pm2[0] -= 2;
        let vector = |a: &[u32], b: &[u32], result: &[u32]| {
            good(
                &[a.to_vec(), b.to_vec(), modulus.clone()].concat(),
                &[result.to_vec(), b.to_vec(), modulus.clone()].concat(),
            )
        };
        suite(
            &[("a", n), ("b", n), ("modulus", n)],
            &format!("mod_add_limbs::<{n}>(&mut a, &b, &modulus)"),
            &[
                vector(&one, &one, &two),
                vector(&pm1, &one, &zero),
                vector(&pm1, &two, &one),
                vector(&pm1, &pm1, &pm2),
                vector(&zero, &pm1, &pm1),
                bad(&[modulus.clone(), one.clone(), modulus.clone()].concat()),
                bad(&[one.clone(), modulus.clone(), modulus.clone()].concat()),
                bad(&[vec![u32::MAX; n], one.clone(), modulus.clone()].concat()),
                bad(&[one.clone(), vec![u32::MAX; n], modulus].concat()),
            ],
        );
        let modulus = vec![u32::MAX; n];
        let mut pm1 = modulus.clone();
        pm1[0] -= 1;
        let mut pm2 = modulus.clone();
        pm2[0] -= 2;
        suite(
            &[("a", n), ("b", n), ("modulus", n)],
            &format!("mod_add_limbs::<{n}>(&mut a, &b, &modulus)"),
            &[
                good(
                    &[pm1.clone(), pm1.clone(), modulus.clone()].concat(),
                    &[pm2, pm1, modulus].concat(),
                ),
                good(
                    &[zero.clone(), zero.clone(), one.clone()].concat(),
                    &[zero.clone(), zero.clone(), one].concat(),
                ),
                bad(&[zero.clone(), zero.clone(), zero].concat()),
            ],
        );
    }
}

#[test]
fn stdlib_bignum_showcase_both_engines() {
    let path = crate::support::examples_dir().join("../ed2027/bignum_showcase.rc");
    for args in [
        vec!["check", path.to_str().unwrap()],
        vec!["test", path.to_str().unwrap(), "--engine", "both"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
}

#[cfg(feature = "opt-in")]
use crate::bindgen_native::{NativeBatch, emit_field_check, emit_field_init};
#[cfg(feature = "opt-in")]
use crate::support::Temp;
use crate::support::recant;
use recant_cli::exit::Exit;

#[cfg(feature = "opt-in")]
struct Vector {
    before: Vec<u32>,
    after: Option<Vec<u32>>,
}

#[cfg(feature = "opt-in")]
fn good(before: &[u32], after: &[u32]) -> Vector {
    Vector {
        before: before.to_vec(),
        after: Some(after.to_vec()),
    }
}

#[cfg(feature = "opt-in")]
fn bad(before: &[u32]) -> Vector {
    Vector {
        before: before.to_vec(),
        after: None,
    }
}

#[cfg(feature = "opt-in")]
fn suite(batch: &mut NativeBatch, fields: &[(&str, usize)], call: &str, cases: &[Vector]) {
    run_suite(batch, fields, "cant", call, cases);
    let inverse: Vec<_> = cases
        .iter()
        .filter_map(|v| v.after.as_ref().map(|after| good(after, &v.before)))
        .collect();
    if !inverse.is_empty() {
        run_suite(batch, fields, "recant", call, &inverse);
    }
}

#[cfg(feature = "opt-in")]
fn run_suite(
    batch: &mut NativeBatch,
    fields: &[(&str, usize)],
    direction: &str,
    call: &str,
    cases: &[Vector],
) {
    let mut source = String::from("edition \"2027\"\nimport \"std/bignum.rc\" as lib\n");
    let mut total_values = 0;
    let mut scalars = 0;
    for &(name, count) in fields {
        if count == 0 {
            source += &format!("{name}: u32\n");
            total_values += 1;
            scalars += 1;
        } else {
            source += &format!("{name}: [u32; {count}]\n");
            total_values += count;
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
            "// run: {} -> {expected} with fuel 4000000 with budget 4000000\n",
            state(&case.before)
        );
        for (j, rust) in [false, true].into_iter().enumerate() {
            let body = &mut bodies[j];
            *body += &if rust {
                "{ let mut s=KernelState::default();".to_owned()
            } else {
                format!("{{ {c_state} s={{0}};")
            };
            emit_field_init(body, fields, &case.before, rust);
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
                emit_field_check(body, fields, after, rust);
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
    std::fs::write(file.path(), &source).unwrap();
    let engine = if call.starts_with("mul_acc_limbs") {
        "mir"
    } else {
        "both"
    };
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", engine]);
    assert_eq!(result.code, Exit::Ok, "{call}: {result:?}");
    if engine == "mir" {
        pisa_product(&parsed, &source, words as u32);
    }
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

#[cfg(feature = "opt-in")]
fn pisa_product(parsed: &recant_ast::contracts::Contracted, source: &str, words: u32) {
    use recant_ast::runs::{Outcome as RunOutcome, runs};
    use recant_backend::exec::Outcome;
    use recant_emu::machine::Dir;
    let module = recant_mir::lower::lower_contracted(parsed).unwrap().0;
    let checked = recant_mir::wf::check(&module).unwrap();
    let pisa = recant_backend::compile_mem(&checked, words).unwrap();
    for run in runs(source).unwrap() {
        match run.want {
            RunOutcome::Ok(after) => {
                for (before, want, dir) in [
                    (&run.start, &after, Dir::Forward),
                    (&after, &run.start, Dir::Backward),
                ] {
                    assert_eq!(
                        pisa.run(pisa.load(before, dir), 20_000_000),
                        Outcome::Done(want.clone())
                    );
                }
            }
            RunOutcome::Stop(_) => {
                let Outcome::Assert(machine) =
                    pisa.run(pisa.load(&run.start, Dir::Forward), 20_000_000)
                else {
                    panic!("expected SAssert");
                };
                assert_eq!(pisa.store(&machine), run.start);
            }
        }
    }
}
#[cfg(feature = "opt-in")]
fn pair(flag: u32, a: &[u32], b: &[u32]) -> Vec<u32> {
    [vec![flag], a.to_vec(), b.to_vec()].concat()
}

#[cfg(feature = "opt-in")]
fn check_add_sub_wrap_and_predicates(batch: &mut NativeBatch, n: usize) {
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
        batch,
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
        batch,
        &fields,
        &format!("sub_limbs::<{n}>(&mut a, &b, &mut flag)"),
        &subtraction,
    );
    suite(
        batch,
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
            batch,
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
        batch,
        &[("flag", 0), ("a", n)],
        &format!("is_zero_limbs::<{n}>(&a, &mut flag)"),
        &cases,
    );
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_bignum_add_sub_wrap_and_predicates_1_4() {
    let mut batch = NativeBatch::default();
    check_add_sub_wrap_and_predicates(&mut batch, 1);
    check_add_sub_wrap_and_predicates(&mut batch, 4);
    batch.finish();
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_bignum_add_sub_wrap_and_predicates_8() {
    let mut batch = NativeBatch::default();
    check_add_sub_wrap_and_predicates(&mut batch, 8);
    batch.finish();
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_bignum_rotate_every_limb_boundary() {
    let mut batch = NativeBatch::default();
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
        suite(
            &mut batch,
            &[("a", n)],
            &format!("rotl1_limbs::<{n}>(&mut a)"),
            &cases,
        );
    }
    batch.finish();
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_bignum_widening_product_accumulates() {
    let mut batch = NativeBatch::default();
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
            &mut batch,
            &[("a", n), ("b", n), ("out", 2 * n)],
            &format!("mul_acc_limbs::<{n}, {}>(&a, &b, &mut out)", 2 * n),
            &cases,
        );
    }
    suite(
        &mut batch,
        &[("a", 1), ("b", 1), ("out", 1)],
        "mul_acc_limbs::<1, 1>(&a, &b, &mut out)",
        &[bad(&[1, 1, 0])],
    );
    batch.finish();
}

#[cfg(feature = "opt-in")]
fn check_modular_add_and_inverse(batch: &mut NativeBatch, n: usize) {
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
    let max_modulus = vec![u32::MAX; n];
    let mut max_pm1 = max_modulus.clone();
    max_pm1[0] -= 1;
    let mut max_pm2 = max_modulus.clone();
    max_pm2[0] -= 2;
    suite(
        batch,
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
            good(
                &[max_pm1.clone(), max_pm1.clone(), max_modulus.clone()].concat(),
                &[max_pm2, max_pm1, max_modulus].concat(),
            ),
            good(
                &[zero.clone(), zero.clone(), one.clone()].concat(),
                &[zero.clone(), zero.clone(), one].concat(),
            ),
            bad(&[zero.clone(), zero.clone(), zero].concat()),
        ],
    );
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_bignum_modular_add_and_inverse_1_4() {
    let mut batch = NativeBatch::default();
    check_modular_add_and_inverse(&mut batch, 1);
    check_modular_add_and_inverse(&mut batch, 4);
    batch.finish();
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_bignum_modular_add_and_inverse_8() {
    let mut batch = NativeBatch::default();
    check_modular_add_and_inverse(&mut batch, 8);
    batch.finish();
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

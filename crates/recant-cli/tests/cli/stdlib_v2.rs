use crate::bindgen_native::compile_with_c_flags;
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

fn suite(module: &str, fields: &[(&str, &str, usize)], call: &str, cases: &[Vector]) {
    let mut source = format!("edition \"2027\"\nimport \"std/{module}.rc\" as lib\n");
    let mut paths = Vec::new();
    let mut scalars = 0;
    for &(name, ty, len) in fields {
        if len == 0 {
            source += &format!("{name}: {ty}\n");
            paths.push(name.to_owned());
            scalars += 1;
        } else {
            source += &format!("{name}: [{ty}; {len}]\n");
            paths.extend((0..len).map(|i| format!("{name}[{i}]")));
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
                    "assert(kernel_forward(&s)==1);(void)before;"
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
        compile_with_c_flags(
            lang,
            &text,
            &bodies[j],
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

#[test]
fn stdlib_v2_chacha_rfc8439_block() {
    let key = [
        0x03020100, 0x07060504, 0x0b0a0908, 0x0f0e0d0c, 0x13121110, 0x17161514, 0x1b1a1918,
        0x1f1e1d1c,
    ];
    let nonce = [0x09000000, 0x4a000000, 0];
    let block = [
        0xe4e7f110, 0x15593bd1, 0x1fdd0f50, 0xc47120a3, 0xc7f4d1c7, 0x0368c033, 0x9aaa2204,
        0x4e6cd4c3, 0x466482d2, 0x09aa9f07, 0x05d7c214, 0xa2028bd9, 0xd19c12b5, 0xb94e16de,
        0xe883d0cb, 0x4e3c50a2,
    ];
    let mut cases = Vec::new();
    for seed in [0, 0xa5a5a5a5] {
        let before = [vec![1], key.to_vec(), nonce.to_vec(), vec![seed; 16]].concat();
        let after = [
            vec![1],
            key.to_vec(),
            nonce.to_vec(),
            block.iter().map(|w| w ^ seed).collect(),
        ]
        .concat();
        cases.push(good(&before, &after));
    }
    suite(
        "hash",
        &[
            ("counter", "u32", 0),
            ("key", "u32", 8),
            ("nonce", "u32", 3),
            ("out", "u32", 16),
        ],
        "chacha20_block(&key, &counter, &nonce, &mut out)",
        &cases,
    );
}

#[test]
fn stdlib_v2_crc_ieee_and_present() {
    suite(
        "hash",
        &[("crc", "u32", 0), ("byte", "u32", 0)],
        "crc32_byte(&mut crc, &byte)",
        &[
            good(&[0xffffffff, 49], &[0x7c231048, 49]),
            good(&[0, 0], &[0, 0]),
            bad(&[0xffffffff, 256]),
        ],
    );
    let data: Vec<u32> = b"123456789".iter().map(|&b| u32::from(b)).collect();
    let before = [vec![0xffffffff, 9], data.clone()].concat();
    let after = [vec![0xcbf43926 ^ 0xffffffff, 9], data.clone()].concat();
    let empty = [vec![0x12345678, 0], data.clone()].concat();
    let invalid = [vec![0xffffffff, 10], data].concat();
    suite(
        "hash",
        &[("crc", "u32", 0), ("n", "u32", 0), ("data", "u32", 9)],
        "crc32_block(&mut crc, &data, &n)",
        &[good(&before, &after), good(&empty, &empty), bad(&invalid)],
    );
    let input: Vec<u32> = (0..16).collect();
    let sbox = vec![12, 5, 6, 11, 9, 0, 10, 13, 3, 14, 15, 8, 4, 7, 1, 2];
    let before = [vec![16], input.clone()].concat();
    let after = [vec![16], sbox].concat();
    let mut invalid = before.clone();
    invalid[5] = 16;
    let oob = [vec![17], input.clone()].concat();
    let empty = [vec![0], input].concat();
    suite(
        "hash",
        &[("n", "u32", 0), ("buf", "u8", 16)],
        "present_sbox_apply(&mut buf, &n)",
        &[
            good(&before, &after),
            good(&empty, &empty),
            bad(&invalid),
            bad(&oob),
        ],
    );
}

#[test]
fn stdlib_v2_wavelets_and_fir() {
    let input = [5i32, -2, -7, 8, 11, -6, -3, 4];
    for name in ["haar_forward", "cdf53_forward"] {
        let mut cases = Vec::new();
        for n in [0, 2, 4, 6, 8, 3, 9, u32::MAX] {
            let before = [vec![n], input.map(|x| x as u32).to_vec()].concat();
            if n > 8 || n % 2 != 0 || (name == "cdf53_forward" && n < 4) {
                cases.push(bad(&before));
                continue;
            }
            let mut a = input;
            let n = n as usize;
            if name == "haar_forward" {
                for pair in a[..n].as_chunks_mut::<2>().0 {
                    let x = pair[0];
                    let y = pair[1];
                    pair[0] = (x + y) >> 1;
                    pair[1] = y - x;
                }
            } else {
                for i in (1..n).step_by(2) {
                    a[i] -= (a[i - 1] + a[if i + 1 < n { i + 1 } else { i - 1 }]) >> 1;
                }
                for i in (0..n).step_by(2) {
                    a[i] += (a[if i == 0 { 1 } else { i - 1 }] + a[i + 1] + 2) >> 2;
                }
            }
            let after = [vec![n as u32], a.map(|x| x as u32).to_vec()].concat();
            cases.push(good(&before, &after));
        }
        suite(
            "dsp",
            &[("n", "u32", 0), ("a", "i32", 8)],
            &format!("{name}(&mut a, &n)"),
            &cases,
        );
    }
    suite(
        "dsp",
        &[("out", "i32", 0), ("samples", "i32", 4), ("taps", "i32", 4)],
        "fir_acc(&samples, &taps, &mut out)",
        &[good(
            &[
                7,
                2,
                (-3i32) as u32,
                4,
                (-5i32) as u32,
                6,
                7,
                (-8i32) as u32,
                9,
            ],
            &[
                (-79i32) as u32,
                2,
                (-3i32) as u32,
                4,
                (-5i32) as u32,
                6,
                7,
                (-8i32) as u32,
                9,
            ],
        )],
    );
}

#[test]
fn stdlib_v2_rotation_angles_and_exact_inverse() {
    let angles = [0.0_f64, 15.0, 30.0, 45.0, 60.0, 75.0, 90.0, -45.0];
    let tangent = [0, 8628, 17560, 27146, 37837, 50288, 65536, -27146];
    let sine = [0, 16962, 32768, 46341, 56756, 63303, 65536, -46341];
    let mut cases = Vec::new();
    for (step, angle) in angles.into_iter().enumerate() {
        for (x, y) in [(100i32, 0i32), (41, -23), (-31, 73), (0, 0)] {
            let u = x - ((y * tangent[step]) >> 16);
            let v = y + ((u * sine[step]) >> 16);
            let u = u - ((v * tangent[step]) >> 16);
            let rad = angle.to_radians();
            assert!(
                (f64::from(u) - (f64::from(x) * rad.cos() - f64::from(y) * rad.sin())).abs() <= 2.0
            );
            assert!(
                (f64::from(v) - (f64::from(x) * rad.sin() + f64::from(y) * rad.cos())).abs() <= 2.0
            );
            cases.push(good(
                &[x as u32, y as u32, step as u32],
                &[u as u32, v as u32, step as u32],
            ));
        }
    }
    cases.push(bad(&[1, 2, 8]));
    cases.push(bad(&[1, 2, u32::MAX]));
    suite(
        "dsp",
        &[("x", "i32", 0), ("y", "i32", 0), ("step", "u32", 0)],
        "rotate_q16(&mut x, &mut y, &step)",
        &cases,
    );
}

#[test]
fn stdlib_v2_prefix_queries() {
    let mut sorted = Vec::new();
    let mut counts = Vec::new();
    let mut extrema = Vec::new();
    for a in [
        [1, 2, 2, 4],
        [4, 2, 2, 1],
        [7, 7, 7, 7],
        [u32::MAX, 0, 0, u32::MAX],
    ] {
        for n in 0..=5usize {
            let b = [vec![n as u32, 1], a.to_vec()].concat();
            let c = [vec![n as u32, 2, u32::MAX], a.to_vec()].concat();
            let e = [vec![n as u32, 7, 9], a.to_vec()].concat();
            if n > 4 {
                sorted.push(bad(&b));
                counts.push(bad(&c));
                extrema.push(bad(&e));
                continue;
            }
            let mut end = b.clone();
            end[1] ^= u32::from(a[..n].windows(2).all(|p| p[0] <= p[1]));
            sorted.push(good(&b, &end));
            let mut end = c.clone();
            end[2] = end[2].wrapping_add(a[..n].iter().filter(|&&v| v == 2).count() as u32);
            counts.push(good(&c, &end));
            if n == 0 {
                extrema.push(bad(&e));
            } else {
                let min = *a[..n].iter().min().unwrap();
                let max = *a[..n].iter().max().unwrap();
                let mut end = e.clone();
                end[1] ^= a[..n].iter().position(|&x| x == min).unwrap() as u32;
                end[2] ^= a[..n].iter().position(|&x| x == max).unwrap() as u32;
                extrema.push(good(&e, &end));
            }
        }
    }
    suite(
        "search",
        &[("n", "u32", 0), ("out", "bool", 0), ("a", "u32", 4)],
        "is_sorted_acc(&a, &n, &mut out)",
        &sorted,
    );
    suite(
        "search",
        &[
            ("n", "u32", 0),
            ("target", "u32", 0),
            ("count", "u32", 0),
            ("a", "u32", 4),
        ],
        "count_eq_acc(&a, &n, &target, &mut count)",
        &counts,
    );
    suite(
        "search",
        &[
            ("n", "u32", 0),
            ("min_idx", "u32", 0),
            ("max_idx", "u32", 0),
            ("a", "u32", 4),
        ],
        "min_max_index_acc(&a, &n, &mut min_idx, &mut max_idx)",
        &extrema,
    );
}

#[test]
fn stdlib_v2_binary_search_boundaries() {
    for capacity in [1usize, 8, 1024] {
        let a: Vec<u32> = (0..capacity).map(|i| 2 + (i / 2) as u32 * 4).collect();
        let mut cases = Vec::new();
        for n in [0, 1, capacity, capacity + 1] {
            for target in [0, 2, a[capacity / 2], a[capacity - 1], 3, u32::MAX] {
                let before = [vec![n as u32, target, 1, 77], a.clone()].concat();
                if n > capacity || n > 1024 {
                    cases.push(bad(&before));
                    continue;
                }
                let mut after = before.clone();
                if let Some(i) = a[..n].iter().position(|&x| x == target) {
                    after[2] ^= 1;
                    after[3] ^= i as u32;
                }
                cases.push(good(&before, &after));
            }
        }
        suite(
            "search",
            &[
                ("n", "u32", 0),
                ("target", "u32", 0),
                ("found", "bool", 0),
                ("index", "u32", 0),
                ("a", "u32", capacity),
            ],
            "binary_search_acc(&a, &n, &target, &mut found, &mut index)",
            &cases,
        );
    }
    suite(
        "search",
        &[
            ("n", "u32", 0),
            ("target", "u32", 0),
            ("found", "bool", 0),
            ("index", "u32", 0),
            ("a", "u32", 4),
        ],
        "binary_search_acc(&a, &n, &target, &mut found, &mut index)",
        &[
            good(&[4, 9, 0, 0, 1, 3, 7, 9], &[4, 9, 1, 3, 1, 3, 7, 9]),
            good(&[4, 5, 0, 0, 1, 3, 7, 9], &[4, 5, 0, 0, 1, 3, 7, 9]),
        ],
    );
}

#[test]
fn stdlib_v2_comparators_all_permutations() {
    suite(
        "search",
        &[("a", "u32", 0), ("b", "u32", 0), ("swapped", "bool", 0)],
        "cswap_u32(&mut a, &mut b, &mut swapped)",
        &[
            good(&[2, 1, 0], &[1, 2, 1]),
            good(&[1, 2, 0], &[1, 2, 0]),
            good(&[2, 2, 0], &[2, 2, 0]),
            good(&[u32::MAX, 0, 0], &[0, u32::MAX, 1]),
            bad(&[2, 1, 1]),
        ],
    );
    let mut inputs = Vec::new();
    for a in 0..4 {
        for b in 0..4 {
            for c in 0..4 {
                for d in 0..4 {
                    let v = [a, b, c, d];
                    if (0..4).all(|i| (i + 1..4).all(|j| v[i] != v[j])) {
                        inputs.push(v);
                    }
                }
            }
        }
    }
    assert_eq!(inputs.len(), 24);
    inputs.extend([[7, 7, 7, 7], [u32::MAX, 0, u32::MAX, 0], [2, 1, 2, 1]]);
    let mut cases = Vec::new();
    for a in inputs {
        for initial_history in [0, 0xffffffc0] {
            let before = [vec![initial_history], a.to_vec()].concat();
            let mut sorted = a;
            let mut history = initial_history;
            for (bit, (i, j)) in [(0, 1), (3, 2), (0, 2), (1, 3), (0, 1), (2, 3)]
                .into_iter()
                .enumerate()
            {
                if sorted[i] > sorted[j] {
                    sorted.swap(i, j);
                    history |= 1 << bit;
                }
            }
            let mut expected = a;
            expected.sort();
            assert_eq!(sorted, expected);
            cases.push(good(&before, &[vec![history], expected.to_vec()].concat()));
        }
    }
    cases.push(bad(&[1, 4, 3, 2, 1]));
    suite(
        "search",
        &[("hist", "u32", 0), ("a", "u32", 4)],
        "bitonic_sort4(&mut a, &mut hist)",
        &cases,
    );
}

#[test]
fn stdlib_v2_showcase_both_engines() {
    let path = crate::support::examples_dir().join("../ed2027/stdlib_v2_showcase.rc");
    let result = recant(&["test", path.to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(result.out.contains("2/2 vectors passed"), "{result:?}");
}

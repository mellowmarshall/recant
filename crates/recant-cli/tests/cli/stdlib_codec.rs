use crate::stdlib_codec_targets::{bad, compile, good, suite};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

#[test]
fn stdlib_codec_zigzag_and_gray_all_targets() {
    for (ty, bits) in [("u32", 32), ("u64", 64)] {
        let mask = if bits == 32 {
            u32::MAX as u64
        } else {
            u64::MAX
        };
        let values = [0, 1, 65535, (1 << (bits - 1)) - 1, 1 << (bits - 1), mask];
        let encoded = [0, 2, 131070, mask - 1, mask, 1];
        for (operation, pairs) in [
            (
                "encode",
                values.into_iter().zip(encoded).collect::<Vec<_>>(),
            ),
            ("decode", encoded.into_iter().zip(values).collect()),
        ] {
            let cases = pairs
                .iter()
                .flat_map(|&(src, dst)| {
                    [
                        good(&[src, 0], &[src, dst]),
                        good(&[src, mask], &[src, dst ^ mask]),
                    ]
                })
                .collect::<Vec<_>>();
            suite(
                &[("src", ty, 0), ("dst", ty, 0)],
                &format!("zigzag_{operation}_{ty}(&src, &mut dst)"),
                &cases,
            );
        }
        suite(
            &[("src", ty, 0), ("encoded", ty, 0), ("decoded", ty, 0)],
            &format!(
                "zigzag_encode_{ty}(&src, &mut encoded)\ncant lib::zigzag_decode_{ty}(&encoded, &mut decoded)"
            ),
            &values
                .into_iter()
                .zip(encoded)
                .map(|(x, z)| good(&[x, 0, 0], &[x, z, x]))
                .collect::<Vec<_>>(),
        );
    }
    let values = [0, 1, 65535, 0x7fffffff, 0x80000000, 0xffffffff];
    let encoded = [0, 1, 0x8000, 0x40000000, 0xc0000000, 0x80000000];
    for (operation, pairs) in [
        (
            "encode",
            values.into_iter().zip(encoded).collect::<Vec<_>>(),
        ),
        ("decode", encoded.into_iter().zip(values).collect()),
    ] {
        suite(
            &[("src", "u32", 0), ("dst", "u32", 0)],
            &format!("gray_{operation}_u32(&src, &mut dst)"),
            &pairs
                .into_iter()
                .flat_map(|(x, y)| {
                    [
                        good(&[x, 0], &[x, y]),
                        good(&[x, 0xffffffff], &[x, y ^ 0xffffffff]),
                    ]
                })
                .collect::<Vec<_>>(),
        );
    }
    suite(
        &[
            ("src", "u32", 0),
            ("encoded", "u32", 0),
            ("decoded", "u32", 0),
        ],
        "gray_encode_u32(&src, &mut encoded)\ncant lib::gray_decode_u32(&encoded, &mut decoded)",
        &values
            .into_iter()
            .zip(encoded)
            .map(|(x, g)| good(&[x, 0, 0], &[x, g, x]))
            .collect::<Vec<_>>(),
    );
}

#[test]
fn stdlib_codec_morton_all_targets() {
    let triples = [
        [0, 0, 0],
        [1, 0, 1],
        [0, 1, 2],
        [1, 1, 3],
        [65535, 0, 0x55555555],
        [0, 65535, 0xaaaaaaaa],
        [65535, 65535, 0xffffffff],
        [0x5555, 0xaaaa, 0x99999999],
    ];
    let mut encoded = Vec::new();
    let mut decoded = Vec::new();
    for [x, y, z] in triples {
        for seed in [0, 0xffffffff] {
            encoded.push(good(&[x, y, seed], &[x, y, z ^ seed]));
            decoded.push(good(&[seed, seed, z], &[x ^ seed, y ^ seed, z]));
        }
    }
    for [x, y] in [[65536, 0], [0, 65536], [0xffffffff, 1], [1, 0xffffffff]] {
        encoded.push(bad(&[x, y, 7]));
    }
    let fields = [("x", "u32", 0), ("y", "u32", 0), ("z", "u32", 0)];
    suite(&fields, "morton2d_encode(&x, &y, &mut z)", &encoded);
    suite(&fields, "morton2d_decode(&z, &mut x, &mut y)", &decoded);
    suite(
        &[
            ("x", "u32", 0),
            ("y", "u32", 0),
            ("z", "u32", 0),
            ("dx", "u32", 0),
            ("dy", "u32", 0),
        ],
        "morton2d_encode(&x, &y, &mut z)\ncant lib::morton2d_decode(&z, &mut dx, &mut dy)",
        &triples
            .into_iter()
            .map(|[x, y, z]| good(&[x, y, 0, 0, 0], &[x, y, z, x, y]))
            .collect::<Vec<_>>(),
    );
}

#[test]
fn stdlib_codec_bytes_all_targets() {
    for (order, word) in [("le", 0x80ff0100), ("be", 0x0001ff80)] {
        let mut packed = vec![
            good(&[0, 0, 1, 255, 128], &[word, 0, 1, 255, 128]),
            good(
                &[0xffffffff, 0, 1, 255, 128],
                &[word ^ 0xffffffff, 0, 1, 255, 128],
            ),
            good(&[0, 0, 0, 0, 0], &[0, 0, 0, 0, 0]),
            good(&[0, 255, 255, 255, 255], &[0xffffffff, 255, 255, 255, 255]),
        ];
        for i in 0..4 {
            for invalid in [256, 0xffffffff] {
                let mut values = vec![7, 1, 2, 3, 4];
                values[i + 1] = invalid;
                packed.push(bad(&values));
            }
        }
        let fields = [("word", "u32", 0), ("bytes", "u32", 4)];
        suite(
            &fields,
            &format!("pack_bytes4_{order}(&bytes, &mut word)"),
            &packed,
        );
        let cases = [0, 1, 65535, 0x7fffffff, 0x80000000, 0xffffffff, word]
            .into_iter()
            .flat_map(|w| {
                let bytes = if order == "le" {
                    (w as u32).to_le_bytes()
                } else {
                    (w as u32).to_be_bytes()
                };
                [0, 0xffffffff].map(|seed| {
                    good(
                        &[w, seed, seed, seed, seed],
                        &[vec![w], bytes.map(|b| u64::from(b) ^ seed).to_vec()].concat(),
                    )
                })
            })
            .collect::<Vec<_>>();
        suite(
            &fields,
            &format!("unpack_bytes4_{order}(&word, &mut bytes)"),
            &cases,
        );
    }
}

#[test]
fn stdlib_codec_delta_and_whitening_all_targets() {
    for (ty, name) in [("u32", "delta_encode"), ("i32", "delta_encode_i32")] {
        suite(
            &[("buf", ty, 1)],
            &format!("{name}(&mut buf)"),
            &[good(&[0xffffffff], &[0xffffffff])],
        );
        suite(
            &[("buf", ty, 6)],
            &format!("{name}(&mut buf)"),
            &[
                good(
                    &[0, 1, 65535, 0x7fffffff, 0x80000000, 0xffffffff],
                    &[0, 1, 65534, 0x7fff0000, 1, 0x7fffffff],
                ),
                good(
                    &[0xffffffff, 0, 0x80000000, 0x7fffffff, 1, 0],
                    &[
                        0xffffffff, 1, 0x80000000, 0xffffffff, 0x80000002, 0xffffffff,
                    ],
                ),
            ],
        );
    }
    for len in [1, 2, 5, 6] {
        let cases = [0u32, 1, 0x80000000, u32::MAX]
            .into_iter()
            .map(|key| {
                let input = [0, 1, 65535, 0x7fffffff, 0x80000000, u32::MAX][..len].to_vec();
                let mut output = input.clone();
                for _ in 0..4 {
                    for i in 1..len {
                        let left = output[i - 1];
                        let right = output[i];
                        output[i - 1] = right ^ left.wrapping_add(key).rotate_left(7);
                        output[i] = left;
                    }
                }
                let words = |buf: Vec<u32>| {
                    std::iter::once(key)
                        .chain(buf)
                        .map(u64::from)
                        .collect::<Vec<_>>()
                };
                good(&words(input), &words(output))
            })
            .collect::<Vec<_>>();
        suite(
            &[("key", "u32", 0), ("buf", "u32", len)],
            "feistel_whiten(&mut buf, &key)",
            &cases,
        );
    }
}

#[test]
fn stdlib_codec_showcase_and_multimodule_bindgen() {
    let help = recant(&["--help"]);
    assert_eq!(help.code, Exit::Ok, "{help:?}");
    assert!(help.out.contains("File-relative, std/, and recant.toml"));
    assert!(help.out.contains("Recursion and I/O horizons are refused."));
    assert!(!help.out.contains("Imports and recursion are refused."));
    let path = crate::support::examples_dir().join("../ed2027/codec_showcase.rc");
    let result = recant(&["test", path.to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(result.out.contains("3/3 vectors passed"), "{result:?}");
    let helper = Temp::with(
        "codec-helper.rc",
        "edition \"2027\"\n#[budget(erased_bits <= 0)]\nfn mix(word: &mut u32) { word rotl= 5; word += 7 }\n",
    );
    let source = format!(
        "edition \"2027\"\nimport \"std/codec.rc\" as codec\nimport \"std/hash.rc\" as hash\nimport \"{}\" as helper\nvalue: u32\nencoded: u32\ncrc: u32\n#[budget(erased_bits <= 0)]\nfn main() {{\n cant codec::zigzag_encode_u32(&value, &mut encoded)\n cant hash::crc32_byte(&mut crc, &encoded)\n cant helper::mix(&mut crc)\n}}\n// run: [1, 0, 4294967295, 0] -> [1, 2, 2121149407, 0] with fuel 65536 with budget 65536\n",
        helper.path().file_name().unwrap().to_str().unwrap()
    );
    let file = Temp::with("codec-multimodule.rc", &source);
    let checked = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(checked.code, Exit::Ok, "{checked:?}");
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for lang in ["c", "rust"] {
        let binding = recant(&[
            "bindgen",
            file.path().to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "kernel",
        ]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        let body = if lang == "c" {
            "KernelState s={0}; s.value=1; s.crc=UINT32_MAX; KernelState before=s; assert(kernel_forward(&s)==0); assert(s.value==1 && s.encoded==2 && s.crc==UINT32_C(2121149407)); assert(kernel_backward(&s)==0); assert(memcmp(&s,&before,sizeof(s))==0);"
        } else {
            "let mut s=KernelState::default(); s.value=1; s.crc=u32::MAX; let before=s.clone(); assert_eq!(kernel_forward(&mut s),Ok(())); assert_eq!((s.value,s.encoded,s.crc),(1,2,2121149407)); assert_eq!(kernel_backward(&mut s),Ok(())); assert_eq!(s,before);"
        };
        let text = if lang == "c" {
            format!("#include <string.h>\n{}", binding.out)
        } else {
            binding.out
        };
        compile(lang, &text, body);
    }
}

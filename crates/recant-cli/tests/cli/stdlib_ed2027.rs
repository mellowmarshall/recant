use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

fn consumer(module: &str, declarations: &str, body: &str) -> String {
    format!(
        "edition \"2027\"\nimport \"std/{module}.rc\" as lib\n{declarations}\n#[budget(erased_bits <= 0)]\nfn main() {{ {body} }}\n"
    )
}

type Vector = (Vec<u32>, Vec<u32>, Vec<u32>, Vec<u32>);

fn vectors(source: &str, cases: &[Vector]) {
    let file = Temp::with("stdlib.rc", source);
    let program = recant_syntax::parse_file_checked(file.path(), source)
        .unwrap_or_else(|ds| panic!("{source}\n{ds:?}"));
    let mut text = source.to_owned();
    for (before, after, memory, end_memory) in cases {
        let mut before = before.clone();
        let mut after = after.clone();
        assert!(before.len() <= program.vars.len());
        assert_eq!(before.len(), after.len());
        before.resize(program.vars.len(), 0);
        after.resize(program.vars.len(), 0);
        text += &format!(
            "// run: {before:?} m {memory:?} -> {after:?} m {end_memory:?} with fuel 4096 with budget 4096\n"
        );
    }
    std::fs::write(file.path(), text).unwrap();
    let checked = recant(&["check", file.path().to_str().unwrap()]);
    assert_eq!(checked.code, Exit::Ok, "{checked:?}");
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{source}\n{result:?}");
}

#[test]
fn stdlib_ed2027_bits_match_word_references() {
    let words = [
        0u32,
        1,
        2,
        3,
        0x8000_0000,
        u32::MAX,
        0x1234_5678,
        0xaaaa_aaaa,
    ];
    for (body, reference) in [
        (
            "cant lib::gray_encode(&mut x)",
            (|x: u32| x ^ (x >> 1)) as fn(u32) -> u32,
        ),
        ("recant lib::gray_encode(&mut x)", |mut x: u32| {
            for shift in [1, 2, 4, 8, 16] {
                x ^= x >> shift;
            }
            x
        }),
        ("cant lib::bitrev32(&mut x)", u32::reverse_bits),
    ] {
        let cases: Vec<_> = words
            .iter()
            .map(|&x| (vec![x], vec![reference(x)], vec![], vec![]))
            .collect();
        vectors(&consumer("bits", "x: u32", body), &cases);
    }
    let cases: Vec<_> = words
        .iter()
        .map(|&x| {
            (
                vec![x, u32::MAX, 0xaaaa_aaaa],
                vec![
                    x,
                    u32::MAX.wrapping_add(x.count_ones()),
                    0xaaaa_aaaa ^ (x.count_ones() & 1),
                ],
                vec![],
                vec![],
            )
        })
        .collect();
    vectors(
        &consumer(
            "bits",
            "x: u32\ncount: u32\nparity: u32",
            "cant lib::popcount_acc(&x, &mut count); cant lib::parity_acc(&x, &mut parity)",
        ),
        &cases,
    );
    let cases: Vec<_> = words
        .iter()
        .map(|&a| {
            let b = 0x8765_4321;
            let mixed = a.wrapping_add(b).rotate_left(7);
            (vec![a, b], vec![mixed, b ^ mixed], vec![], vec![])
        })
        .collect();
    vectors(
        &consumer(
            "bits",
            "a: u32\nb: u32",
            "cant lib::rot_mix(&mut a, &mut b)",
        ),
        &cases,
    );
    for n in [1, 2, 8] {
        let input = words[..n].to_vec();
        let mut acc = 0;
        let expected = input
            .iter()
            .map(|x| {
                acc ^= x;
                acc
            })
            .collect();
        vectors(
            &consumer(
                "bits",
                &format!("buf: [u32; {n}]"),
                "cant lib::prefix_xor(&mut buf)",
            ),
            &[(vec![], vec![], input, expected)],
        );
    }
}

#[test]
fn stdlib_ed2027_vectors_match_signed_geometry() {
    for dimensions in [2, 3] {
        let d: Vec<u32> = [3i32, -4, 7][..dimensions]
            .iter()
            .map(|x| *x as u32)
            .collect();
        let input: Vec<u32> = [1i32, -2, i32::MAX, 5, -9, i32::MIN][..dimensions * 2]
            .iter()
            .map(|x| *x as u32)
            .collect();
        let expected: Vec<u32> = input
            .iter()
            .enumerate()
            .map(|(i, x)| x.wrapping_add(d[i / 2]))
            .collect();
        let dot = (0..dimensions).fold(11u32, |sum, k| {
            sum.wrapping_add(expected[k * 2 + 1].wrapping_mul(d[k]))
        });
        let mut before = d.clone();
        before.push(11);
        let mut after = d.clone();
        after.push(dot);
        vectors(
            &consumer(
                "vec",
                &format!("pts: [lib::Vec{dimensions}; 2]\nd: lib::Vec{dimensions}\nout: i32"),
                &format!(
                    "cant lib::translate_all{dimensions}(&mut pts, &d); cant pts[1].dot_acc(&d, &mut out)"
                ),
            ),
            &[(before, after, input, expected)],
        );
        let mut before = d.clone();
        before.extend(vec![13; dimensions]);
        let scaled: Vec<_> = d
            .iter()
            .map(|x| 13u32.wrapping_add(x.wrapping_mul(3)))
            .collect();
        let mut after = d.clone();
        after.swap(0, 1);
        for (value, scale) in after.iter_mut().zip(&scaled) {
            *value = value.wrapping_sub(*scale);
        }
        after.extend(scaled);
        vectors(
            &consumer(
                "vec",
                &format!("p: lib::Vec{dimensions}\nout: lib::Vec{dimensions}"),
                "cant p.scale_acc::<3>(&mut out); cant p.swap_xy(); cant p.sub(&out)",
            ),
            &[(before, after, vec![], vec![])],
        );
    }
}

#[test]
fn stdlib_ed2027_fixed_matches_signed_arithmetic_and_pid() {
    let cases: Vec<_> = [i32::MIN, -65537, -3, -1, 0, 1, 65536, i32::MAX]
        .into_iter()
        .map(|x| {
            let before = vec![x as u32, (-65536i32) as u32, 65536, 7, 9, 11];
            let after = vec![
                x as u32,
                (-65536i32) as u32,
                65536,
                7u32.wrapping_add(x.wrapping_abs() as u32),
                9u32.wrapping_add(x.clamp(-65536, 65536) as u32),
                11u32.wrapping_add((x >> 1) as u32),
            ];
            (before, after, vec![], vec![])
        })
        .collect();
    vectors(
        &consumer(
            "fixed",
            "q: lib::Q16\nlo: i32\nhi: i32\nabs: i32\nclamped: i32\nhalf: i32",
            "cant q.abs_acc(&mut abs); cant q.clamp_acc(&lo, &hi, &mut clamped); cant q.half_acc(&mut half)",
        ),
        &cases,
    );
    let cases: Vec<_> = [
        (3i32, 5i32, -7i32, 11i32),
        (i32::MAX, i32::MIN, 1, -1),
        (-1, -5, -3, 0),
    ]
    .into_iter()
    .map(|(prev, integ, err, out)| {
        let next_i = integ.wrapping_add(err);
        let next_out = out
            .wrapping_add(err.wrapping_shl(1))
            .wrapping_add(next_i.wrapping_shl(2))
            .wrapping_add(err.wrapping_sub(prev).wrapping_shl(3));
        (
            vec![prev as u32, integ as u32, err as u32, out as u32],
            vec![err as u32, next_i as u32, prev as u32, next_out as u32],
            vec![],
            vec![],
        )
    })
    .collect();
    vectors(
        &consumer(
            "fixed",
            "p: lib::PidState\nerr: i32\nout: i32",
            "cant p.step::<1, 2, 3>(&mut err, &mut out)",
        ),
        &cases,
    );
    for (method, expected) in [
        ("add", u32::MAX.wrapping_add(3)),
        ("sub", u32::MAX.wrapping_sub(3)),
    ] {
        vectors(
            &consumer(
                "fixed",
                "a: lib::Q16\nb: lib::Q16",
                &format!("cant a.{method}(&b)"),
            ),
            &[(vec![u32::MAX, 3], vec![expected, 3], vec![], vec![])],
        );
    }
}

fn chacha(mut x: [u32; 4]) -> [u32; 4] {
    for (dr, br) in [(16, 12), (8, 7)] {
        x[0] = x[0].wrapping_add(x[1]);
        x[3] = (x[3] ^ x[0]).rotate_left(dr);
        x[2] = x[2].wrapping_add(x[3]);
        x[1] = (x[1] ^ x[2]).rotate_left(br);
    }
    x
}

fn halfsip(mut x: [u32; 4]) -> [u32; 4] {
    x[0] = x[0].wrapping_add(x[1]);
    x[1] = x[1].rotate_left(5) ^ x[0];
    x[0] = x[0].rotate_left(16);
    x[2] = x[2].wrapping_add(x[3]);
    x[3] = x[3].rotate_left(8) ^ x[2];
    x[0] = x[0].wrapping_add(x[3]);
    x[3] = x[3].rotate_left(7) ^ x[0];
    x[2] = x[2].wrapping_add(x[1]);
    x[1] = x[1].rotate_left(13) ^ x[2];
    x[2] = x[2].rotate_left(16);
    x
}

#[test]
fn stdlib_ed2027_crypto_matches_rfc_and_rust_rounds() {
    let rfc = [0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];
    assert_eq!(
        chacha(rfc),
        [0xea2a_92f4, 0xcb1c_f8ce, 0x4581_472e, 0x5881_c4bb]
    );
    let inputs = [[0; 4], [u32::MAX; 4], rfc, [1, 2, 3, 4]];
    for (ty, method, reference) in [
        (
            "ChaChaQuad",
            "quarter_round",
            chacha as fn([u32; 4]) -> [u32; 4],
        ),
        ("SipState", "sip_round", halfsip),
    ] {
        let cases: Vec<_> = inputs
            .iter()
            .map(|x| (x.to_vec(), reference(*x).to_vec(), vec![], vec![]))
            .collect();
        vectors(
            &consumer(
                "crypto",
                &format!("s: lib::{ty}"),
                &format!("cant s.{method}()"),
            ),
            &cases,
        );
    }
    for n in [1, 2, 4] {
        let keys = [0u32, u32::MAX, 0x1234_5678, 42][..n].to_vec();
        let (mut left, mut right) = (0x1234_5678u32, 0x8765_4321u32);
        for key in &keys {
            (left, right) = (right, left ^ right.wrapping_add(*key).rotate_left(7));
        }
        vectors(
            &consumer(
                "crypto",
                &format!("s: lib::FeistelBlock\nsecret keys: [u32; {n}]"),
                "cant s.rounds(&keys)",
            ),
            &[(
                vec![0x1234_5678, 0x8765_4321],
                vec![left, right],
                keys.clone(),
                keys,
            )],
        );
    }
}

#[test]
fn stdlib_ed2027_ring_wraps_and_checksums_match_references() {
    for n in [1, 4, 5] {
        for head in 0..n {
            let input: Vec<u32> = (0..n).map(|i| i * 7).collect();
            let mut expected = input.clone();
            expected[head as usize] ^= 42;
            vectors(
                &consumer(
                    "ring",
                    &format!("r: lib::Ring<{n}>\nval: u32\nout: u32"),
                    "cant r.write_xor(&val); cant r.peek_acc(&mut out); cant r.advance()",
                ),
                &[(
                    vec![head, 42, 7],
                    vec![(head + 1) % n, 42, 7 ^ expected[head as usize]],
                    input,
                    expected,
                )],
            );
        }
    }
    for (a, b, data) in [
        (
            1u32,
            0u32,
            b"Wikipedia".iter().map(|x| *x as u32).collect::<Vec<_>>(),
        ),
        (65520, 65520, vec![255; 8]),
        (0, 0, vec![0]),
    ] {
        let (mut next_a, mut next_b) = (a, b);
        let mut checksum = 0x1234_5678;
        for byte in &data {
            next_a = (next_a + byte) % 65521;
            next_b = (next_b + next_a) % 65521;
            checksum ^= byte;
        }
        if a == 1 {
            assert_eq!((next_b << 16) | next_a, 0x11e6_0398);
        }
        vectors(
            &consumer(
                "ring",
                &format!(
                    "a: lib::Adler32\nx: lib::XorChecksum\ndata: [u32; {}]",
                    data.len()
                ),
                "cant a.feed_block(&data); cant x.feed_block(&data)",
            ),
            &[(
                vec![a, b, 0x1234_5678],
                vec![next_a, next_b, checksum],
                data.clone(),
                data,
            )],
        );
    }
}

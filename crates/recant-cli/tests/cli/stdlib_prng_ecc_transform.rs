//! `std/prng.rc`, `std/ecc.rc` and `std/transform.rc` (#1365): checks,
//! formatting, documentation, generated harnesses on MIR and PISA-T with
//! `--opt` in both directions, and executed Python and Node bindings.

use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;

const MODULES: [&str; 3] = ["prng", "ecc", "transform"];

fn xs32(mut x: u32) -> u32 {
    x ^= x << 13;
    x ^= x >> 17;
    x ^ (x << 5)
}

fn xs64(mut x: u64) -> u64 {
    x ^= x << 13;
    x ^= x >> 7;
    x ^ (x << 17)
}

fn weyl(lo: u32, hi: u32, key: u32) -> (u32, u32) {
    let lo = lo.wrapping_add(0x9E37_79B9);
    let hi = hi ^ lo.wrapping_add(key).rotate_left(7);
    (lo, hi.wrapping_add(lo ^ (lo >> 16)))
}

fn mix(mut a: u32, mut b: u32) -> (u32, u32) {
    a = a.wrapping_add(b);
    b = b.rotate_left(13) ^ a;
    a = a.rotate_left(16).wrapping_add(b);
    b = b.rotate_left(17) ^ a;
    (a, b)
}

/// Hamming(7,4) from the textbook rule: positions 1..=7, parity bits at the
/// powers of two cover every position with that bit set.
fn hamming(data: u32) -> u32 {
    let mut word = [0u32; 8];
    for (k, pos) in [3, 5, 6, 7].into_iter().enumerate() {
        word[pos] = (data >> k) & 1;
    }
    for p in [1, 2, 4] {
        word[p] = (1..8)
            .filter(|q| q & p != 0 && *q != p)
            .fold(0, |acc, q| acc ^ word[q]);
    }
    (1..8).fold(0, |acc, pos| acc | (word[pos] << (pos - 1)))
}

fn syndrome(code: u32) -> u32 {
    (1..8)
        .filter(|pos| (code >> (pos - 1)) & 1 == 1)
        .fold(0, |acc, pos| acc ^ pos)
}

fn secded(data: u32) -> u32 {
    let h = hamming(data);
    h | ((h.count_ones() & 1) << 7)
}

/// The corrected word, error position and status of a received SECDED word.
fn correct(code: u32) -> (u32, u32, u32) {
    let syn = syndrome(code & 127);
    match ((code & 255).count_ones() & 1, syn) {
        (0, 0) => (code, 0, 0),
        (0, _) => (code, 0, 2),
        (_, 0) => (code ^ 128, 8, 1),
        (_, s) => (code ^ (1 << (s - 1)), s, 1),
    }
}

fn morton(x: u32, y: u32) -> u32 {
    (0..16).fold(0, |z, i| {
        z | (((x >> i) & 1) << (2 * i)) | (((y >> i) & 1) << (2 * i + 1))
    })
}

fn haar(even: i32, odd: i32) -> (i32, i32) {
    let high = odd.wrapping_sub(even);
    (even.wrapping_add(high.div_euclid(2)), high)
}

fn shuffle(arr: &mut [u32], key: u32) {
    for i in 1..arr.len() {
        arr[i] ^= arr[i - 1].wrapping_add(key).rotate_left(7);
        arr[i - 1] = arr[i - 1].wrapping_add((arr[i] ^ key).rotate_left(13));
    }
}

/// A harness program over flat words: scalar words (a `u64` is low then high
/// word) followed by array elements, in declaration order.
struct Harness {
    file: Temp,
    vectors: usize,
}

fn harness(
    module: &str,
    fields: &[(&str, &str, usize)],
    body: &str,
    cases: &[(Vec<u32>, Vec<u32>)],
) -> Harness {
    let mut source = format!("edition \"2027\"\nimport \"std/{module}.rc\" as lib\n");
    let mut scalars = 0;
    for &(name, ty, len) in fields {
        if len == 0 {
            source += &format!("{name}: {ty}\n");
            scalars += if ty == "u64" { 2 } else { 1 };
        } else {
            source += &format!("{name}: [{ty}; {len}]\n");
        }
    }
    source += &format!("#[budget(erased_bits <= 0)]\nfn main() {{\n{body}\n}}\n");
    let file = Temp::with(&format!("std-{module}.rc"), &source);
    let parsed = recant_syntax::contracts::parse_file(file.path(), &source)
        .unwrap_or_else(|d| panic!("{source}\n{d:?}"));
    let vars = parsed.program.vars.len();
    let state = |v: &[u32]| {
        let mut all = v[..scalars].to_vec();
        all.resize(vars, 0);
        all.extend_from_slice(&v[scalars..]);
        format!("{all:?}")
    };
    for (before, after) in cases {
        assert_eq!(before.len(), after.len());
        source += &format!(
            "// run: {} -> {} with fuel 1000000 with budget 1000000\n",
            state(before),
            state(after)
        );
    }
    std::fs::write(file.path(), &source).unwrap();
    Harness {
        file,
        vectors: cases.len(),
    }
}

fn split(x: u64) -> [u32; 2] {
    [x as u32, (x >> 32) as u32]
}

fn prng_harnesses() -> Vec<Harness> {
    let fields = [
        ("s", "u32", 0),
        ("w", "u64", 0),
        ("lo", "u32", 0),
        ("hi", "u32", 0),
        ("key", "u32", 0),
        ("a", "u32", 0),
        ("b", "u32", 0),
        ("o", "u32", 5),
    ];
    let mut forward = Vec::new();
    let mut backward = Vec::new();
    for (seed, wide, lo, hi, key, a, b) in [
        (1, 88_172_645_463_325_252, 0, 0, 0, 0, 0),
        (2_463_534_242, u64::MAX, 7, 0xFFFF_FFFF, 0x1234_5678, 1, 2),
        (
            0x8000_0000,
            1,
            0x61C8_8647,
            5,
            0xDEAD_BEEF,
            0xFFFF_FFFF,
            0x8000_0000,
        ),
    ] {
        let mut s = seed;
        let mut outs = Vec::new();
        for _ in 0..5 {
            s = xs32(s);
            outs.push(s);
        }
        let w = xs64(wide);
        let (lo2, hi2) = weyl(lo, hi, key);
        let (a2, b2) = mix(a, b);
        let start = [vec![seed], split(wide).to_vec(), vec![lo, hi, key, a, b]].concat();
        let end = [vec![s], split(w).to_vec(), vec![lo2, hi2, key, a2, b2]].concat();
        forward.push((
            [start.clone(), vec![0; 5]].concat(),
            [end.clone(), outs].concat(),
        ));
        let skip_wide = |v: &[u32]| [&v[..1], &v[3..]].concat();
        backward.push((skip_wide(&end), skip_wide(&start)));
    }
    assert_eq!(forward[0].1[0], 2_398_689_233);
    assert_eq!(forward[0].1[1..3], split(8_748_534_153_485_358_512));
    vec![
        harness(
            "prng",
            &fields,
            "  for i in 0..5 {\n    cant lib::xorshift32_step(&mut s)\n    o[i] ^= s\n  }\n  cant lib::xorshift64_step(&mut w)\n  cant lib::weyl_feistel_step(&mut lo, &mut hi, &key)\n  cant lib::mix32(&mut a, &mut b)",
            &forward,
        ),
        harness(
            "prng",
            &[&fields[..1], &fields[2..7]].concat(),
            "  for i in 0..5 {\n    recant lib::xorshift32_step(&mut s)\n  }\n  recant lib::weyl_feistel_step(&mut lo, &mut hi, &key)\n  recant lib::mix32(&mut a, &mut b)",
            &backward,
        ),
    ]
}

fn ecc_harnesses() -> Vec<Harness> {
    let names = [
        "data", "flip", "code7", "syn", "code8", "pos", "status", "x", "y", "z", "dx", "dy",
    ];
    let fields: Vec<_> = names.iter().map(|n| (*n, "u32", 0)).collect();
    let mut flips: Vec<u32> = vec![0];
    flips.extend((0..8).map(|k| 1 << k));
    flips.extend([0b11, 0x81, 0x28, 0xC0, 0x06]);
    let mut forward = Vec::new();
    let mut backward = Vec::new();
    for data in [0xBu32, 0x16] {
        for (i, &flip) in flips.iter().enumerate() {
            let code7 = hamming(data) ^ (flip & 127);
            let noisy = secded(data) ^ flip;
            let (fixed, pos, status) = correct(noisy);
            match flip.count_ones() {
                0 => assert_eq!((fixed, status), (secded(data), 0)),
                1 => assert_eq!(
                    (fixed, pos, status),
                    (secded(data), flip.trailing_zeros() + 1, 1)
                ),
                _ => assert_eq!((fixed, pos, status), (noisy, 0, 2)),
            }
            let (x, y) = [
                (0, 0),
                (0xFFFF, 0),
                (0x5555, 0xAAAA),
                (0x1_2345, 0xFFFF_0F0F),
                (3, 1),
            ][i % 5];
            let z = morton(x & 0xFFFF, y & 0xFFFF);
            forward.push((
                vec![data, flip, 0, 0, 0, 0, 0, x, y, 0, 0, 0],
                vec![
                    data,
                    flip,
                    code7,
                    syndrome(code7 & 127),
                    fixed,
                    pos,
                    status,
                    x,
                    y,
                    z,
                    x & 0xFFFF,
                    y & 0xFFFF,
                ],
            ));
            backward.push((vec![fixed, pos, status], vec![noisy, 0, 0]));
        }
    }
    let body = "  cant lib::hamming74_encode_acc(&data, &mut code7)\n  code7 ^= flip & 127\n  cant lib::hamming74_syndrome_acc(&code7, &mut syn)\n  cant lib::secded84_encode_acc(&data, &mut code8)\n  code8 ^= flip\n  cant lib::secded84_correct(&mut code8, &mut pos, &mut status)\n  cant lib::morton2d_pack_acc(&x, &y, &mut z)\n  cant lib::morton2d_unpack_acc(&z, &mut dx, &mut dy)";
    vec![
        harness("ecc", &fields, body, &forward),
        harness(
            "ecc",
            &[("code8", "u32", 0), ("pos", "u32", 0), ("status", "u32", 0)],
            "  recant lib::secded84_correct(&mut code8, &mut pos, &mut status)",
            &backward,
        ),
    ]
}

fn words(v: &[i32]) -> Vec<u32> {
    v.iter().map(|&x| x as u32).collect()
}

fn transform_harnesses() -> Vec<Harness> {
    let fields = [
        ("key", "u32", 0),
        ("e", "i32", 0),
        ("o", "i32", 0),
        ("d", "u32", 6),
        ("h", "i32", 5),
        ("f", "u32", 5),
    ];
    let mut forward = Vec::new();
    let mut backward = Vec::new();
    for (key, e, o, d, h, f) in [
        (
            0u32,
            5i32,
            8i32,
            [0u32, 1, 65535, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF],
            [5i32, 8, -5, -8, 99],
            [1u32, 2, 3, 4, 5],
        ),
        (
            0x9E37_79B9,
            -7,
            2,
            [10, 7, 7, 0, 3, 3],
            [3, -4, i32::MAX, i32::MIN, -1],
            [0xFFFF_FFFF, 0, 0x8000_0000, 7, 0],
        ),
        (
            7,
            i32::MIN,
            i32::MAX,
            [0; 6],
            [-1, -1, 0, -2147483647, -100],
            [0; 5],
        ),
    ] {
        let (e2, o2) = haar(e, o);
        let mut d2 = d;
        for i in (1..6).rev() {
            d2[i] = d[i].wrapping_sub(d[i - 1]);
        }
        let mut h2 = h;
        for k in 0..2 {
            (h2[2 * k], h2[2 * k + 1]) = haar(h[2 * k], h[2 * k + 1]);
        }
        let mut f2 = f;
        shuffle(&mut f2, key);
        let start = [
            vec![key, e as u32, o as u32],
            d.to_vec(),
            words(&h),
            f.to_vec(),
        ]
        .concat();
        let end = [
            vec![key, e2 as u32, o2 as u32],
            d2.to_vec(),
            words(&h2),
            f2.to_vec(),
        ]
        .concat();
        forward.push((start, end));
        let sums: Vec<u32> = d
            .iter()
            .scan(0u32, |acc, &x| {
                *acc = acc.wrapping_add(x);
                Some(*acc)
            })
            .collect();
        backward.push((d.to_vec(), sums));
    }
    assert_eq!(haar(-5, -8), (-7, -3));
    vec![
        harness(
            "transform",
            &fields,
            "  cant lib::delta_encode(&mut d)\n  cant lib::haar_lift_pair(&mut e, &mut o)\n  cant lib::haar_lift_array(&mut h)\n  cant lib::feistel_shuffle(&mut f, &key)",
            &forward,
        ),
        harness(
            "transform",
            &[("d", "u32", 6)],
            "  recant lib::delta_encode(&mut d)",
            &backward,
        ),
    ]
}

#[test]
fn stdlib_prng_ecc_transform_check_fmt_doc_and_both_engines_with_opt() {
    let scoped = examples_dir().join("scoped");
    let paths: Vec<_> = MODULES
        .iter()
        .map(|m| scoped.join(format!("{m}.rc")))
        .collect();
    let mut fmt = vec!["fmt".to_owned(), "--check".to_owned()];
    fmt.extend(paths.iter().map(|p| p.to_str().unwrap().to_owned()));
    let mut doc = vec!["doc".to_owned(), "--json".to_owned()];
    doc.extend(fmt[2..].iter().cloned());
    for args in [fmt, doc.clone()] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
    let docs = recant(&doc).out;
    for name in [
        "xorshift32_step",
        "xorshift64_step",
        "weyl_feistel_step",
        "mix32",
        "hamming74_encode_acc",
        "hamming74_syndrome_acc",
        "secded84_encode_acc",
        "secded84_correct",
        "morton2d_pack_acc",
        "morton2d_unpack_acc",
        "delta_encode",
        "haar_lift_pair",
        "haar_lift_array",
        "feistel_shuffle",
        "secded84_table_ok",
    ] {
        assert!(
            docs.contains(&format!("\"{name}\"")),
            "{name} missing from docs"
        );
    }
    let harnesses: Vec<_> = [prng_harnesses(), ecc_harnesses(), transform_harnesses()]
        .into_iter()
        .flatten()
        .collect();
    std::thread::scope(|scope| {
        for h in &harnesses {
            scope.spawn(move || {
                let path = h.file.path().to_str().unwrap();
                let result = recant(&["check", path]);
                assert_eq!(result.code, Exit::Ok, "{result:?}");
                let result = recant(&["test", "--opt", "--engine", "both", path]);
                assert_eq!(result.code, Exit::Ok, "{result:?}");
                let n = h.vectors;
                assert!(n > 0);
                assert!(
                    result
                        .out
                        .contains(&format!("{n}/{n} vectors passed (0 failed)")),
                    "{result:?}"
                );
            });
        }
    });
}

#[path = "stdlib_prng_ecc_transform_bindings.rs"]
mod bindings;

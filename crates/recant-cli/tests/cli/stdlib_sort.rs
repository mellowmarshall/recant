#[cfg(feature = "opt-in")]
use crate::bindgen_native::NativeBatch;
use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;

#[cfg(feature = "opt-in")]
#[path = "stdlib_sort_engines.rs"]
mod engines;
#[cfg(feature = "opt-in")]
use engines::{Case, suite};

#[cfg(feature = "opt-in")]
const NET4: [(usize, usize); 5] = [(0, 1), (2, 3), (0, 2), (1, 3), (1, 2)];
#[cfg(feature = "opt-in")]
const NET8: [(usize, usize); 19] = [
    (0, 1),
    (2, 3),
    (4, 5),
    (6, 7),
    (0, 2),
    (1, 3),
    (4, 6),
    (5, 7),
    (1, 2),
    (5, 6),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
    (2, 4),
    (3, 5),
    (1, 2),
    (3, 4),
    (5, 6),
];

#[cfg(feature = "opt-in")]
fn network(values: &[u32], signed: bool, paired: bool, high: u32) -> Case {
    let mut keys = values.to_vec();
    let mut vals: Vec<_> = (0..values.len() as u32).map(|i| 100 + i).collect();
    let mut before = vec![high];
    before.extend(values);
    if paired {
        before.extend(&vals);
    }
    let mut trace = high;
    let net = if values.len() == 4 {
        &NET4[..]
    } else {
        &NET8[..]
    };
    for (bit, &(i, j)) in net.iter().enumerate() {
        let greater = if signed {
            (keys[i] as i32) > (keys[j] as i32)
        } else {
            keys[i] > keys[j]
        };
        if greater {
            keys.swap(i, j);
            vals.swap(i, j);
            trace ^= 1 << bit;
        }
    }
    let mut independently_sorted = values.to_vec();
    if signed {
        independently_sorted.sort_by_key(|&v| v as i32);
    } else {
        independently_sorted.sort();
    }
    assert_eq!(keys, independently_sorted);
    for (&key, &value) in keys.iter().zip(&vals) {
        assert_eq!(key, values[(value - 100) as usize]);
    }
    let mut after = vec![trace];
    after.extend(keys);
    if paired {
        after.extend(vals);
    }
    (before, Some(after))
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_sort4_all_24_permutations_five_engines() {
    let mut cases = Vec::new();
    for a in 0..4 {
        for b in 0..4 {
            for c in 0..4 {
                for d in 0..4 {
                    let mut distinct = vec![a, b, c, d];
                    distinct.sort();
                    distinct.dedup();
                    if distinct.len() == 4 {
                        cases.push(network(&[a, b, c, d], false, false, 0));
                    }
                }
            }
        }
    }
    assert_eq!(cases.len(), 24);
    cases.push(network(
        &[u32::MAX, 0, u32::MAX, 0],
        false,
        false,
        0x8000_0000,
    ));
    let mut batch = NativeBatch::default();
    suite(
        &mut batch,
        &[("trace", "u32", 0), ("arr", "u32", 4)],
        "cant sort::sort4_u32(&mut arr,&mut trace)",
        &cases,
    );
    batch.finish();
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_sort8_zero_one_and_words_five_engines() {
    let mut cases = (0..256)
        .map(|bits| {
            let values: Vec<_> = (0..8).map(|i| (bits >> i) & 1).collect();
            network(&values, false, false, 0)
        })
        .collect::<Vec<_>>();
    assert_eq!(cases.len(), 256);
    for values in [
        [8, 7, 6, 5, 4, 3, 2, 1],
        [0, 1, 2, 3, 4, 5, 6, 7],
        [9, 0, u32::MAX, 3, 3, 17, 1, 9],
        [42; 8],
    ] {
        cases.push(network(&values, false, false, 0));
    }
    cases.push(network(
        &[8, 7, 6, 5, 4, 3, 2, 1],
        false,
        false,
        0x8000_0000,
    ));
    let mut batch = NativeBatch::default();
    suite(
        &mut batch,
        &[("trace", "u32", 0), ("arr", "u32", 8)],
        "cant sort::sort8_u32(&mut arr,&mut trace)",
        &cases,
    );
    batch.finish();
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_sort8_signed_and_pairs_five_engines() {
    let mut batch = NativeBatch::default();
    let signed = [
        [i32::MIN, -1, 0, i32::MAX, -7, 3, -1, 0],
        [i32::MAX, 9, 2, 0, -1, -4, -8, i32::MIN],
        [-3; 8],
    ];
    let cases = signed
        .iter()
        .map(|v| network(&v.map(|x| x as u32), true, false, 0))
        .collect::<Vec<_>>();
    suite(
        &mut batch,
        &[("trace", "u32", 0), ("arr", "i32", 8)],
        "cant sort::sort8_i32(&mut arr,&mut trace)",
        &cases,
    );
    let cases = [
        [9, 1, 4, 1, 9, 0, u32::MAX, 4],
        [8, 7, 6, 5, 4, 3, 2, 1],
        [0, 1, 2, 3, 4, 5, 6, 7],
        [7; 8],
    ]
    .iter()
    .map(|v| network(v, false, true, 0))
    .collect::<Vec<_>>();
    suite(
        &mut batch,
        &[("trace", "u32", 0), ("keys", "u32", 8), ("vals", "u32", 8)],
        "cant sort::sort8_key_val_u32(&mut keys,&mut vals,&mut trace)",
        &cases,
    );
    batch.finish();
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_sort_queries_five_engines() {
    let mut batch = NativeBatch::default();
    for n in [1, 4, 8] {
        let vectors = [
            vec![5; n],
            (0..n as u32).collect(),
            (0..n as u32).rev().collect(),
            (0..n as u32).map(|i| (i * 7 + 3) % 5).collect(),
        ];
        let mut cases = Vec::new();
        for arr in vectors {
            let sorted = u32::from(arr.windows(2).all(|p| p[0] <= p[1]));
            let inv = (0..n)
                .map(|i| (i + 1..n).filter(|&j| arr[i] > arr[j]).count() as u32)
                .sum::<u32>();
            for out in [0, 1] {
                for count in [0, 17, u32::MAX] {
                    let before = [vec![out, count], arr.clone()].concat();
                    let after = [vec![out ^ sorted, count.wrapping_add(inv)], arr.clone()].concat();
                    cases.push((before, Some(after)));
                }
            }
        }
        suite(
            &mut batch,
            &[("out", "bool", 0), ("count", "u32", 0), ("arr", "u32", n)],
            &format!(
                "cant sort::is_sorted_u32::<{n}>(&arr,&mut out)\ncant sort::count_inversions_u32::<{n}>(&arr,&mut count)"
            ),
            &cases,
        );
    }
    batch.finish();
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_sort_median_five_engines() {
    let mut batch = NativeBatch::default();
    let mut cases = Vec::new();
    for arr in [
        [1, 2, 3],
        [1, 3, 2],
        [2, 1, 3],
        [2, 3, 1],
        [3, 1, 2],
        [3, 2, 1],
        [5, 5, 1],
        [5, 1, 5],
        [1, 5, 5],
        [7, 7, 7],
        [0, u32::MAX, 1],
        [u32::MAX, 0, u32::MAX],
    ] {
        let mut sorted = arr;
        sorted.sort();
        for dst in [0, 0xa5a5_a5a5] {
            cases.push((
                vec![dst, arr[0], arr[1], arr[2]],
                Some(vec![dst ^ sorted[1], arr[0], arr[1], arr[2]]),
            ));
        }
    }
    suite(
        &mut batch,
        &[
            ("dst", "u32", 0),
            ("a", "u32", 0),
            ("b", "u32", 0),
            ("c", "u32", 0),
        ],
        "cant sort::median3_acc_u32(&mut dst,&a,&b,&c)",
        &cases,
    );
    batch.finish();
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_sort_comparators_and_assertions_five_engines() {
    let mut batch = NativeBatch::default();
    for ty in ["u32", "i32", "key_val_u32"] {
        let signed = ty == "i32";
        let paired = ty == "key_val_u32";
        let mut fields = vec![
            ("trace", "u32", 0),
            ("bit", "u32", 0),
            ("a", if signed { "i32" } else { "u32" }, 0),
            ("b", if signed { "i32" } else { "u32" }, 0),
        ];
        if paired {
            fields.extend([("va", "u32", 0), ("vb", "u32", 0)]);
        }
        let mut cases = Vec::new();
        for (a, b) in [
            (9, 2),
            (2, 9),
            (3, 3),
            (0x8000_0000, 0x7fff_ffff),
            (u32::MAX, 0),
        ] {
            for bit in [0, 7, 31, 32, 33, u32::MAX] {
                for trace in [0, 0x55aa_55aa] {
                    let mut before = vec![trace, bit, a, b];
                    if paired {
                        before.extend([101, 202]);
                    }
                    let after = if bit >= 32 {
                        None
                    } else {
                        let mut after = before.clone();
                        if if signed {
                            (a as i32) > (b as i32)
                        } else {
                            a > b
                        } {
                            after[0] ^= 1 << bit;
                        }
                        if (after[0] >> bit) & 1 == 1 {
                            after.swap(2, 3);
                            if paired {
                                after.swap(4, 5);
                            }
                        }
                        Some(after)
                    };
                    cases.push((before, after));
                }
            }
        }
        let args = if paired {
            "&mut a,&mut b,&mut va,&mut vb,&mut trace,bit"
        } else {
            "&mut a,&mut b,&mut trace,bit"
        };
        suite(
            &mut batch,
            &fields,
            &format!("cant sort::cswap_{ty}({args})"),
            &cases,
        );
    }
    batch.finish();
}

#[test]
fn stdlib_sort_doc_lint_fmt_showcase_and_unqualified_import() {
    let path = examples_dir().join("../ed2027/sort_showcase.rc");
    let result = recant(&["test", path.to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let file = Temp::with(
        "sort-unqualified.rc",
        "edition \"2027\"\nimport \"std/sort.rc\"\na: u32\nb: u32\ntrace: u32\nbit: u32\nfn main() { assert NET4[4].0 == 1 && NET8[18].1 == 6; cant cswap_u32(&mut a,&mut b,&mut trace,bit) }\n// run: [9,2,0,0] -> [2,9,1,0]\n",
    );
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

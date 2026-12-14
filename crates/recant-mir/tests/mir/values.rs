//! A value list kept as runs (#2121) reads as the plain list it stands for.

use recant_mir::ir::{Value, Values};

fn lists(seed: u64, count: usize) -> Vec<Vec<Value>> {
    let mut x = seed;
    let mut next = move |m: u64| {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (x >> 33) % m
    };
    (0..count)
        .map(|_| {
            let mut out = Vec::new();
            let mut v = match next(4) {
                0 => u32::MAX - next(40) as u32,
                _ => next(1000) as u32,
            };
            for _ in 0..next(60) {
                out.push(Value(v));
                v = match next(5) {
                    0 => next(1 << 32) as u32,
                    1 => v.wrapping_sub(next(4) as u32),
                    _ => v.wrapping_add(1),
                };
            }
            out
        })
        .collect()
}

#[test]
fn a_run_list_reads_as_the_plain_list() {
    for (k, plain) in lists(0x2121, 3000).into_iter().enumerate() {
        let vs = Values::from(plain.as_slice());
        assert_eq!(vs.len(), plain.len(), "{k}");
        assert_eq!(vs.is_empty(), plain.is_empty(), "{k}");
        assert_eq!(vs.first(), plain.first().copied(), "{k}");
        assert_eq!(vs.to_vec(), plain, "{k}");
        assert_eq!(format!("{vs:?}"), format!("{plain:?}"), "{k}");
        assert!(vs == *plain, "{k}");
        assert!(vs.iter().rev().eq(plain.iter().rev().copied()), "{k}");
        for i in 0..=plain.len() {
            assert_eq!(vs.get(i), plain.get(i).copied(), "{k} {i}");
            let mut it = vs.iter();
            let front: Vec<Value> = it.by_ref().take(i).collect();
            assert_eq!(front, plain[..i], "{k} {i}");
            assert_eq!(it.len(), plain.len() - i, "{k} {i}");
            assert!(it.rev().eq(plain[i..].iter().rev().copied()), "{k} {i}");
        }
        for v in plain
            .iter()
            .copied()
            .chain([Value(0), Value(u32::MAX), Value(7)])
        {
            let want = plain.iter().position(|w| *w == v);
            assert_eq!(vs.position(v), want, "{k} {v:?}");
            assert_eq!(vs.contains(&v), want.is_some(), "{k} {v:?}");
        }
        let every: Vec<usize> = (0..plain.len()).collect();
        for step in 1..4 {
            let at: Vec<usize> = every.iter().copied().step_by(step).collect();
            let want: Vec<Value> = at.iter().map(|&i| plain[i]).collect();
            assert!(vs.pick(at.iter().copied()).eq(want), "{k} {step}");
            let back: Vec<Value> = at.iter().rev().map(|&i| plain[i]).collect();
            assert!(vs.pick(at.iter().rev().copied()).eq(back), "{k} {step}");
        }
        let total: usize = vs.spans().map(|(_, n)| n).sum();
        assert_eq!(total, plain.len(), "{k}");
        assert!(
            vs.spans()
                .zip(vs.spans().skip(1))
                .all(|((a, n), (b, _))| { u64::from(a.0) + n as u64 != u64::from(b.0) }),
            "{k}: the runs are maximal"
        );
        let mut pushed = Values::new();
        plain.iter().for_each(|v| pushed.push(*v));
        assert_eq!(pushed, vs, "{k}");
        let mut renamed = vs.clone();
        renamed.rename(|v| Value(v.0 ^ 1));
        assert_eq!(
            renamed.to_vec(),
            plain.iter().map(|v| Value(v.0 ^ 1)).collect::<Vec<_>>(),
            "{k}"
        );
        let mut edited = vs.clone();
        edited.edit(|l| l.reverse());
        assert!(edited.iter().eq(plain.iter().rev().copied()), "{k}");
    }
}

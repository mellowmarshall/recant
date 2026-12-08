use super::types::{Shrink, Types};

pub(super) fn shrink(
    mut input: Vec<u32>,
    types: &Types,
    fails: impl Fn(&[u32]) -> bool,
) -> Vec<u32> {
    loop {
        let mut changed = false;
        for i in 0..input.len() {
            let how = types.shrink(i);
            if !matches!(how, Shrink::Skip) {
                changed |= toward_zero(&mut input, i, how, &fails);
            }
        }
        if !changed {
            return input;
        }
    }
}

fn read(input: &[u32], i: usize, how: Shrink) -> (u128, bool) {
    match how {
        Shrink::Signed => {
            let v = input[i] as i32;
            (v.unsigned_abs().into(), v < 0)
        }
        Shrink::Wide { hi, signed } => {
            let v = u64::from(input[i]) | (u64::from(input[hi]) << 32);
            match signed && (v as i64) < 0 {
                true => ((v as i64).unsigned_abs().into(), true),
                false => (v.into(), false),
            }
        }
        Shrink::Skip | Shrink::Unsigned => (input[i].into(), false),
    }
}

fn write(input: &mut [u32], i: usize, how: Shrink, magnitude: u128, negative: bool) {
    let v = match negative {
        true => (magnitude as i128).wrapping_neg() as u64,
        false => magnitude as u64,
    };
    input[i] = v as u32;
    if let Shrink::Wide { hi, .. } = how {
        input[hi] = (v >> 32) as u32;
    }
}

fn toward_zero(input: &mut [u32], i: usize, how: Shrink, fails: &impl Fn(&[u32]) -> bool) -> bool {
    let (original, negative) = read(input, i, how);
    if original == 0 {
        return false;
    }
    let mut current = original;
    let accept = |input: &mut [u32], candidate: u128, current: u128| {
        write(input, i, how, candidate, negative);
        let kept = fails(input);
        if !kept {
            write(input, i, how, current, negative);
        }
        kept
    };
    for candidate in [0, 1] {
        if candidate < current && accept(input, candidate, current) {
            current = candidate;
        }
    }
    let mut low = 1;
    while low + 1 < current {
        let candidate = low + (current - low) / 2;
        if accept(input, candidate, current) {
            current = candidate;
        } else {
            low = candidate;
        }
    }
    current < original
}

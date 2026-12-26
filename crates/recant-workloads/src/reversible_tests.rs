use crate::fixed::{Q16, Q32};
use crate::swar::{I16x8, I32x4};

macro_rules! check_fixed {
    ($name:ident, $q:ident, $raw:ty, $frac:literal) => {
        #[test]
        fn $name() {
            let unit: $raw = 1 << $frac;
            assert_eq!($q::ONE.0, unit);
            let half = unit / 2;
            let edges = [
                <$raw>::MIN,
                -unit,
                -half,
                -3,
                -1,
                0,
                1,
                3,
                half - 1,
                half,
                half + 1,
                unit,
                <$raw>::MAX,
            ];
            let check = |(a, x, gain): ($q, $q, $q)| {
                let clamp = |v: i128| v.clamp(<$raw>::MIN.into(), <$raw>::MAX.into()) as $raw;
                let acc = i128::from(a.0);
                let sample = i128::from(x.0);
                let product = sample * i128::from(gain.0);
                let total = acc + (product + i128::from(half)).div_euclid(i128::from(unit));
                assert_eq!(a.wrapping_add(x).0, (acc + sample) as $raw);
                assert_eq!(a.wrapping_sub(x).0, (acc - sample) as $raw);
                assert_eq!(a.saturating_add(x).0, clamp(acc + sample));
                assert_eq!(a.saturating_sub(x).0, clamp(acc - sample));
                assert_eq!(a.wrapping_mac(x, gain).0, total as $raw);
                assert_eq!(a.saturating_mac(x, gain).0, clamp(total));
                let (right, sum) = a.lift(x, gain);
                assert_eq!((right, sum), (x, $q(total as $raw)));
                assert_eq!(right.unlift(sum, gain), (a, x));
            };
            for a in edges {
                for x in edges {
                    for gain in edges {
                        check(($q(a), $q(x), $q(gain)));
                    }
                }
            }
            $q::vectors(2434).take(4096).for_each(check);
        }
    };
}

check_fixed!(q16_exact_mac_and_lift, Q16, i32, 16);
check_fixed!(q32_exact_mac_and_lift, Q32, i64, 32);

macro_rules! check_packed {
    ($name:ident, $packed:ident, $lane:ty, $n:literal) => {
        #[test]
        fn $name() {
            let check = |(x, y): ($packed, $packed)| {
                let a = x.to_lanes();
                let b = y.to_lanes();
                let (s, d) = x.haar(y);
                let (u, v) = x.residual(y);
                let sum = x.wrapping_add(y).to_lanes();
                let diff = x.wrapping_sub(y).to_lanes();
                for i in 0..$n {
                    let detail = a[i].wrapping_sub(b[i]);
                    let low = b[i].wrapping_add(detail.div_euclid(2));
                    let first = a[i].wrapping_add(b[i].max(0));
                    let second = b[i].wrapping_add(first.max(0));
                    assert_eq!(sum[i], a[i].wrapping_add(b[i]));
                    assert_eq!(diff[i], detail);
                    assert_eq!((s.to_lanes()[i], d.to_lanes()[i]), (low, detail));
                    assert_eq!((u.to_lanes()[i], v.to_lanes()[i]), (first, second));
                }
                assert_eq!(s.inverse_haar(d), (x, y));
                assert_eq!(u.inverse_residual(v), (x, y));
            };
            let edges = [<$lane>::MIN, -3, -1, 0, 1, 3, <$lane>::MAX];
            for a in edges {
                for b in edges {
                    for i in 0..$n {
                        let mut left = [0; $n];
                        let mut right = [0; $n];
                        left[i] = a;
                        right[i] = b;
                        let x = $packed::from_lanes(left);
                        let y = $packed::from_lanes(right);
                        assert_eq!(x.to_lanes(), left);
                        assert_eq!(y.to_lanes(), right);
                        check((x, y));
                    }
                }
            }
            $packed::vectors(2434).take(4096).for_each(check);
        }
    };
}

check_packed!(four_i32_pairs_match_scalar, I32x4, i32, 4);
check_packed!(eight_i16_pairs_match_scalar, I16x8, i16, 8);

#[test]
fn carry_and_borrow_stop_at_each_halfword() {
    let x = I16x8::from_lanes([-1, 2, 0, -4, -1, i16::MAX, 0, i16::MIN]);
    let y = I16x8::from_lanes([1, 0, 1, 0, 1, 1, 1, -1]);
    assert_eq!(
        x.wrapping_add(y).to_lanes(),
        [0, 2, 1, -4, 0, i16::MIN, 1, i16::MAX]
    );
    assert_eq!(
        x.wrapping_sub(y).to_lanes(),
        [-2, 2, -1, -4, -2, 32766, -1, -32767]
    );
}

#[test]
fn seed_zero_pins_word_and_lane_order() {
    let a = 0x3c6ef35f_47502932_d1ccf6e9_aaf95334;
    let b = 0x6252e503_9f2ec686_57fe6c2d_a3d95fa8;
    assert_eq!(I16x8::vectors(0).next(), Some((I16x8(a), I16x8(b))));
    assert_eq!(I32x4::vectors(0).next(), Some((I32x4(a), I32x4(b))));
    assert_eq!(I16x8(a).to_lanes()[0], 0x5334);
    assert_eq!(I32x4(b).to_lanes()[3], 0x6252e503);
    assert_eq!(Q16::vectors(0).next().unwrap().0, Q16(0x3c6ef35f));
    assert_eq!(Q32::vectors(0).next().unwrap().0, Q32(0x3c6ef35f_47502932));
}

#[test]
fn undo_a_haar_residual_and_fixed_gain_pipeline() {
    let gains = [Q16::ONE, Q16(-32_768), Q16(i32::MIN), Q16(98_304)];
    for (even, odd) in I32x4::vectors(8).take(256) {
        let (low, detail) = even.haar(odd);
        let (u, v) = low.residual(detail);
        let mut left = u.to_lanes();
        let mut right = v.to_lanes();
        for (i, &gain) in gains.iter().enumerate() {
            let expected = crate::wavelet::haar_step_int(even.to_lanes()[i], odd.to_lanes()[i]);
            assert_eq!((low.to_lanes()[i], detail.to_lanes()[i]), expected);
            let (a, b) = Q16(left[i]).lift(Q16(right[i]), gain);
            (left[i], right[i]) = (a.0, b.0);
        }
        for (i, &gain) in gains.iter().enumerate().rev() {
            let (a, b) = Q16(left[i]).unlift(Q16(right[i]), gain);
            (left[i], right[i]) = (a.0, b.0);
        }
        let (s, d) = I32x4::from_lanes(left).inverse_residual(I32x4::from_lanes(right));
        assert_eq!(s.inverse_haar(d), (even, odd));
    }
}

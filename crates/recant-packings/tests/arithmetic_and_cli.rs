//! Unit-level coverage for `I256`, `Dyadic`, overflow fail-closed proofs, shear-orbit search, and CLI validation.

use std::path::PathBuf;
use std::process::Command;

use recant_packings::cli::{CliArgs, parse_args};
use recant_packings::constructions::{bilinear, schoolbook};
use recant_packings::dyadic::{Dyadic, I256, format_reduced_fraction};
use recant_packings::fixed::layout;
use recant_packings::linear::{Tap, Tile};
use recant_packings::photonic::{MAX_TRIALS, Receiver, samples};
use recant_packings::proof::prove;
use recant_packings::rank48::{SPARSE, coefficients};
use recant_packings::report::benchmark;
use recant_packings::search::{candidates, descend, score};

fn schoolbook4_with_extra_product(eu: u32, ev: u32, ew: u32, w_sign: i128) -> Tile {
    let n = 4usize;
    let m = n * n;
    let mut u = Vec::with_capacity(65);
    let mut v = Vec::with_capacity(65);
    let mut w = vec![vec![0i128; 65]; m];
    let mut term = 0usize;
    for i in 0..n {
        for j in 0..n {
            for k in 0..n {
                let mut ur = vec![0i128; m];
                ur[i * n + j] = 1;
                u.push(ur);
                let mut vr = vec![0i128; m];
                vr[j * n + k] = 1;
                v.push(vr);
                w[i * n + k][term] = 1;
                term += 1;
            }
        }
    }
    let mut u64_row = vec![0i128; m];
    u64_row[0] = 1i128 << eu;
    u.push(u64_row);
    let mut v64_row = vec![0i128; m];
    v64_row[0] = 1i128 << ev;
    v.push(v64_row);
    w[0][64] = w_sign * (1i128 << ew);
    bilinear(n, &u, &v, &w, [1, 1, 1]).expect("valid 65-product tile")
}

#[test]
fn i256_and_dyadic_arithmetic_cover_wide_signed_and_shift_boundaries() {
    let a = I256::pow2(90);
    let b = I256::from_i128(-1);
    let diff = a.checked_add(b).unwrap();
    assert_eq!(diff.bit_length(), 90);
    assert_eq!(diff.signed_bits(), 91);
    assert_eq!(a.checked_neg().unwrap().signed_bits(), 91);
    assert_eq!(I256::ZERO.signed_bits(), 1);
    assert_eq!(I256::from_i128(-1).signed_bits(), 1);
    assert_eq!(I256::from_i128(-128).signed_bits(), 8);
    assert_eq!(I256::from_i128(127).signed_bits(), 8);
    assert_eq!(I256::from_i128(128).signed_bits(), 9);

    let prod = I256::pow2(70).checked_mul(I256::pow2(70)).unwrap();
    assert_eq!(prod, I256::pow2(140));
    assert_eq!(prod.bit_length(), 141);
    assert_eq!(
        I256::from_i128(-7)
            .checked_mul(I256::from_i128(9))
            .unwrap()
            .to_string(),
        "-63"
    );
    assert_eq!(
        I256::from_i128(-7)
            .checked_mul(I256::from_i128(-9))
            .unwrap()
            .to_string(),
        "63"
    );

    assert!(I256::MAX.checked_add(I256::ONE).is_none());
    assert!(I256::MIN.checked_sub(I256::ONE).is_none());
    assert!(I256::MIN.checked_neg().is_none());
    assert!(I256::MIN.checked_abs().is_none());
    assert!(I256::pow2(128).checked_mul(I256::pow2(127)).is_none());
    assert!(I256::pow2(128).checked_shl(127).is_none());
    assert!(I256::checked_pow2(255).is_none());

    let half = Dyadic::from_i128_pow2(2, 4).unwrap();
    assert_eq!(half.to_string(), "1/2");
    let quarter = Dyadic::from_i128_pow2(-1, 4).unwrap();
    assert_eq!(half.checked_add(quarter).unwrap().to_string(), "1/4");
    assert_eq!(half.checked_sub(half).unwrap(), Dyadic::ZERO);
    assert_eq!(half.checked_mul(quarter).unwrap().to_string(), "-1/8");
    assert!(Dyadic::from_i128_pow2(1, 3).is_err());

    let huge = Dyadic::new(I256::pow2(254), 0);
    assert!(huge.checked_add(huge).is_err());
    assert!(
        huge.checked_mul(Dyadic::new(I256::from_i128(2), 0))
            .is_err()
    );

    assert_eq!(format_reduced_fraction(1427, 8), "1427/8");
    assert_eq!(format_reduced_fraction(-12, -4), "3");
    assert_eq!(format_reduced_fraction(12, -8), "-3/2");
}

#[test]
fn exact_proof_fails_closed_on_i256_and_i128_overflow() {
    // 4x4 schoolbook + 65th product at 2^84 fits in I256 and produces exact residual 2^252.
    let tile_84 = schoolbook4_with_extra_product(84, 84, 84, 1);
    let (checked_84, res_84) = prove(&tile_84).expect("2^252 residual fits in I256");
    assert_eq!(checked_84, 4096);
    assert_eq!(res_84, Dyadic::new(I256::pow2(252), 0));

    // Boundary 2^254 fits in I256 (max signed power of two).
    let tile_254 = schoolbook4_with_extra_product(85, 85, 84, 1);
    let (checked_254, res_254) = prove(&tile_254).expect("2^254 residual fits in I256");
    assert_eq!(checked_254, 4096);
    assert_eq!(res_254, Dyadic::new(I256::pow2(254), 0));

    // 2^85 * 2^85 * 2^85 = 2^255 and 2^86^3 = 2^258 must fail closed (never wrap to 0).
    let tile_85 = schoolbook4_with_extra_product(85, 85, 85, 1);
    assert!(prove(&tile_85).is_err(), "2^255 product must fail closed");

    let tile_86 = schoolbook4_with_extra_product(86, 86, 86, 1);
    assert!(prove(&tile_86).is_err(), "2^258 product must fail closed");

    // Negative -2^255 = I256::MIN must also fail closed on residual magnitude.
    let tile_min = schoolbook4_with_extra_product(85, 85, 85, -1);
    assert!(prove(&tile_min).is_err(), "-2^255 product must fail closed");

    // Nested i128 linear tap expansion overflowing 1 + 2^128 must fail closed in debug & release.
    let mut tile_mul_wrap = schoolbook(4);
    let hi = tile_mul_wrap
        .u
        .combine(Tap::new(0, 1i128 << 64), Tap::new(0, 0));
    let wrapped = tile_mul_wrap.u.combine(hi.times(1i128 << 64), Tap::unit(0));
    tile_mul_wrap.u.outputs[0] = wrapped;
    assert!(
        tile_mul_wrap.u.checked_expanded().is_err(),
        "1 + 2^128 tap mul must fail closed"
    );
    assert!(
        prove(&tile_mul_wrap).is_err(),
        "prove must reject 1 + 2^128 linear expansion overflow"
    );

    // Nested i128 linear tap addition overflowing 2^126 + 2^126 = 2^127 must fail closed.
    let mut tile_add_ovf = schoolbook(4);
    let mid = tile_add_ovf
        .u
        .combine(Tap::new(0, 1i128 << 63), Tap::new(0, 0));
    let ovf = tile_add_ovf
        .u
        .combine(mid.times(1i128 << 63), mid.times(1i128 << 63));
    tile_add_ovf.u.outputs[0] = ovf;
    assert!(tile_add_ovf.u.checked_expanded().is_err());
    assert!(prove(&tile_add_ovf).is_err());
}

#[test]
fn layout_at_64_bits_handles_143_bit_accumulators_without_overflow() {
    let tiles = candidates(8).expect("8x8 candidates");
    let (_, short_wino) = tiles
        .iter()
        .find(|(name, _)| name == "short x Winograd")
        .expect("short x Winograd");
    let w64 = layout(short_wino, 64, None);
    assert_eq!((w64.left, w64.right, w64.accumulator), (71, 71, 143));

    let sb8 = schoolbook(8);
    let sb64 = layout(&sb8, 64, None);
    assert_eq!((sb64.left, sb64.right, sb64.accumulator), (64, 64, 131));
}

#[test]
fn shear_descent_strictly_improves_sparse_rank48_and_is_idempotent() {
    let sparse = coefficients(SPARSE);
    let descended = descend(sparse);
    assert!(score(&descended) < score(&sparse));
    assert_eq!(descend(descended), descended);
}

#[test]
fn cli_arg_parser_validates_all_flags_and_rejects_bad_inputs() {
    assert_eq!(parse_args::<[&str; 0], _>([]).unwrap(), CliArgs::default());
    let parsed = parse_args([
        "--size=8",
        "--trials",
        "16",
        "--seed=42",
        "--csv",
        "out.csv",
    ])
    .unwrap();
    assert_eq!(parsed.sizes, vec![8]);
    assert_eq!(parsed.trials, 16);
    assert_eq!(parsed.seed, 42);
    assert_eq!(parsed.csv, Some(PathBuf::from("out.csv")));
    assert!(!parsed.help);

    assert!(parse_args(["--help"]).unwrap().help);
    assert!(parse_args(["--size", "6"]).is_err());
    assert!(parse_args(["--trials", "0"]).is_err());
    assert!(parse_args(["--trials", "-5"]).is_err());
    assert!(parse_args(["--trials", "9223372036854775807"]).is_err());
    assert!(parse_args(["--trials", "18446744073709551615"]).is_err());
    assert!(parse_args(["--trials", &(MAX_TRIALS + 1).to_string()]).is_err());
    assert!(parse_args(["--seed", "-1"]).is_err());
    assert!(parse_args(["--unknown"]).is_err());
    assert!(parse_args(["--csv"]).is_err());

    assert!(samples(4, usize::MAX, 314_159).is_err());
    assert!(benchmark(4, usize::MAX, 314_159, &Receiver::default()).is_err());

    let out = Command::new(env!("CARGO_BIN_EXE_recant-packings"))
        .args(["--size", "4", "--trials", "9223372036854775807"])
        .output()
        .expect("recant-packings binary runs");
    assert_eq!(
        out.status.code(),
        Some(1),
        "huge --trials must exit cleanly with status 1 (not panic 101); stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("exceeds maximum"),
        "expected clean max-trials error, got: {stderr}"
    );
}

//! Unit-level coverage for `I256`, `Dyadic`, shear-orbit search, and CLI argument validation.

use std::path::PathBuf;

use recant_packings::cli::{CliArgs, parse_args};
use recant_packings::constructions::schoolbook;
use recant_packings::dyadic::{Dyadic, I256, format_reduced_fraction};
use recant_packings::fixed::layout;
use recant_packings::rank48::{SPARSE, coefficients};
use recant_packings::search::{candidates, descend, score};

#[test]
fn i256_and_dyadic_arithmetic_cover_wide_signed_and_shift_boundaries() {
    let a = I256::pow2(90);
    let b = I256::from_i128(-1);
    let diff = a + b;
    assert_eq!(diff.bit_length(), 90);
    assert_eq!(diff.signed_bits(), 91);
    assert_eq!((-a).signed_bits(), 91);
    assert_eq!(I256::ZERO.signed_bits(), 1);
    assert_eq!(I256::from_i128(-1).signed_bits(), 1);
    assert_eq!(I256::from_i128(-128).signed_bits(), 8);
    assert_eq!(I256::from_i128(127).signed_bits(), 8);
    assert_eq!(I256::from_i128(128).signed_bits(), 9);

    let prod = I256::pow2(70) * I256::pow2(70);
    assert_eq!(prod, I256::pow2(140));
    assert_eq!(prod.bit_length(), 141);
    assert_eq!(
        (I256::from_i128(-7) * I256::from_i128(9)).to_string(),
        "-63"
    );
    assert_eq!(
        (I256::from_i128(-7) * I256::from_i128(-9)).to_string(),
        "63"
    );

    let half = Dyadic::from_i128_pow2(2, 4).unwrap();
    assert_eq!(half.to_string(), "1/2");
    let quarter = Dyadic::from_i128_pow2(-1, 4).unwrap();
    assert_eq!((half + quarter).to_string(), "1/4");
    assert_eq!((half - half), Dyadic::ZERO);
    assert_eq!((half * quarter).to_string(), "-1/8");
    assert!(Dyadic::from_i128_pow2(1, 3).is_err());

    assert_eq!(format_reduced_fraction(1427, 8), "1427/8");
    assert_eq!(format_reduced_fraction(-12, -4), "3");
    assert_eq!(format_reduced_fraction(12, -8), "-3/2");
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
        "/tmp/out.csv",
    ])
    .unwrap();
    assert_eq!(parsed.sizes, vec![8]);
    assert_eq!(parsed.trials, 16);
    assert_eq!(parsed.seed, 42);
    assert_eq!(parsed.csv, Some(PathBuf::from("/tmp/out.csv")));
    assert!(!parsed.help);

    assert!(parse_args(["--help"]).unwrap().help);
    assert!(parse_args(["--size", "6"]).is_err());
    assert!(parse_args(["--trials", "0"]).is_err());
    assert!(parse_args(["--trials", "-5"]).is_err());
    assert!(parse_args(["--seed", "-1"]).is_err());
    assert!(parse_args(["--unknown"]).is_err());
    assert!(parse_args(["--csv"]).is_err());
}

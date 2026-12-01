//! #25's figures on the lifted kernels of `opt_corpus.rs` (checked as
//! `opt_energy_pins.rs` checks the stdlib's): all of them in Tier 2, a
//! sample of `recant-lift-kernels`' in Tier 1.

use crate::opt_corpus::{LIFTED_KERNELS, all_lifted, lifted};
use crate::opt_energy::{Compared, compared, prices, sets};
use crate::opt_energy_pins::{Nj, Pin, check};

/// Every lifted kernel, as measured.
const LIFTED_PINS: [Pin; 21] = [
    (
        "kernels::ops_shift8",
        [0, 0, 0],
        [112, 112, 1164, 1164, 5824, 5824],
    ),
    (
        "kernels::ops_signed",
        [2, 0, 0],
        [208, 208, 1764, 1756, 8824, 8784],
    ),
    (
        "kernels::ops_inplace",
        [2, 0, 0],
        [72, 64, 540, 468, 2704, 2344],
    ),
    (
        "kernels::ops_branches",
        [0, 1, 0],
        [92, 84, 188, 184, 944, 924],
    ),
    (
        "kernels::ops_unsigned",
        [4, 1, 0],
        [144, 128, 1128, 996, 5644, 4984],
    ),
    (
        "kernels::refused_wide",
        [6, 0, 0],
        [224, 224, 1120, 952, 5604, 4764],
    ),
    ("kernels::qr_b", [0, 1, 0], [104, 88, 104, 100, 524, 504]),
    ("kernels::qr_d", [0, 1, 0], [80, 64, 80, 76, 404, 384]),
    (
        "kernels::ops_loops",
        [0, 1, 0],
        [872, 864, 1994, 1990, 9974, 9954],
    ),
    (
        "kernels::q16::wrap_angle",
        [94, 0, 0],
        [2000, 2000, 18_328, 16_872, 91_644, 84_364],
    ),
    (
        "kernels::quant::rounding_divide_by_pot",
        [4, 0, 0],
        [112, 112, 966, 878, 4834, 4394],
    ),
    (
        "kernels::quant::saturating_rounding_doubling_high_mul",
        [6, 0, 0],
        [224, 224, 1120, 952, 5604, 4764],
    ),
    (
        "suite::bits::rev",
        [2, 1, 0],
        [16, 8, 2824, 1336, 14_124, 6684],
    ),
    (
        "suite::arith::isqrt_newton",
        [2, 0, 0],
        [1532, 1532, 10_674, 10_650, 53_374, 53_254],
    ),
    (
        "suite::arith::icbrt",
        [15, 0, 1],
        [480, 480, 3592, 3468, 17_964, 17_344],
    ),
    (
        "suite::arith::avg_floor",
        [1, 0, 0],
        [8, 8, 44, 36, 224, 184],
    ),
    (
        "suite::arith::fix16_div",
        [0, 1, 0],
        [1842, 1842, 14_638, 14_638, 73_194, 73_194],
    ),
    (
        "suite::compare::add_carries",
        [2, 0, 0],
        [16, 16, 160, 88, 804, 444],
    ),
    (
        "suite::compare::sub_overflows",
        [2, 0, 0],
        [16, 16, 112, 96, 564, 484],
    ),
    (
        "suite::compare::le_signed",
        [1, 0, 0],
        [16, 16, 216, 192, 1084, 964],
    ),
    (
        "suite::checksum::crc32c_byte",
        [0, 1, 0],
        [144, 136, 1424, 1420, 7124, 7104],
    ),
];

/// The lifted kernels' core energy where a rewrite fires.
const LIFTED_NJ: [Nj; 20] = [
    (
        "kernels::ops_signed",
        [
            29.93144111068117,
            32.38462100238281,
            29.795759147350793,
            32.23781854996947,
        ],
    ),
    (
        "kernels::ops_inplace",
        [
            9.172100721133488,
            9.923845783141784,
            7.950963051160095,
            8.602623711421725,
        ],
    ),
    (
        "kernels::ops_branches",
        [
            3.2020943345968975,
            3.4645378769548247,
            3.134253352931709,
            3.3911366507481544,
        ],
    ),
    (
        "kernels::ops_unsigned",
        [
            19.1447250259162,
            20.713826035522278,
            16.90597263096498,
            18.291585570702168,
        ],
    ),
    (
        "kernels::refused_wide",
        [
            19.00904306258582,
            20.567023583108938,
            16.159721832647904,
            17.4841720824288,
        ],
    ),
    (
        "kernels::qr_b",
        [
            1.7774337196279388,
            1.9231121266147544,
            1.7095927379627505,
            1.8497109004080843,
        ],
    ),
    (
        "kernels::qr_d",
        [
            1.370387829636808,
            1.4827047693747342,
            1.3025468479716193,
            1.4093035431680643,
        ],
    ),
    (
        "kernels::ops_loops",
        [
            33.832297556429516,
            36.605191509266334,
            33.764456574764324,
            36.531790283059664,
        ],
    ),
    (
        "kernels::q16::wrap_angle",
        [
            310.86094618622684,
            336.3390987242033,
            286.1668288600982,
            309.6210523849755,
        ],
    ),
    (
        "kernels::quant::rounding_divide_by_pot",
        [
            16.397165268476066,
            17.74107637415214,
            14.904663671841915,
            16.126249397605402,
        ],
    ),
    (
        "kernels::quant::saturating_rounding_doubling_high_mul",
        [
            19.00904306258582,
            20.567023583108938,
            16.159721832647904,
            17.4841720824288,
        ],
    ),
    (
        "suite::bits::rev",
        [
            47.90930125195613,
            51.835945947150364,
            22.672456072505998,
            24.53068979826912,
        ],
    ),
    (
        "suite::arith::isqrt_newton",
        [
            181.04722776988856,
            195.88585237774026,
            180.64018187989743,
            195.44544502050024,
        ],
    ),
    (
        "suite::arith::icbrt",
        [
            60.93476973167232,
            65.928981378831,
            58.831699300051476,
            63.65354336642424,
        ],
    ),
    (
        "suite::arith::avg_floor",
        [
            0.7598189946501114,
            0.8220937335147042,
            0.6241370313197343,
            0.6752912811013642,
        ],
    ),
    (
        "suite::arith::fix16_div",
        [
            248.2776406000904,
            268.62646754855024,
            248.2776406000904,
            268.62646754855024,
        ],
    ),
    (
        "suite::compare::add_carries",
        [
            2.7272074629405783,
            2.950729293508134,
            1.506069792967185,
            1.6295072217880744,
        ],
    ),
    (
        "suite::compare::sub_overflows",
        [
            1.9131156829583162,
            2.069914579028094,
            1.641751756297562,
            1.7763096742014144,
        ],
    ),
    (
        "suite::compare::le_signed",
        [
            3.6769812062532172,
            3.978346460401515,
            3.269935316262086,
            3.5379391031614946,
        ],
    ),
    (
        "suite::checksum::crc32c_byte",
        [
            24.164957669140147,
            26.14551677481586,
            24.09711668747496,
            26.07211554860919,
        ],
    ),
];

/// The Tier 1 sample of the lifted kernels: `recant-lift-kernels`' with
/// each pass's rewrites (e-graph, linear, both) and `ops_shift8`, none.
const SAMPLE: [&str; 5] = [
    "kernels::ops_shift8",
    "kernels::ops_inplace",
    "kernels::ops_unsigned",
    "kernels::qr_b",
    "kernels::qr_d",
];

/// The lifted kernels `names` measured, checked against their pins.
fn lifted_kernels(names: &[&str]) {
    let (sets, prices) = (sets(), prices());
    let ir = crate::analyze_lifted::kernels_ir(0);
    let seed = |f: &str| LIFTED_KERNELS.iter().position(|k| *k == f).expect("listed") as u64;
    let cs: Vec<Compared> = names
        .iter()
        .map(|f| compared(lifted(ir, f, seed(f)), &sets, &prices))
        .collect();
    let pins: Vec<Pin> = LIFTED_PINS
        .into_iter()
        .filter(|p| names.contains(&p.0))
        .collect();
    let njs: Vec<Nj> = LIFTED_NJ
        .into_iter()
        .filter(|p| names.contains(&p.0))
        .collect();
    check(&cs, &pins, &njs);
}

#[test]
fn opt_lowers_calibrated_energy_on_a_sample_of_lifted_kernels() {
    lifted_kernels(&SAMPLE);
}

#[test]
#[ignore = "tier2"]
fn tier2_opt_lowers_calibrated_energy_on_every_lifted_kernel_it_rewrites() {
    let _budget = recant_meter_budgets::budget!();
    let (sets, prices) = (sets(), prices());
    let cs: Vec<Compared> = all_lifted()
        .into_iter()
        .map(|k| compared(k, &sets, &prices))
        .collect();
    check(&cs, &LIFTED_PINS, &LIFTED_NJ);
}

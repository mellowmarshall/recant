//! Exact rational verification of the literal mod-2 rank-47 lift (`test_binary_lift.py` port).

use std::collections::BTreeMap;

use recant_packings::constructions::bilinear;
use recant_packings::proof::residual_blocks;

const PLINOPT_4X4X4_47_MOD_2: [(u16, u16, u16); 47] = [
    (0x4444, 0x0F00, 0x0120),
    (0x2222, 0x00F0, 0x2400),
    (0x1111, 0x000F, 0x1040),
    (0x4111, 0x0D02, 0x1030),
    (0x4222, 0x0E10, 0x2300),
    (0x8000, 0xC0DE, 0x8000),
    (0x8111, 0x100E, 0x1000),
    (0x8222, 0x20D0, 0x2000),
    (0x4000, 0x0C12, 0xBA90),
    (0x0222, 0x2E30, 0x2A00),
    (0x0111, 0x1D03, 0x1090),
    (0x2122, 0x001E, 0x5400),
    (0x4122, 0x0010, 0x5307),
    (0xB122, 0x000E, 0x5004),
    (0x4144, 0x040B, 0x0150),
    (0x0800, 0xAEB0, 0x0800),
    (0x2822, 0x40B0, 0x0400),
    (0x4044, 0x150B, 0x0190),
    (0x4844, 0x1E00, 0x0100),
    (0x4E22, 0x0E00, 0x0302),
    (0x41DD, 0x1000, 0x0001),
    (0x2022, 0x405E, 0xC400),
    (0x0100, 0x041A, 0xCD90),
    (0x1121, 0x00D2, 0x6040),
    (0x4121, 0x0002, 0x6037),
    (0xB121, 0x00D0, 0x6004),
    (0x4424, 0x04B0, 0x0620),
    (0x4124, 0x0400, 0x0657),
    (0x4E24, 0x00B0, 0x0602),
    (0x0080, 0x9D0B, 0x0080),
    (0x0008, 0x8000, 0x0008),
    (0x41D5, 0x1D0B, 0x0091),
    (0x1181, 0x400B, 0x0040),
    (0x41D4, 0x000B, 0x0051),
    (0xB12B, 0x4000, 0x0004),
    (0x4404, 0x26B0, 0x0A20),
    (0x4E26, 0x2EB0, 0x0A02),
    (0x0004, 0x0800, 0x0A9B),
    (0x4484, 0x2D00, 0x0020),
    (0x41D1, 0x0D00, 0x0031),
    (0x4E2E, 0x2000, 0x0002),
    (0x0020, 0x0492, 0xCAE0),
    (0x0002, 0x0080, 0xCA0E),
    (0x4120, 0x0412, 0xCA97),
    (0x1101, 0x40D6, 0xC040),
    (0xB123, 0x40DE, 0xC004),
    (0x0001, 0x0008, 0xC09D),
];

#[test]
fn literal_mod2_lift_fails_over_rationals_with_exact_histogram() {
    let mut u = Vec::with_capacity(47);
    let mut v = Vec::with_capacity(47);
    let mut w = vec![vec![0i128; 47]; 16];
    for (r, &(um, vm, wm)) in PLINOPT_4X4X4_47_MOD_2.iter().enumerate() {
        u.push((0..16).map(|i| i128::from((um >> i) & 1)).collect());
        v.push((0..16).map(|i| i128::from((vm >> i) & 1)).collect());
        for (i, w_row) in w.iter_mut().enumerate() {
            w_row[r] = i128::from((wm >> i) & 1);
        }
    }
    let tile = bilinear(4, &u, &v, &w, [1, 1, 1]).expect("valid binary lift tile");
    assert_eq!(tile.rank(), 47);
    let blocks = residual_blocks(&tile).expect("exact residuals");
    let mut hist: BTreeMap<String, usize> = BTreeMap::new();
    for block in blocks {
        for x in block {
            *hist.entry(x.to_string()).or_insert(0) += 1;
        }
    }
    let total: usize = hist.values().sum();
    assert_eq!(total, 4096);
    let keys: Vec<&str> = hist.keys().map(String::as_str).collect();
    assert_eq!(keys, vec!["0", "2", "4", "6", "8"]);
    assert_eq!(4096 - hist["0"], 744);
}

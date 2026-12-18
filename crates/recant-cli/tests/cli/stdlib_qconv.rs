//! `std/qconv.rc` (#2201): `qconv_im2col`, `qconv_pad` with
//! `qconv_im2col_rows`, and `qconv_max_pool_2x2` against
//! `recant_workloads::qconv::{im2col, max_pool_2x2}` bit for bit, on R-MIR
//! and PISA-T, forward and backward, without and with `--opt`. One program
//! runs all three on a geometry: the whole matrix, the pooling, and a block
//! of rows from the padded input in a `with` setup, which must equal the
//! same rows of the reference matrix. Tier 1 runs one seeded instance of a
//! geometry with asymmetric padding, strides 2 and 1 and an odd height,
//! one contract stop in both directions, and the format, lint, docs and
//! zero erasure. Tier 2 runs more geometries (a batch of 2, the padding and
//! the stride of `qcnn`'s conv1, a kernel as large as the padded input, a
//! block of a whole output row, the int8 limits) and every contract stop.

use crate::stdlib_fips::{Case, Program, erased, module};
use crate::stdlib_qgemm::verify;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_workloads::qconv::{self, Conv2dParams, QTensor};
use recant_workloads::qgemm::Lcg;
use std::panic::catch_unwind;

/// An input shape, a kernel, the strides and padding, and the rows of a
/// block of `qconv_im2col_rows`.
#[derive(Clone, Copy, Debug)]
struct Geo {
    shape: [usize; 4],
    kernel: [usize; 2],
    p: Conv2dParams,
    rows: usize,
}

impl Geo {
    fn new(shape: [usize; 4], kernel: [usize; 2], stride: [usize; 2], pad: [usize; 4]) -> Geo {
        Geo {
            shape,
            kernel,
            p: Conv2dParams { stride, pad },
            rows: 1,
        }
    }

    fn with_rows(self, rows: usize) -> Geo {
        Geo { rows, ..self }
    }

    fn out(&self) -> [usize; 2] {
        let [_, h, w, _] = self.shape;
        self.p.output_size(h, w, self.kernel[0], self.kernel[1])
    }

    /// The words of a matrix row.
    fn k(&self) -> usize {
        self.kernel[0] * self.kernel[1] * self.shape[3]
    }

    fn len(&self) -> usize {
        self.shape.iter().product()
    }

    fn positions(&self) -> usize {
        let [ho, wo] = self.out();
        self.shape[0] * ho * wo
    }

    fn pad_len(&self) -> usize {
        let [b, h, w, c] = self.shape;
        let [t, bo, l, r] = self.p.pad;
        b * (h + t + bo) * (w + l + r) * c
    }

    fn pool_len(&self) -> usize {
        let [b, h, w, c] = self.shape;
        b * (h / 2) * (w / 2) * c
    }

    /// `B, H, W, C, PT, PB, PL, PR`.
    fn pad_consts(&self) -> String {
        let [b, h, w, c] = self.shape;
        let [t, bo, l, r] = self.p.pad;
        format!("{b}, {h}, {w}, {c}, {t}, {bo}, {l}, {r}")
    }

    /// `B, H, W, C, KH, KW, SH, SW, PT, PB, PL, PR`.
    fn consts(&self) -> String {
        let [b, h, w, c] = self.shape;
        let [kh, kw] = self.kernel;
        let [sh, sw] = self.p.stride;
        let [t, bo, l, r] = self.p.pad;
        format!("{b}, {h}, {w}, {c}, {kh}, {kw}, {sh}, {sw}, {t}, {bo}, {l}, {r}")
    }

    /// `main` on `x`, `z[0]` and the block position `at`: the whole matrix
    /// into `cols`, the pooling into `pool`, and the block into `rows`
    /// from the padded input of a `with` setup.
    fn program(&self) -> Program {
        let [b, h, w, c] = self.shape;
        let body = format!(
            "  cant lib::qconv_im2col::<{g}>(&x, &z[0], &mut cols)\n  cant lib::qconv_max_pool_2x2::<{b}, {h}, {w}, {c}>(&x, &mut pool)\n  with {{\n    let pad: [i32; {pl}]\n    cant lib::qconv_pad::<{pc}>(&x, &z[0], &mut pad)\n  }} do {{\n    cant lib::qconv_im2col_rows::<{g}, {r}>(&pad, &at[0], &at[1], &at[2], &mut rows)\n  }}",
            g = self.consts(),
            pl = self.pad_len(),
            pc = self.pad_consts(),
            r = self.rows,
        );
        Program::new(
            "qconv.rc",
            &[
                ("x", "i32", self.len()),
                ("z", "i32", 1),
                ("at", "u32", 3),
                ("cols", "i32", self.positions() * self.k()),
                ("pool", "i32", self.pool_len()),
                ("rows", "i32", self.rows * self.k()),
            ],
            &body,
        )
    }

    /// A seeded input and zero point.
    fn draw(&self, seed: u32) -> (Vec<i8>, i8) {
        let mut g = Lcg(seed);
        let x = (0..self.len()).map(|_| g.next_i8()).collect();
        (x, g.next_i8())
    }

    /// The run line of `x` with zero point `z` and the block from position
    /// `at = (b, oy, ox)`: the reference matrix, pooling and rows.
    fn case(&self, x: &[i8], z: i8, at: [usize; 3]) -> Case {
        let [ho, wo] = self.out();
        assert!(at[0] < self.shape[0] && at[1] < ho && at[2] + self.rows <= wo);
        let t = QTensor::new(self.shape, x.to_vec(), z);
        let (cols, n) = qconv::im2col(&t, self.kernel[0], self.kernel[1], &self.p);
        assert_eq!(n, self.positions());
        let pool = qconv::max_pool_2x2(&t).data;
        let first = ((at[0] * ho + at[1]) * wo + at[2]) * self.k();
        let rows = &cols[first..first + self.rows * self.k()];
        let at: Vec<u32> = at.iter().map(|&v| v as u32).collect();
        let before = vec![
            bytes(x),
            bytes(&[z]),
            at,
            vec![0; cols.len()],
            vec![0; pool.len()],
            vec![0; rows.len()],
        ];
        let mut after = before.clone();
        after[3] = bytes(&cols);
        after[4] = bytes(&pool);
        after[5] = bytes(rows);
        (before, after)
    }
}

fn bytes(v: &[i8]) -> Vec<u32> {
    v.iter().map(|&b| i32::from(b) as u32).collect()
}

/// Asymmetric padding, strides 2 and 1, an odd height (pooling drops the
/// last row) and a block of 3 rows.
fn odd() -> Geo {
    Geo::new([1, 5, 4, 2], [3, 2], [2, 1], [1, 0, 2, 1]).with_rows(3)
}

/// Both directions stop with SAssert on both engines.
fn stops_both_ways(program: &Program, (before, after): &Case) {
    program.stops(before, &[], "SAssert");
    program.stops(after, &["--backward"], "SAssert");
}

/// `case` with the word `word` at `(array, index)` of both stores.
fn with_word(case: &Case, array: usize, index: usize, word: u32) -> Case {
    let (mut before, mut after) = case.clone();
    before[array][index] = word;
    after[array][index] = word;
    (before, after)
}

/// A smaller geometry with the padding and the strides of `odd`, an odd
/// height and two channels.
fn small() -> Geo {
    Geo::new([1, 3, 3, 2], [2, 2], [2, 1], [1, 0, 2, 1]).with_rows(3)
}

/// One seeded instance of `small`, as a run line of `recant test` on both
/// engines, forward and backward; Tier 2 runs `odd` and the other
/// geometries, also with `--opt`.
#[test]
fn stdlib_qconv_matches_recant_workloads_on_an_odd_geometry() {
    let g = small();
    let (x, z) = g.draw(2201);
    let mut program = g.program();
    program.expect(&[g.case(&x, z, [0, 1, 2])]);
    let result = recant(&["test", program.path(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(
        result.out.contains("1/1 vectors passed (0 failed)"),
        "{result:?}"
    );
}

/// An input word of 128 stops in both directions; Tier 2 runs every stop.
#[test]
fn stdlib_qconv_stops_on_an_input_word_out_of_range_in_both_directions() {
    let g = odd();
    let (x, z) = g.draw(2201);
    let bad = with_word(&g.case(&x, z, [0, 1, 2]), 0, 7, 128);
    stops_both_ways(&g.program(), &bad);
}

#[test]
fn stdlib_qconv_is_canonical_lint_clean_and_documented() {
    let path = module("qconv.rc");
    for args in [
        vec!["doc", &path, "--check", "--deny-missing-docs"],
        vec!["lint", &path, "--json"],
        vec!["fmt", "--check", &path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let source = std::fs::read_to_string(&path).unwrap();
    assert!(!source.contains("fn main") && !source.contains("// run:"));
}

#[test]
fn stdlib_qconv_erases_nothing() {
    let procedures = erased(small().program().path());
    for name in [
        "qconv_check_i8",
        "qconv_check_input",
        "qconv_pad",
        "qconv_im2col",
        "qconv_check_rows",
        "qconv_im2col_rows",
        "qconv_max_pool_2x2",
    ] {
        assert!(procedures.iter().any(|(p, _)| p.contains(name)), "{name}");
    }
    assert!(
        procedures.iter().all(|(_, bits)| *bits == 0),
        "{procedures:?}"
    );
}

/// The other geometries, each with seeded instances and blocks at its
/// first and last positions: a batch of 2 with strides 1 and 2, the
/// padding and stride of `qcnn`'s conv1 on a 6 x 6 image, a kernel as
/// large as the padded input (one output position), and `odd` with a block
/// of a whole output row and with the int8 limits.
#[test]
#[ignore = "tier2"]
fn tier2_stdlib_qconv_matches_recant_workloads_on_every_geometry() {
    let _budget = recant_meter_budgets::budget!();
    let batch = Geo::new([2, 4, 3, 3], [2, 2], [1, 2], [0, 1, 1, 0]).with_rows(2);
    let conv1 = Geo::new([1, 6, 6, 1], [3, 3], [1, 1], [1, 1, 1, 1]).with_rows(3);
    let whole = Geo::new([1, 2, 3, 1], [3, 4], [1, 1], [1, 0, 0, 1]);
    for (g, seeds, ats) in [
        (batch, [2211, 2212], [[0, 0, 0], [1, 3, 0]]),
        (conv1, [2213, 2214], [[0, 0, 0], [0, 5, 3]]),
        (whole, [2215, 2216], [[0, 0, 0], [0, 0, 0]]),
    ] {
        let cases: Vec<Case> = seeds
            .iter()
            .zip(ats)
            .map(|(&s, at)| {
                let (x, z) = g.draw(s);
                g.case(&x, z, at)
            })
            .collect();
        verify(g.program(), &cases);
    }
    let row = odd().with_rows(6);
    let (x, z) = row.draw(2217);
    let lo: Vec<i8> = (0..row.len())
        .map(|i| if i % 3 == 0 { i8::MAX } else { i8::MIN })
        .collect();
    let hi: Vec<i8> = lo
        .iter()
        .map(|&v| if v == i8::MIN { i8::MAX } else { i8::MIN })
        .collect();
    let cases = [
        row.case(&x, z, [0, 1, 0]),
        row.case(&lo, i8::MIN, [0, 0, 0]),
        row.case(&hi, i8::MAX, [0, 1, 0]),
    ];
    verify(row.program(), &cases);
}

/// `main` on a padded input `pad` and the block position `at` with the
/// geometry `consts` (`B, H, W, C, KH, KW, SH, SW, PT, PB, PL, PR`), the
/// padded length and the block's words.
fn rows_program(consts: &str, pad: usize, rows: usize) -> Program {
    let body = format!(
        "  cant lib::qconv_im2col_rows::<{consts}, 1>(&pad, &at[0], &at[1], &at[2], &mut rows)"
    );
    Program::new(
        "qconv.rc",
        &[("pad", "i32", pad), ("at", "u32", 3), ("rows", "i32", rows)],
        &body,
    )
}

/// Every contract stop with SAssert in both directions on both engines:
/// an input word below -128 and above 127, a zero point outside
/// `-128..=127`, and a block outside the output (its image, its row, its
/// last column) on `odd`; a zero stride and a kernel larger than the
/// padded input in `qconv_im2col_rows`, on which the reference panics. In
/// `qconv_im2col` such a geometry has no output length: `recant check`
/// refuses the program.
#[test]
#[ignore = "tier2"]
fn tier2_stdlib_qconv_stops_on_every_contract_in_both_directions() {
    let _budget = recant_meter_budgets::budget!();
    let g = odd();
    let program = g.program();
    let (x, z) = g.draw(2201);
    let good = g.case(&x, z, [0, 1, 2]);
    let last = g.len() - 1;
    for (array, index, word) in [
        (0, 0, -129),
        (0, last, 128),
        (0, 3, i32::MIN),
        (1, 0, 128),
        (1, 0, -129),
        (2, 0, 1),
        (2, 1, 2),
        (2, 2, 4),
    ] {
        stops_both_ways(&program, &with_word(&good, array, index, word as u32));
    }
    let input = |h, w| QTensor::new([1, h, w, 1], vec![0; h * w], 0);
    let zero = Conv2dParams {
        stride: [0, 1],
        pad: [0, 0, 0, 0],
    };
    assert!(catch_unwind(|| qconv::im2col(&input(3, 3), 2, 2, &zero)).is_err());
    let none = Conv2dParams {
        stride: [1, 1],
        pad: [1, 0, 0, 0],
    };
    assert!(catch_unwind(|| qconv::im2col(&input(2, 3), 4, 2, &none)).is_err());
    for (consts, pad, rows) in [
        ("1, 3, 3, 1, 2, 2, 0, 1, 0, 0, 0, 0", 9, 4),
        ("1, 2, 3, 1, 4, 2, 1, 1, 1, 0, 0, 0", 9, 8),
    ] {
        let p = rows_program(consts, pad, rows);
        let start = vec![vec![0; pad], vec![0; 3], vec![0; rows]];
        p.stops(&start, &[], "SAssert");
        p.stops(&start, &["--backward"], "SAssert");
    }
    for (decls, consts, refusal) in [
        (
            "x: [i32; 9]\nz: i32\ncols: [i32; 4]",
            "1, 3, 3, 1, 2, 2, 0, 1, 0, 0, 0, 0",
            "invalid constant operands to '/'",
        ),
        (
            "x: [i32; 6]\nz: i32\ncols: [i32; 8]",
            "1, 2, 3, 1, 4, 2, 1, 1, 1, 0, 0, 0",
            "R-WF-014 array-size",
        ),
    ] {
        let source = format!(
            "edition \"2027\"\nimport \"std/qconv.rc\" as lib\n{decls}\nfn main() {{\n  cant lib::qconv_im2col::<{consts}>(&x, &z, &mut cols)\n}}\n"
        );
        let file = Temp::with("qconv-geometry.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
        assert!(
            result.out.contains(refusal) || result.err.contains(refusal),
            "{result:?}"
        );
    }
}

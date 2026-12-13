//! `std/filter.rc` (#1494): RFC 2083 PNG filters, YCoCg-R, the JPEG 2000 RCT
//! and Le Gall 5/3 lifting against independent Rust references on MIR and
//! PISA-T with `--opt`, round trips, SAssert preconditions in both
//! directions, zero-erasure cost, formatting, lint and docs.

use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;

const FUEL: [&str; 4] = ["--fuel", "10000000", "--budget", "10000000"];
/// Words after the arrays for hidden local-array memory (`std/filter.rc` uses 0).
const HIDDEN: usize = 0;

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i32::from(a) + i32::from(b) - i32::from(c);
    let (pa, pb, pc) = (
        (p - i32::from(a)).abs(),
        (p - i32::from(b)).abs(),
        (p - i32::from(c)).abs(),
    );
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

#[derive(Clone, Copy)]
enum Png {
    Sub,
    Up,
    Avg,
    Paeth,
}

/// RFC 2083 filtering of `row` against `prev`; 0 outside the row.
fn png(kind: Png, row: &[u8], prev: &[u8]) -> Vec<u8> {
    (0..row.len())
        .map(|i| {
            let a = if i > 0 { row[i - 1] } else { 0 };
            let c = if i > 0 { prev[i - 1] } else { 0 };
            let b = prev[i];
            let pred = match kind {
                Png::Sub => a,
                Png::Up => b,
                Png::Avg => ((u16::from(a) + u16::from(b)) >> 1) as u8,
                Png::Paeth => paeth(a, b, c),
            };
            row[i].wrapping_sub(pred)
        })
        .collect()
}

/// RFC 2083 reconstruction, to check that the reference is invertible.
fn unpng(kind: Png, filtered: &[u8], prev: &[u8]) -> Vec<u8> {
    let mut row: Vec<u8> = Vec::with_capacity(filtered.len());
    for (i, &f) in filtered.iter().enumerate() {
        let a = if i > 0 { row[i - 1] } else { 0 };
        let c = if i > 0 { prev[i - 1] } else { 0 };
        let pred = match kind {
            Png::Sub => a,
            Png::Up => prev[i],
            Png::Avg => ((u16::from(a) + u16::from(prev[i])) >> 1) as u8,
            Png::Paeth => paeth(a, prev[i], c),
        };
        row.push(f.wrapping_add(pred));
    }
    row
}

fn ycocg_r(r: i32, g: i32, b: i32) -> [i32; 3] {
    let co = r.wrapping_sub(b);
    let t = b.wrapping_add(co >> 1);
    let cg = g.wrapping_sub(t);
    [t.wrapping_add(cg >> 1), co, cg]
}

fn ycocg_r_inverse([y, co, cg]: [i32; 3]) -> [i32; 3] {
    let t = y.wrapping_sub(cg >> 1);
    let g = cg.wrapping_add(t);
    let b = t.wrapping_sub(co >> 1);
    [b.wrapping_add(co), g, b]
}

fn rct(r: i32, g: i32, b: i32) -> [i32; 3] {
    let (cr, cb) = (r.wrapping_sub(g), b.wrapping_sub(g));
    [g.wrapping_add(cr.wrapping_add(cb) >> 2), cb, cr]
}

fn rct_inverse([y, cb, cr]: [i32; 3]) -> [i32; 3] {
    let g = y.wrapping_sub(cr.wrapping_add(cb) >> 2);
    [cr.wrapping_add(g), g, cb.wrapping_add(g)]
}

/// ISO/IEC 15444-1 Annex F 5/3 analysis with whole-sample symmetric extension.
fn legall53(x: &[i32]) -> Vec<i32> {
    let n = x.len();
    let at = |i: isize| {
        let r = i.unsigned_abs();
        if r < n { r } else { 2 * (n - 1) - r }
    };
    let mut y = x.to_vec();
    for k in (1..n).step_by(2) {
        let (l, r) = (x[at(k as isize - 1)], x[at(k as isize + 1)]);
        y[k] = x[k] - ((l + r) >> 1);
    }
    let d = y.clone();
    for k in (0..n).step_by(2) {
        let (l, r) = (d[at(k as isize - 1)], d[at(k as isize + 1)]);
        y[k] = x[k] + ((l + r + 2) >> 2);
    }
    y
}

fn words<T: Copy + Into<i64>>(xs: &[T]) -> Vec<u32> {
    xs.iter().map(|&x| x.into() as u32).collect()
}

/// A generated program over flat words: scalars (length 0), compiler slots,
/// arrays, then hidden local-array memory.
struct Harness {
    file: Temp,
    scalars: usize,
    vars: usize,
    vectors: usize,
}

impl Harness {
    fn new(arrays: &[(&str, &str, usize)], body: &str) -> Self {
        let mut source = "edition \"2027\"\nimport \"std/filter.rc\" as lib\n".to_owned();
        for (name, ty, len) in arrays {
            source += &match len {
                0 => format!("{name}: {ty}\n"),
                _ => format!("{name}: [{ty}; {len}]\n"),
            };
        }
        source += &format!("fn main() {{\n{body}\n}}\n");
        let file = Temp::with("std-filter.rc", &source);
        let parsed = recant_syntax::contracts::parse_file(file.path(), &source)
            .unwrap_or_else(|d| panic!("{source}\n{d:?}"));
        let declared: u32 = arrays.iter().map(|a| a.2 as u32).sum();
        let mem = parsed
            .arrays
            .iter()
            .map(|a| a.base + a.len)
            .max()
            .unwrap_or(0);
        assert_eq!(mem, declared + HIDDEN as u32, "hidden words:\n{source}");
        Harness {
            file,
            scalars: arrays.iter().filter(|a| a.2 == 0).count(),
            vars: parsed.program.vars.len(),
            vectors: 0,
        }
    }

    fn path(&self) -> &str {
        self.file.path().to_str().unwrap()
    }

    fn store(&self, words: &[u32]) -> Vec<u32> {
        let mut all = words[..self.scalars].to_vec();
        all.resize(self.vars, 0);
        all.extend_from_slice(&words[self.scalars..]);
        all
    }

    /// Append run lines, then check them on both engines with `--opt` and
    /// round-trip every start store.
    fn verify(mut self, cases: &[(Vec<u32>, Vec<u32>)]) {
        let mut source = std::fs::read_to_string(self.file.path()).unwrap();
        for (before, after) in cases {
            source += &format!(
                "// run: {:?} -> {:?} with fuel 10000000 with budget 10000000\n",
                self.store(before),
                self.store(after)
            );
        }
        std::fs::write(self.file.path(), source).unwrap();
        self.vectors += cases.len();
        let result = recant(&["test", self.path(), "--engine", "both", "--opt"]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        let n = self.vectors;
        let passed = format!("{n}/{n} vectors passed (0 failed)");
        assert!(result.out.contains(&passed), "{result:?}");
        for (before, _) in cases {
            let store: Vec<String> = self.store(before).iter().map(u32::to_string).collect();
            let store = store.join(",");
            let mut args = vec!["run", self.path(), "--store", &store];
            args.extend(["--round-trip", "--engine", "both"]);
            args.extend(FUEL);
            let result = recant(&args);
            assert_eq!(result.code, Exit::Ok, "{result:?}");
            assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{result:?}");
            assert!(result.out.contains("engines: match"), "{result:?}");
        }
    }

    /// Both engines stop with SAssert from `arrays`, forward or backward.
    fn stops(&self, arrays: &[u32], backward: bool) {
        let store: Vec<String> = self.store(arrays).iter().map(u32::to_string).collect();
        let store = store.join(",");
        let mut args = vec!["run", self.path(), "--store", &store, "--engine", "both"];
        if backward {
            args.push("--backward");
        }
        args.extend(FUEL);
        let result = recant(&args);
        assert_ne!(result.code, Exit::Ok, "{result:?}");
        assert!(result.out.contains("mir: stop SAssert"), "{result:?}");
        assert!(result.out.contains("emu: stop SAssert"), "{result:?}");
    }
}

/// Paeth triples `(a, b, c)` that select each branch, with every tie.
const TRIPLES: [(u8, u8, u8); 12] = [
    (0, 0, 0),
    (255, 255, 255),
    (0, 255, 0),
    (255, 0, 0),
    (10, 20, 10),
    (20, 10, 10),
    (10, 10, 20),
    (100, 50, 200),
    (50, 60, 55),
    (200, 100, 150),
    (255, 0, 255),
    (0, 255, 255),
];

#[test]
fn stdlib_filter_paeth_predictor_matches_rfc2083_on_every_branch_and_tie() {
    let mut branches = [false; 3];
    let mut ties = [false; 3];
    for &(a, b, c) in &TRIPLES {
        let p = i32::from(a) + i32::from(b) - i32::from(c);
        let d = |x: u8| (p - i32::from(x)).abs();
        let (pa, pb, pc) = (d(a), d(b), d(c));
        branches[if pa <= pb && pa <= pc {
            0
        } else if pb <= pc {
            1
        } else {
            2
        }] = true;
        ties[0] |= pa == pb;
        ties[1] |= pa == pc;
        ties[2] |= pb == pc;
    }
    assert_eq!((branches, ties), ([true; 3], [true; 3]));
    let mut cases = Vec::new();
    for &(a, b, c) in &TRIPLES {
        let before = vec![0, u32::from(a), u32::from(b), u32::from(c)];
        let mut after = before.clone();
        after[0] = u32::from(paeth(a, b, c));
        cases.push((before, after));
    }
    let h = Harness::new(
        &[
            ("pred", "u8", 0),
            ("a", "u8", 0),
            ("b", "u8", 0),
            ("c", "u8", 0),
        ],
        "  cant lib::paeth_acc(&mut pred, &a, &b, &c)",
    );
    h.verify(&cases);
    let mut cases = Vec::new();
    for &(a, b, c) in &TRIPLES {
        for (row, prev) in [([a, 0], [c, b]), ([7, a], [c, b])] {
            let before = [words(&row), words(&prev)].concat();
            let after = [words(&png(Png::Paeth, &row, &prev)), words(&prev)].concat();
            cases.push((before, after));
        }
    }
    let h = Harness::new(
        &[("row", "u8", 2), ("prev", "u8", 2)],
        "  cant lib::png_paeth::<2>(&mut row, &prev)",
    );
    h.verify(&cases);
}

#[test]
fn stdlib_filter_png_filters_match_rfc2083_and_unfilter_both_engines() {
    let rows: [([u8; 8], [u8; 8]); 6] = [
        ([0; 8], [0; 8]),
        ([255; 8], [255; 8]),
        (
            [255, 0, 130, 60, 250, 199, 0, 2],
            [0, 255, 128, 64, 10, 200, 255, 1],
        ),
        (
            [0, 255, 0, 255, 0, 255, 0, 255],
            [255, 0, 255, 0, 255, 0, 255, 0],
        ),
        ([1, 2, 3, 4, 5, 6, 7, 8], [8, 7, 6, 5, 4, 3, 2, 1]),
        (
            [128, 129, 127, 0, 1, 254, 255, 128],
            [0, 0, 255, 255, 128, 128, 1, 1],
        ),
    ];
    let kinds = [Png::Sub, Png::Up, Png::Avg, Png::Paeth];
    let mut cases = Vec::new();
    for (row, prev) in &rows {
        let mut before = words(prev);
        let mut after = words(prev);
        for kind in kinds {
            let filtered = png(kind, row, prev);
            assert_eq!(unpng(kind, &filtered, prev), row);
            before.extend(words(row));
            after.extend(words(&filtered));
        }
        cases.push((before, after));
    }
    let h = Harness::new(
        &[
            ("prev", "u8", 8),
            ("s", "u8", 8),
            ("u", "u8", 8),
            ("a", "u8", 8),
            ("p", "u8", 8),
        ],
        "  cant lib::png_sub::<8>(&mut s)\n  cant lib::png_up::<8>(&mut u, &prev)\n  cant lib::png_avg::<8>(&mut a, &prev)\n  cant lib::png_paeth::<8>(&mut p, &prev)",
    );
    h.verify(&cases);
}

#[test]
fn stdlib_filter_ycocg_r_and_rct_match_references_and_invert() {
    let pixels: [(i32, i32, i32); 8] = [
        (0, 0, 0),
        (255, 255, 255),
        (255, 0, 0),
        (0, 255, 0),
        (0, 0, 255),
        (10, 20, 30),
        (-5, 7, -100),
        (i32::MAX, i32::MIN, -1),
    ];
    assert_eq!(ycocg_r(255, 0, 0), [63, 255, -127]);
    assert_eq!(rct(255, 0, 0), [63, 0, 255]);
    let mut before = Vec::new();
    let mut after = Vec::new();
    for (f, inv) in [
        (
            ycocg_r as fn(i32, i32, i32) -> [i32; 3],
            ycocg_r_inverse as fn([i32; 3]) -> [i32; 3],
        ),
        (rct, rct_inverse),
    ] {
        let out: Vec<[i32; 3]> = pixels.iter().map(|&(r, g, b)| f(r, g, b)).collect();
        for (o, &(r, g, b)) in out.iter().zip(&pixels) {
            assert_eq!(inv(*o), [r, g, b]);
        }
        for c in 0..3 {
            let input: Vec<i32> = pixels.iter().map(|p| [p.0, p.1, p.2][c]).collect();
            before.extend(words(&input));
            after.extend(words(&out.iter().map(|o| o[c]).collect::<Vec<_>>()));
        }
    }
    let arrays: Vec<(&str, &str, usize)> = ["yr", "yg", "yb", "jr", "jg", "jb"]
        .iter()
        .map(|n| (*n, "i32", 8))
        .collect();
    let h = Harness::new(
        &arrays,
        "  cant lib::ycocg_r_block::<8>(&mut yr, &mut yg, &mut yb)\n  cant lib::rct_block::<8>(&mut jr, &mut jg, &mut jb)",
    );
    h.verify(&[(before, after)]);
    let cases: Vec<_> = pixels
        .iter()
        .map(|&(r, g, b)| {
            let input = words(&[r, g, b, r, g, b]);
            (input, words(&[ycocg_r(r, g, b), rct(r, g, b)].concat()))
        })
        .collect();
    let scalars: Vec<(&str, &str, usize)> = ["r", "g", "b", "x", "y", "z"]
        .iter()
        .map(|n| (*n, "i32", 0))
        .collect();
    let h = Harness::new(
        &scalars,
        "  cant lib::ycocg_r_pixel(&mut r, &mut g, &mut b)\n  cant lib::rct_pixel(&mut x, &mut y, &mut z)",
    );
    h.verify(&cases);
}

#[test]
fn stdlib_filter_legall53_matches_annex_f_on_lengths_2_4_and_8() {
    assert_eq!(legall53(&[7; 4]), [7, 0, 7, 0]);
    assert_eq!(
        legall53(&[0, 1, 2, 3, 4, 5, 6, 7]),
        [0, 0, 2, 0, 4, 0, 6, 1]
    );
    for n in [2usize, 4, 8] {
        let signals: Vec<Vec<i32>> = vec![
            vec![42; n],
            (0..n as i32).collect(),
            (0..n).map(|i| if i < n / 2 { 10 } else { 90 }).collect(),
            (0..n)
                .map(|i| if i % 2 == 0 { 100 } else { -100 })
                .collect(),
            (0..n as i32).map(|i| -3 * i - 7).collect(),
            (0..n).map(|i| if i == 1 { 255 } else { 0 }).collect(),
        ];
        let cases: Vec<_> = signals
            .iter()
            .map(|x| (words(x), words(&legall53(x))))
            .collect();
        let h = Harness::new(
            &[("buf", "i32", n)],
            &format!("  cant lib::legall53_lift::<{n}>(&mut buf)"),
        );
        h.verify(&cases);
    }
}

#[test]
fn stdlib_filter_legall53_odd_length_stops_with_sassert_in_both_directions() {
    let h = Harness::new(
        &[("buf", "i32", 3)],
        "  cant lib::legall53_lift::<3>(&mut buf)",
    );
    for backward in [false, true] {
        h.stops(&[1, 2, 3], backward);
    }
}

fn showcase() -> String {
    let path = examples_dir().join("../ed2027/filter_showcase.rc");
    path.to_str().unwrap().to_owned()
}

fn module() -> String {
    let path = examples_dir().join("scoped/filter.rc");
    path.to_str().unwrap().to_owned()
}

#[test]
fn stdlib_filter_showcase_checks_runs_and_erases_nothing() {
    let path = showcase();
    for args in [
        vec!["check", &path],
        vec!["test", &path, "--engine", "both", "--opt"],
        vec!["cost", &path, "--zero-burn"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
    let mut args = vec!["run", &path, "--set", "prev[0]=0", "--round-trip"];
    args.extend(["--engine", "both"]);
    args.extend(FUEL);
    let result = recant(&args);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{result:?}");
    assert!(result.out.contains("engines: match"), "{result:?}");
    let cost = recant(&["cost", &path, "--zero-burn", "--json"]);
    assert_eq!(cost.code, Exit::Ok, "{cost:?}");
    let erased: Vec<&str> = cost.out.split("\"erased_bits\":").skip(1).collect();
    assert!(erased.len() >= 10, "{cost:?}");
    for tail in erased {
        let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
        assert_eq!(digits, "0", "{cost:?}");
    }
}

#[test]
fn stdlib_filter_sources_are_canonical_lint_clean_and_documented() {
    let (lib, show) = (module(), showcase());
    let result = recant(&["fmt", "--check", &lib, &show]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let result = recant(&["lint", &lib, &show]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(
        result.out.contains("2 files, 0 unfixed lints"),
        "{result:?}"
    );
    let result = recant(&["doc", "--check", "--deny-missing-docs", &lib, &show]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let docs = recant(&["doc", &lib, "--json"]);
    assert_eq!(docs.code, Exit::Ok, "{docs:?}");
    assert!(docs.out.contains("zero erasure"), "{docs:?}");
    assert!(!docs.out.contains("\"doc\":\"\""), "{docs:?}");
    for name in [
        "paeth_acc",
        "png_sub",
        "png_up",
        "png_avg",
        "png_paeth",
        "ycocg_r_pixel",
        "ycocg_r_block",
        "rct_pixel",
        "rct_block",
        "legall53_lift",
        "paeth_predictor",
        "legall53_ref",
    ] {
        assert!(docs.out.contains(&format!("\"{name}\"")), "{name} missing");
    }
    assert!(docs.out.matches("erased_bits").count() >= 10, "{docs:?}");
}

#[test]
fn stdlib_filter_inferred_dims_and_indexed_pixel_borrows() {
    let (row, prev, wave) = (
        [255u8, 0, 130, 60],
        [0u8, 255, 128, 64],
        [10i32, 10, 90, 90],
    );
    let pixels = [(255, 0, 0), (10, 20, 30), (-5, 7, -100), (0, 255, 0)];
    let mut before = words(&prev);
    let mut after = words(&prev);
    for kind in [Png::Sub, Png::Up, Png::Avg, Png::Paeth] {
        before.extend(words(&row));
        after.extend(words(&png(kind, &row, &prev)));
    }
    for f in [ycocg_r as fn(i32, i32, i32) -> [i32; 3], rct] {
        let out: Vec<_> = pixels.iter().map(|&(r, g, b)| f(r, g, b)).collect();
        for c in 0..3 {
            before.extend(words(&pixels.map(|p| [p.0, p.1, p.2][c])));
            after.extend(words(&out.iter().map(|o| o[c]).collect::<Vec<_>>()));
        }
    }
    before.extend(words(&wave));
    after.extend(words(&legall53(&wave)));
    let decls: Vec<_> = ["prev", "s", "u", "a", "p"]
        .into_iter()
        .map(|n| (n, "u8", 4))
        .chain(
            ["yr", "yg", "yb", "jr", "jg", "jb", "w"]
                .into_iter()
                .map(|n| (n, "i32", 4)),
        )
        .collect();
    Harness::new(
        &decls,
        "  cant lib::png_sub::<_>(&mut s)\n  cant lib::png_up::<_>(&mut u, &prev)\n  cant lib::png_avg::<_>(&mut a, &prev)\n  cant lib::png_paeth::<_>(&mut p, &prev)\n  for i in 0..4 { cant lib::ycocg_r_pixel(&mut yr[i], &mut yg[i], &mut yb[i]); cant lib::rct_pixel(&mut jr[i], &mut jg[i], &mut jb[i]) }\n  cant lib::legall53_lift::<_>(&mut w)",
    )
    .verify(&[(before, after)]);
}

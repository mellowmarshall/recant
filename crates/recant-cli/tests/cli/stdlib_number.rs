//! `std/number.rc` (#1523): reversible modular add, negate, double,
//! multiply-add and in-place multiply, the zero-ancilla NTT butterfly and
//! the radix-2 NTT against independent Rust references on MIR and PISA-T,
//! exact `recant` round trips, a cyclic convolution through the NTT,
//! SAssert stops, zero-erasure cost, formatting, lint and docs.

#[cfg(feature = "opt-in")]
use crate::support::{Temp, csv};
use crate::support::{examples_dir, recant};
use recant_cli::exit::Exit;

const FUEL: [&str; 4] = ["--fuel", "10000000", "--budget", "10000000"];

/// Zero words after the arrays: the NTT's local twiddle tables.
#[cfg(feature = "opt-in")]
const PAD: usize = 32;

/// Odd moduli from the smallest to the largest the library takes.
#[cfg(feature = "opt-in")]
const MODULI: [u64; 5] = [3, 3329, 65537, 998_244_353, 0x7FFF_FFFF];

/// `(N, Q, ROOT)`: a primitive `N`-th root of unity modulo `Q`.
const ROOTS: [(usize, u64, u64); 9] = [
    (2, 3329, 3328),
    (4, 3329, 1729),
    (8, 3329, 749),
    (2, 65537, 65536),
    (4, 65537, 256),
    (8, 65537, 4096),
    (2, 998_244_353, 998_244_352),
    (4, 998_244_353, 911_660_635),
    (8, 998_244_353, 372_528_824),
];

fn pow(b: u64, e: u64, q: u64) -> u64 {
    (0..e).fold(1 % q, |r, _| r * b % q)
}

fn inv(a: u64, q: u64) -> u64 {
    (1..q).find(|x| a * x % q == 1).unwrap()
}

fn inv_big(a: u64, q: u64) -> u64 {
    let (mut r0, mut r1, mut t0, mut t1) = (q as i64, a as i64, 0i64, 1i64);
    while r1 != 0 {
        let d = r0 / r1;
        (r0, r1) = (r1, r0 - d * r1);
        (t0, t1) = (t1, t0 - d * t1);
    }
    assert_eq!(r0, 1);
    t0.rem_euclid(q as i64) as u64
}

fn dft(a: &[u64], q: u64, root: u64) -> Vec<u64> {
    let n = a.len() as u64;
    (0..n)
        .map(|k| {
            let terms = a.iter().enumerate();
            terms.fold(0, |s, (j, &x)| (s + x * pow(root, j as u64 * k % n, q)) % q)
        })
        .collect()
}

fn cyclic(a: &[u64], b: &[u64], q: u64) -> Vec<u64> {
    let n = a.len();
    let mut c = vec![0; n];
    for i in 0..n {
        for j in 0..n {
            c[(i + j) % n] = (c[(i + j) % n] + a[i] * b[j]) % q;
        }
    }
    c
}

fn words(v: &[u64]) -> Vec<u32> {
    v.iter().map(|&x| u32::try_from(x).unwrap()).collect()
}

#[test]
fn stdlib_number_references_match_hand_vectors() {
    assert_eq!(pow(749, 4, 3329), 3328);
    assert_eq!(pow(749, 8, 3329), 1);
    assert_eq!(pow(911_660_635, 2, 998_244_353), 998_244_352);
    for (n, q, r) in ROOTS {
        assert_eq!(pow(r, n as u64, q), 1, "{n} {q} {r}");
        assert_eq!(pow(r, n as u64 / 2, q), q - 1, "{n} {q} {r}");
    }
    assert_eq!(inv(17, 3329), 1175);
    assert_eq!(inv_big(2, 0x7FFF_FFFF), 0x4000_0000);
    let x = dft(&[0, 1, 0, 0, 0, 0, 0, 0], 3329, 749);
    assert_eq!(x, [1, 749, 1729, 40, 3328, 2580, 1600, 3289]);
    assert_eq!(dft(&[1, 2, 3, 4], 65537, 256), [10, 65023, 65535, 510]);
    assert_eq!(cyclic(&[1, 2, 0, 0], &[3, 0, 0, 1], 7), [5, 6, 0, 1]);
}

/// A generated program: scalars first, compiler slots, then the arrays and
/// the local tables.
#[cfg(feature = "opt-in")]
struct Harness {
    file: Temp,
    vars: usize,
    scalars: usize,
    array: usize,
}

#[cfg(feature = "opt-in")]
impl Harness {
    fn new(scalars: &[&str], arrays: &[(&str, usize)], body: &str) -> Self {
        let mut source = "edition \"2027\"\nimport \"std/number.rc\" as lib\n".to_owned();
        for name in scalars {
            source += &format!("{name}: u32\n");
        }
        for (name, len) in arrays {
            source += &format!("{name}: [u32; {len}]\n");
        }
        source += &format!("fn main() {{\n{body}\n}}\n");
        let file = Temp::with("std-number.rc", &source);
        let parsed = recant_syntax::contracts::parse_file(file.path(), &source)
            .unwrap_or_else(|d| panic!("{source}\n{d:?}"));
        Harness {
            file,
            vars: parsed.program.vars.len(),
            scalars: scalars.len(),
            array: arrays.iter().map(|a| a.1).sum(),
        }
    }

    fn path(&self) -> &str {
        self.file.path().to_str().unwrap()
    }

    /// The store of scalar values `s` and array words `a`.
    fn store(&self, s: &[u32], a: &[u32]) -> Vec<u32> {
        assert_eq!((s.len(), a.len()), (self.scalars, self.array));
        let pad = if self.array > 0 { PAD } else { 0 };
        let mut all = vec![0; self.vars + self.array + pad];
        all[..s.len()].copy_from_slice(s);
        all[self.vars..self.vars + a.len()].copy_from_slice(a);
        all
    }

    /// Append run lines, check them forward and backward on both engines
    /// (also optimized with `opt`), and round-trip the first start.
    fn verify(self, cases: &[(Vec<u32>, Vec<u32>)], opt: bool) {
        let mut source = std::fs::read_to_string(self.file.path()).unwrap();
        for (before, after) in cases {
            source += &format!(
                "// run: {before:?} -> {after:?} with fuel 10000000 with budget 10000000\n"
            );
        }
        std::fs::write(self.file.path(), source).unwrap();
        let mut args = vec!["test", self.path(), "--engine", "both"];
        if opt {
            args.push("--opt");
        }
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        let n = cases.len();
        let passed = format!("{n}/{n} vectors passed (0 failed)");
        assert!(result.out.contains(&passed), "{result:?}");
        let store = csv(&cases[0].0);
        let mut args = vec!["run", self.path(), "--store", &store];
        args.extend(["--round-trip", "--engine", "both"]);
        args.extend(FUEL);
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{result:?}");
        assert!(result.out.contains("engines: match"), "{result:?}");
    }

    /// Run `words` forward and backward on both engines and expect SAssert.
    fn stops(&self, words: &[u32]) {
        let store = csv(words);
        for backward in [false, true] {
            let mut args = vec!["run", self.path(), "--store", &store, "--engine", "both"];
            args.extend(FUEL);
            args.extend(["--steps", "10000000"]);
            if backward {
                args.push("--backward");
            }
            let result = recant(&args);
            assert_ne!(result.code, Exit::Ok, "{result:?}");
            assert!(result.out.contains("mir: stop SAssert"), "{result:?}");
            assert!(result.out.contains("emu: stop SAssert"), "{result:?}");
        }
    }
}

#[cfg(feature = "opt-in")]
const SCALARS: [&str; 15] = [
    "q", "a1", "b1", "a2", "a3", "d4", "c4", "x4", "x5", "c5", "i5", "u6", "v6", "w6", "i6",
];

#[cfg(feature = "opt-in")]
const SCALAR_BODY: &str = "  cant lib::mod_add(&mut a1, &b1, &q)\n  cant lib::mod_neg(&mut a2, &q)\n  cant lib::mod_dbl(&mut a3, &q)\n  cant lib::mod_mul_add(&mut d4, &c4, &x4, &q)\n  cant lib::mod_mul_inplace(&mut x5, &c5, &i5, &q)\n  cant lib::ntt_butterfly(&mut u6, &mut v6, &w6, &i6, &q)";

/// The fifteen scalars for modulus `q` from four boundary words.
#[cfg(feature = "opt-in")]
fn scalar_case(q: u64, k: usize) -> [u64; 15] {
    let edge = [0, 1, q / 2, q - 1];
    let e = |i: usize| edge[(k + i) % 4];
    let nz = |i: usize| e(i).max(1);
    let (c, w) = (nz(2), nz(3));
    [
        q,
        e(0),
        e(1),
        e(2),
        e(3),
        e(1),
        e(2),
        e(3),
        e(0),
        c,
        inv_big(c, q),
        e(3),
        e(0),
        w,
        inv_big(w, q),
    ]
}

#[cfg(feature = "opt-in")]
fn scalar_forward(s: [u64; 15]) -> [u64; 15] {
    let q = s[0];
    let mut o = s;
    o[1] = (s[1] + s[2]) % q;
    o[3] = (q - s[3]) % q;
    o[4] = 2 * s[4] % q;
    o[5] = (s[5] + s[6] * s[7]) % q;
    o[8] = s[9] * s[8] % q;
    let t = s[13] * s[12] % q;
    o[11] = (s[11] + t) % q;
    o[12] = (s[11] + q - t) % q;
    o
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_number_scalar_ops_match_references_on_both_engines_with_opt() {
    let h = Harness::new(&SCALARS, &[], SCALAR_BODY);
    let mut rows = Vec::new();
    for q in MODULI {
        for k in 0..4 {
            let s = scalar_case(q, k);
            let (a, b) = (words(&s), words(&scalar_forward(s)));
            rows.push((h.store(&a, &[]), h.store(&b, &[])));
        }
    }
    h.verify(&rows, true);
}

#[cfg(feature = "opt-in")]
fn ntt_program(q: u64) -> (Harness, Vec<(usize, u64)>) {
    let roots: Vec<(usize, u64)> = ROOTS
        .iter()
        .filter(|r| r.1 == q)
        .map(|r| (r.0, r.2))
        .collect();
    let names = ["n2", "n4", "n8"];
    let arrays: Vec<(&str, usize)> = names.iter().zip(&roots).map(|(a, r)| (*a, r.0)).collect();
    let body: Vec<String> = names
        .iter()
        .zip(&roots)
        .map(|(a, (n, r))| format!("  cant lib::ntt_radix2::<{n}, {q}, {r}>(&mut {a})"))
        .collect();
    (Harness::new(&[], &arrays, &body.join("\n")), roots)
}

#[cfg(feature = "opt-in")]
fn xorshift(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_number_ntt_matches_the_dft_and_recant_inverts_it() {
    let mut seed = 0x1523_2027;
    for q in [3329, 65537, 998_244_353] {
        let (h, roots) = ntt_program(q);
        let mut rows = Vec::new();
        for k in 0..3 {
            let (mut before, mut after) = (Vec::new(), Vec::new());
            for &(n, r) in &roots {
                let a: Vec<u64> = match k {
                    0 => (0..n as u64).map(|i| if i == 1 { 1 } else { 0 }).collect(),
                    1 => vec![q - 1; n],
                    _ => (0..n).map(|_| xorshift(&mut seed) % q).collect(),
                };
                after.extend(dft(&a, q, r));
                before.extend(a);
            }
            rows.push((h.store(&[], &words(&before)), h.store(&[], &words(&after))));
        }
        h.verify(&rows, false);
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_number_ntt_pointwise_product_gives_the_cyclic_convolution() {
    for (n, q, r) in [ROOTS[2], ROOTS[7]] {
        let body = format!(
            "  cant lib::ntt_radix2::<{n}, {q}, {r}>(&mut fa)\n  cant lib::ntt_radix2::<{n}, {q}, {r}>(&mut fb)\n  for i in 0..{n} {{\n    with {{\n      let x: u32 = fa[i]\n      let y: u32 = fb[i]\n      let md: u32 = {q}\n    }} do {{\n      local z: u32 = 0 {{\n        z <=> fc[i]\n        cant lib::mod_mul_add(&mut z, &x, &y, &md)\n        z <=> fc[i]\n      }} delocal z = 0\n    }}\n  }}\n  recant lib::ntt_radix2::<{n}, {q}, {r}>(&mut fc)"
        );
        let h = Harness::new(&[], &[("fa", n), ("fb", n), ("fc", n)], &body);
        let mut seed = q;
        let mut rand = |m: u64| -> Vec<u64> { (0..n).map(|_| xorshift(&mut seed) % m).collect() };
        let mut rows = Vec::new();
        for (a, b) in [(rand(q), rand(q)), (rand(4), vec![q - 1; n])] {
            let before = [a.clone(), b.clone(), vec![0; n]].concat();
            let after = [dft(&a, q, r), dft(&b, q, r), cyclic(&a, &b, q)].concat();
            rows.push((h.store(&[], &words(&before)), h.store(&[], &words(&after))));
        }
        h.verify(&rows, false);
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_number_domain_errors_stop_with_sassert_in_both_directions() {
    let h = Harness::new(&["q", "a", "b"], &[], "  cant lib::mod_add(&mut a, &b, &q)");
    for s in [[0, 0, 0], [7, 7, 1], [7, 1, 9]] {
        h.stops(&h.store(&s, &[]));
    }
    let h = Harness::new(&["q", "a"], &[], "  cant lib::mod_dbl(&mut a, &q)");
    for s in [[0, 0], [3328, 1], [0x8000_0001, 1], [3329, 3329]] {
        h.stops(&h.store(&s, &[]));
    }
    let body = "  cant lib::mod_mul_inplace(&mut x, &c, &ci, &q)";
    let h = Harness::new(&["q", "x", "c", "ci"], &[], body);
    for s in [[3329, 5, 0, 0], [3329, 5, 17, 1176], [3329, 3329, 17, 1175]] {
        h.stops(&h.store(&s, &[]));
    }
    let body = "  cant lib::mod_mul_add_bits::<10>(&mut d, &c, &x, &q)";
    let h = Harness::new(&["q", "d", "c", "x"], &[], body);
    for s in [[3329, 0, 2048, 1], [3328, 0, 1, 1], [3329, 0, 1, 3329]] {
        h.stops(&h.store(&s, &[]));
    }
    let body = "  cant lib::mod_mul_add_bits::<31>(&mut d, &c, &x, &q)";
    let h = Harness::new(&["q", "d", "c", "x"], &[], body);
    h.stops(&h.store(&[3329, 0, 1, 1], &[]));
    for (n, q, root, arr) in [
        (1, 3329u32, 1, vec![0]),
        (3, 3329, 749, vec![1, 2, 3]),
        (5, 3329, 749, vec![1, 2, 3, 4, 5]),
        (6, 3329, 749, vec![1, 2, 3, 4, 5, 6]),
        (7, 3329, 749, vec![1, 2, 3, 4, 5, 6, 7]),
        (4, 0, 0, vec![0; 4]),
        (4, 1, 0, vec![0; 4]),
        (4, 2, 1, vec![0, 1, 0, 1]),
        (4, 16, 3, vec![1; 4]),
        (4, 3328, 1729, vec![1; 4]),
        (4, 0x8000_0001, 1, vec![0; 4]),
        (4, 3329, 0, vec![1; 4]),
        (4, 3329, 1, vec![1; 4]),
        (4, 3329, 3328, vec![1; 4]),
        (8, 3329, 1729, vec![1; 8]),
        (4, 3329, 3329, vec![1; 4]),
        (4, 3329, 5, vec![1; 4]),
        (2, 3329, 5, vec![1, 2]),
        (4, 3329, 1729, vec![0, 3329, 0, 0]),
    ] {
        let body = format!("  cant lib::ntt_radix2::<{n}, {q}, {root}>(&mut a)");
        let h = Harness::new(&[], &[("a", n)], &body);
        h.stops(&h.store(&[], &arr));
    }
}

fn showcase() -> String {
    let path = examples_dir().join("../ed2027/number_showcase.rc");
    path.to_str().unwrap().to_owned()
}

#[cfg(feature = "opt-in")]
fn module() -> String {
    let path = examples_dir().join("scoped/number.rc");
    path.to_str().unwrap().to_owned()
}

#[test]
fn stdlib_number_showcase_checks_runs_and_erases_nothing() {
    let path = showcase();
    for args in [
        vec!["test", &path, "--engine", "both"],
        vec!["cost", &path, "--zero-burn"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
    let mut args = vec!["run", &path, "--round-trip", "--engine", "both"];
    args.extend(FUEL);
    let result = recant(&args);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert_eq!(result.out.matches("roundtrip: ok").count(), 2, "{result:?}");
    assert!(result.out.contains("engines: match"), "{result:?}");
    let k8 = dft(&[1, 2, 3, 4, 5, 6, 7, 8], 3329, 749);
    let k8 = format!("{:?}", words(&k8));
    assert!(result.out.contains(&k8[1..k8.len() - 1]), "{result:?}");
    assert!(result.out.contains("[671, 2095, 671, 355, 355, 95, 105, "));
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy stdlib vector and bindgen sweep"]
fn stdlib_number_sources_are_canonical_lint_clean_and_documented() {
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
        "gcd",
        "mod_mul",
        "mod_pow",
        "mod_inv",
        "ntt_ref",
        "mod_add",
        "mod_neg",
        "mod_dbl",
        "mod_mul_add_bits",
        "mod_mul_add",
        "mod_mul_inplace",
        "ntt_butterfly",
        "ntt_radix2",
        "ntt_kyber8",
    ] {
        assert!(docs.out.contains(&format!("\"{name}\"")), "{name} missing");
    }
    assert!(docs.out.matches("erased_bits").count() >= 9, "{docs:?}");
    let source = std::fs::read_to_string(&lib).unwrap();
    assert!(source.lines().count() <= 300 && source.len() <= 9700);
}

#[cfg(feature = "opt-in")]
#[path = "stdlib_number_ntt_ref.rs"]
mod ntt_ref;

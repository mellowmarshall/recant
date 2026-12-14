//! `std/x25519.rc` and `std/x25519_field.rc` (#2127): X25519 (RFC 7748) on
//! a secret scalar, in constant time and with zero erasure. Tier 1: the
//! field operations on R-MIR and PISA-T, forward and back, against
//! arithmetic modulo `p = 2^255 - 19` at the widest digits each takes and
//! on random digits, with the bounds of their result digits; the full
//! reduction of `x25519_finish` at and around `p`; a secret scalar checks
//! with no R-SEC diagnostic, and leaks of each kind are refused with their
//! R-SEC code; format, lint, docs and zero erasure of the field operations.
//! Tier 2, against `recant_workloads::x25519`: the RFC 7748 section 5.2
//! vectors, the iterated vector after one iteration, the section 6.1
//! Diffie-Hellman public keys and shared secret, u-coordinates from `p` up
//! and random scalars, all on R-MIR; two of them on R-MIR and PISA-T
//! forward and back; the field operations and the full reduction with
//! `--opt` on both engines, forward and back; a nonzero work row stops with
//! SAssert on both engines; zero erasure of every procedure. A whole scalar
//! multiplication with `--opt` is left out: its optimizer run alone takes
//! about 300 s of CPU. The iterated vector after 1,000 iterations is left
//! out too: it is 1,000 scalar multiplications in sequence, about 12
//! billion R-MIR steps and 130 billion PISA-T steps; `recant_workloads`
//! checks it.

use crate::stdlib_fips::{erased, module, named};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_workloads::x25519;

/// A number below `2^256` as four little-endian 64-bit words.
type U256 = [u64; 4];

/// `p = 2^255 - 19`.
const P: U256 = [
    0xFFFF_FFFF_FFFF_FFED,
    u64::MAX,
    u64::MAX,
    0x7FFF_FFFF_FFFF_FFFF,
];

/// The largest digit of a product, a square or a product by `a24`.
const REDUCED: u32 = 4160;

/// The widest digit that `fe_mul`, `fe_sq` and `fe_mul_a24` take.
const WIDEST: u32 = 12478;

/// The digits that `fe_sub` adds: `1040 p`.
const OFFSET: [u32; 22] = [
    4816, 8186, 8190, 8190, 8190, 8190, 8190, 8190, 8190, 8190, 8190, 8190, 8190, 8190, 8190, 8190,
    8190, 8190, 8190, 8190, 8190, 8318,
];

/// The R-MIR limits of a run, and the PISA-T step limit of one scalar
/// multiplication (about 130 million steps).
const FUEL: [&str; 4] = ["--fuel", "4000000", "--budget", "4000000"];
const STEPS: [&str; 2] = ["--steps", "1000000000"];

/// `--engine engine` with the limits of one scalar multiplication.
fn limits(engine: &str) -> Vec<&str> {
    let mut args = vec!["--engine", engine];
    args.extend(FUEL);
    if engine != "mir" {
        args.extend(STEPS);
    }
    args
}

/// The words of the work of one scalar multiplication, and the first words
/// of the last ladder state and of the last row of the inversion chain.
const WORK: usize = 28380;
const LAST_X2: usize = 22440;
const LAST_ROW: usize = 28358;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 32) as u32
    }

    fn bytes(&mut self) -> [u8; 32] {
        std::array::from_fn(|_| self.next() as u8)
    }
}

/// `a + b` modulo `p`, for `a` and `b` below `p`.
fn add_mod(a: U256, b: U256) -> U256 {
    let mut s = [0; 4];
    let mut carry = 0u128;
    for i in 0..4 {
        let t = u128::from(a[i]) + u128::from(b[i]) + carry;
        s[i] = t as u64;
        carry = t >> 64;
    }
    if s.iter().rev().ge(P.iter().rev()) {
        let mut borrow = 0u128;
        for i in 0..4 {
            let t = (1u128 << 64) + u128::from(s[i]) - u128::from(P[i]) - borrow;
            s[i] = t as u64;
            borrow = 1 - (t >> 64);
        }
    }
    s
}

/// `a * b` modulo `p`, by doubling and adding.
fn mul_mod(a: U256, b: U256) -> U256 {
    (0..256).rev().fold([0; 4], |r, i| {
        let r = add_mod(r, r);
        if (b[i / 64] >> (i % 64)) & 1 == 1 {
            add_mod(r, a)
        } else {
            r
        }
    })
}

/// The value of the 12-bit digits `d` (each below `p`) modulo `p`.
fn digits_mod(d: &[u32]) -> U256 {
    d.iter().rev().fold([0; 4], |v, &x| {
        let v = (0..12).fold(v, |v, _| add_mod(v, v));
        add_mod(v, [u64::from(x), 0, 0, 0])
    })
}

/// The 22 digits of 12 bits of `v`.
fn digits(v: U256) -> Vec<u32> {
    (0..22)
        .map(|k| {
            let bit = 12 * k;
            let lo = v[bit / 64] >> (bit % 64);
            let hi = if bit % 64 > 52 && bit / 64 < 3 {
                v[bit / 64 + 1] << (64 - bit % 64)
            } else {
                0
            };
            ((lo | hi) & 0xFFF) as u32
        })
        .collect()
}

/// The eight little-endian 32-bit words of `v`.
fn words(v: U256) -> Vec<u32> {
    v.iter()
        .flat_map(|w| [*w as u32, (w >> 32) as u32])
        .collect()
}

/// The eight little-endian 32-bit words of 32 bytes.
fn le_words(b: &[u8; 32]) -> Vec<u32> {
    b.chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

fn hex(s: &str) -> [u8; 32] {
    let v: Vec<u8> = (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect();
    v.try_into().unwrap()
}

/// The digits of the record line `name = { d0: .., d21: .. }` that `recant
/// run --named` prints.
fn record(out: &str, name: &str) -> Vec<u32> {
    let line = out
        .lines()
        .find_map(|l| l.strip_prefix(&format!("{name} = {{ ")))
        .unwrap_or_else(|| panic!("{name} in {out}"));
    line.trim_end_matches(" }")
        .split(", ")
        .map(|f| f.split(": ").nth(1).unwrap().parse().unwrap())
        .collect()
}

/// `recant run` of `source` with `args` and the `--set` of each of `sets`
/// on both engines, forward and back: the named end store.
fn round_trip(tag: &str, source: &str, sets: &[String], args: &[&str]) -> String {
    let file = Temp::with(tag, source);
    let mut all = vec!["run", file.path().to_str().unwrap()];
    all.extend(["--engine", "both", "--round-trip", "--named"]);
    all.extend(args);
    for set in sets {
        all.extend(["--set", set]);
    }
    let result = recant(&all);
    assert_eq!(result.code, Exit::Ok, "{}", result.err);
    assert!(result.out.contains("engines: match"), "{}", result.err);
    assert_eq!(result.out.matches("roundtrip: ok").count(), 2);
    result.out
}

const FIELD: &str = "edition \"2027\"
import \"std/x25519_field.rc\" as field
x: field::Fe
y: field::Fe
sum: field::Fe
diff: field::Fe
prod: field::Fe
square: field::Fe
small: field::Fe
fn main() {
  cant field::fe_add(&mut sum, &x, &y)
  cant field::fe_sub(&mut diff, &x, &y)
  cant field::fe_mul(&mut prod, &x, &y)
  cant field::fe_sq(&mut square, &x)
  cant field::fe_mul_a24(&mut small, &x)
}
";

/// The field program from the digits `x` and `y`: the named end store.
fn field_run(x: &[u32], y: &[u32], args: &[&str]) -> String {
    let sets: Vec<String> = (0..22)
        .flat_map(|k| [format!("x.d{k}={}", x[k]), format!("y.d{k}={}", y[k])])
        .collect();
    round_trip("std-x25519-field.rc", FIELD, &sets, args)
}

/// The field program from `x` and `y` with `args` gives the product, the
/// square and the product by `a24` modulo `p` with digits of at most 4160;
/// when `reduced`, the exact digit sums and the digits `x + 1040 p - y`.
fn check_field(x: &[u32], y: &[u32], reduced: bool, args: &[&str]) {
    let out = field_run(x, y, args);
    let (vx, vy) = (digits_mod(x), digits_mod(y));
    let a24 = [121_665, 0, 0, 0];
    for (name, want) in [
        ("prod", mul_mod(vx, vy)),
        ("square", mul_mod(vx, vx)),
        ("small", mul_mod(vx, a24)),
    ] {
        let d = record(&out, name);
        assert!(d.iter().all(|&v| v <= REDUCED), "{name}: {d:?}");
        assert_eq!(digits_mod(&d), want, "{name}: {x:?} {y:?} {args:?}");
    }
    if reduced {
        let sum: Vec<u32> = x.iter().zip(y).map(|(a, b)| a + b).collect();
        assert_eq!(record(&out, "sum"), sum);
        let diff: Vec<u32> = (0..22).map(|k| x[k] + OFFSET[k] - y[k]).collect();
        assert_eq!(record(&out, "diff"), diff);
        assert_eq!(add_mod(digits_mod(&diff), vy), vx);
    }
}

/// Random digits below 4096.
fn random_digits(lcg: &mut Lcg) -> Vec<u32> {
    (0..22).map(|_| lcg.next() & 0xFFF).collect()
}

#[test]
fn stdlib_x25519_field_operations_match_arithmetic_modulo_p_on_both_engines() {
    assert_eq!(digits_mod(&OFFSET), [0; 4]);
    let mut lcg = Lcg(2127);
    let cases = [
        (vec![WIDEST; 22], vec![WIDEST; 22], false),
        (vec![REDUCED; 22], vec![REDUCED; 22], true),
        (random_digits(&mut lcg), random_digits(&mut lcg), true),
        (random_digits(&mut lcg), vec![REDUCED; 22], true),
        (vec![0; 22], random_digits(&mut lcg), true),
    ];
    for (x, y, reduced) in cases {
        check_field(&x, &y, reduced, &[]);
    }
}

const FINISH: &str = "edition \"2027\"
import \"std/x25519.rc\" as lib
secret work: [u32; 28380]
secret out: [u32; 8]
fn main() {
  cant lib::x25519_finish(&mut out, &work)
}
";

/// `x25519_finish` with `args`, with the digits `x2` as the `x2` of the
/// last ladder state and 1 as the last row of the inversion chain: `x2`
/// fully reduced.
fn finish(x2: &[u32], args: &[&str]) -> Vec<u32> {
    let mut sets: Vec<String> = (0..22)
        .map(|k| format!("work[{}]={}", LAST_X2 + k, x2[k]))
        .collect();
    sets.push(format!("work[{LAST_ROW}]=1"));
    named(
        &round_trip("std-x25519-finish.rc", FINISH, &sets, args),
        "out",
    )
}

/// Digits at and around `p` and their value fully reduced: `p - 1`, `p`,
/// `2^255 + 5` and `2^264 - 1`.
fn around_p() -> Vec<(Vec<u32>, U256)> {
    let below = [P[0] - 1, P[1], P[2], P[3]];
    let mut over = digits([5, 0, 0, 0]);
    over[21] = 8;
    vec![
        (digits(below), below),
        (digits(P), [0; 4]),
        (over, [24, 0, 0, 0]),
        (vec![4095; 22], digits_mod(&[4095; 22])),
    ]
}

#[test]
fn stdlib_x25519_finish_reduces_fully_at_and_around_p_on_both_engines() {
    for (x2, want) in around_p() {
        assert_eq!(finish(&x2, &[]), words(want), "{x2:?}");
    }
}

/// The R-SEC and other codes of `recant check --library --json` on `source`.
fn codes(tag: &str, source: &str) -> Vec<String> {
    let file = Temp::with(tag, source);
    let path = file.path().to_str().unwrap();
    let result = recant(&["check", "--library", "--json", path]);
    result
        .out
        .split("\"code\":\"")
        .skip(1)
        .map(|tail| tail.split('"').next().unwrap().to_owned())
        .collect()
}

fn mutant(name: &str, from: &str, to: &str) -> String {
    let source = std::fs::read_to_string(module(name)).unwrap();
    assert_eq!(source.matches(from).count(), 1, "{from}");
    source.replace(from, to)
}

const AGREE: &str = "edition \"2027\"
import \"std/x25519.rc\" as lib
fn agree(shared: &mut [u32; 8], scalar: &secret [u32; 8], peer: &[u32; 8]) {
  with {
    let secret s: [u32; 8]
    cant lib::x25519(&mut s, scalar, peer)
  } do {
    for k in 0..8 {
      shared[k] ^= declassify(s[k])
    }
  }
}
";

/// A caller with a secret scalar checks with no diagnostic, in its code or
/// in the two modules it imports; a public scalar, or a result released
/// with no `declassify`, is refused with R-SEC-004.
#[test]
fn stdlib_x25519_secret_scalar_checks_and_a_leak_to_public_words_is_refused() {
    assert_eq!(codes("x25519-agree.rc", AGREE), Vec::<String>::new());
    let public = AGREE.replace("scalar: &secret [u32; 8]", "scalar: &[u32; 8]");
    assert_eq!(codes("x25519-public.rc", &public), ["R-SEC-004"]);
    let raw = AGREE.replace("declassify(s[k])", "s[k]");
    assert_eq!(codes("x25519-raw.rc", &raw), ["R-SEC-004"]);
}

/// A branch, an index and a shift amount on a secret word are each refused
/// with their R-SEC code.
#[test]
fn stdlib_x25519_secret_branch_index_and_shift_mutants_are_refused() {
    let branch = mutant(
        "x25519_field.rc",
        "  out.d0 ^= f.d0 ^ (mask & (f.d0 ^ g.d0))\n",
        "  if mask == 0 {\n    out.d0 ^= f.d0\n  } else {\n    out.d0 ^= g.d0\n  }\n",
    );
    assert_eq!(codes("x25519_field.rc", &branch), ["R-SEC-001"]);
    let index = mutant(
        "x25519.rc",
        "(k[t >> 5] >> (t & 31))",
        "(k[k[0] & 7] >> (t & 31))",
    );
    assert_eq!(codes("x25519.rc", &index), ["R-SEC-002"]);
    let shift = mutant("x25519.rc", "19 * (a21 >> 3)", "19 * (a21 >> (a21 & 3))");
    assert_eq!(codes("x25519.rc", &shift), ["R-SEC-003"]);
}

#[test]
fn stdlib_x25519_is_canonical_lint_clean_documented_and_its_field_erases_nothing() {
    let (field, x) = (module("x25519_field.rc"), module("x25519.rc"));
    for args in [
        vec!["fmt", "--check", &field, &x],
        vec!["doc", "--check", "--deny-missing-docs", &field, &x],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
    let lint = recant(&["lint", &field, &x]);
    assert_eq!(lint.code, Exit::Ok, "{lint:?}");
    assert!(lint.out.contains("2 files, 0 unfixed lints"), "{lint:?}");
    let procedures: [(&str, &[&str]); 2] = [
        (
            &field,
            &[
                "fe_add",
                "fe_sub",
                "fe_select",
                "fe_mul",
                "fe_sq",
                "fe_mul_a24",
            ],
        ),
        (
            &x,
            &[
                "x25519_decode",
                "x25519_encode",
                "x25519_xchg_fe",
                "x25519_read_fe",
                "x25519_xchg_state",
                "x25519_clamp",
                "x25519_mul",
                "x25519_sq",
                "x25519_step",
                "x25519_ladder",
                "x25519_sq_row",
                "x25519_mul_row",
                "x25519_invert",
                "x25519_work",
                "x25519_finish",
                "x25519",
            ],
        ),
    ];
    for (path, names) in procedures {
        let docs = recant(&["doc", path, "--json"]);
        assert_eq!(docs.code, Exit::Ok, "{docs:?}");
        for name in names {
            assert!(docs.out.contains(&format!("\"{name}\"")), "{name} missing");
        }
    }
    let program = Temp::with("std-x25519-field-cost.rc", FIELD);
    let costs = erased(program.path().to_str().unwrap());
    for name in ["fe_add", "fe_sub", "fe_mul", "fe_sq", "fe_mul_a24"] {
        assert!(costs.iter().any(|(p, _)| p.contains(name)), "{name}");
    }
    assert!(costs.iter().all(|(_, bits)| *bits == 0), "{costs:?}");
}

/// A program that runs `x25519` on `n` scalars and u-coordinates in turn,
/// each into its eight zero words of `shared`.
fn batch(n: usize) -> String {
    let w = 8 * n;
    let swaps = "            for k in 0..8 {
              s[k] <=> scalars[at + (k as u32)]
              p[k] <=> points[at + (k as u32)]
              o[k] <=> shared[at + (k as u32)]
            }
";
    format!(
        "edition \"2027\"
import \"std/x25519.rc\" as lib
secret scalars: [u32; {w}]
points: [u32; {w}]
secret shared: [u32; {w}]
fn main() {{
  for t in 0..{n} {{
    with {{
      let at: u32 = 8 * (t as u32)
    }} do {{
      local secret s: [u32; 8] {{
        local p: [u32; 8] {{
          local secret o: [u32; 8] {{
{swaps}            cant lib::x25519(&mut o, &s, &p)
{swaps}          }} delocal o
        }} delocal p
      }} delocal s
    }}
  }}
}}
"
    )
}

/// `recant run` of `batch` on the scalars and u-coordinates of `cases` on
/// `engine` with `args`: `shared` holds `recant_workloads::x25519::x25519` of each.
/// The output, and the program for its costs.
fn run_batch(cases: &[([u8; 32], [u8; 32])], engine: &str, args: &[&str]) -> (String, Temp) {
    let file = Temp::with("std-x25519-batch.rc", &batch(cases.len()));
    let mut sets = Vec::new();
    for (i, (k, u)) in cases.iter().enumerate() {
        for (j, (a, b)) in le_words(k).iter().zip(le_words(u)).enumerate() {
            sets.push(format!("scalars[{}]={a}", 8 * i + j));
            sets.push(format!("points[{}]={b}", 8 * i + j));
        }
    }
    let mut all = vec!["run", file.path().to_str().unwrap(), "--named"];
    all.extend(limits(engine));
    all.extend(args);
    for set in &sets {
        all.extend(["--set", set]);
    }
    let result = recant(&all);
    assert_eq!(result.code, Exit::Ok, "{args:?}: {}", result.err);
    let want: Vec<u32> = cases
        .iter()
        .flat_map(|(k, u)| le_words(&x25519::x25519(k, u)))
        .collect();
    assert_eq!(named(&result.out, "shared"), want, "{args:?}");
    (result.out, file)
}

/// RFC 7748: the two vectors of section 5.2, the iterated vector after one
/// iteration, and the public keys and shared secret of section 6.1, each
/// checked against the RFC text; then u-coordinates from `p` up and random
/// scalars and u-coordinates.
fn vectors() -> Vec<([u8; 32], [u8; 32])> {
    let rfc = [
        (
            "a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4",
            "e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c",
            "c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552",
        ),
        (
            "4b66e9d4d1b4673c5ad22691957d6af5c11b6421e0ea01d42ca4169e7918ba0d",
            "e5210f12786811d3f4b7959d0538ae2c31dbe7106fc03c3efc4cd549c715a493",
            "95cbde9476e8907d7aade45cb4b873f88b595a68799fa152e6f8f7647aac7957",
        ),
    ];
    let mut cases = Vec::new();
    for (k, u, out) in rfc {
        assert_eq!(x25519::x25519(&hex(k), &hex(u)), hex(out));
        cases.push((hex(k), hex(u)));
    }
    let nine = x25519::BASEPOINT;
    let once = "422c8e7a6227d7bca1350b3e2bb7279f7897b87bb6854b783c60e80311ae3079";
    assert_eq!(x25519::x25519(&nine, &nine), hex(once));
    cases.push((nine, nine));
    let alice = hex("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
    let bob = hex("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
    let (alice_pub, bob_pub) = (x25519::public_key(&alice), x25519::public_key(&bob));
    let alice_hex = "8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a";
    let bob_hex = "de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f";
    let shared = "4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742";
    assert_eq!((alice_pub, bob_pub), (hex(alice_hex), hex(bob_hex)));
    assert_eq!(x25519::x25519(&alice, &bob_pub), hex(shared));
    assert_eq!(x25519::x25519(&bob, &alice_pub), hex(shared));
    cases.extend([
        (alice, nine),
        (bob, nine),
        (alice, bob_pub),
        (bob, alice_pub),
    ]);
    let mut lcg = Lcg(7748);
    let bytes = |v: U256| -> [u8; 32] {
        let w: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        w.try_into().unwrap()
    };
    cases.push((lcg.bytes(), bytes(P)));
    cases.push((lcg.bytes(), bytes([P[0] + 1, P[1], P[2], P[3]])));
    cases.push(([0xFF; 32], [0xFF; 32]));
    for _ in 0..3 {
        cases.push((lcg.bytes(), lcg.bytes()));
    }
    cases
}

const STOPS: &str = "edition \"2027\"
import \"std/x25519.rc\" as lib
secret scalar: [u32; 8]
u: [u32; 8]
secret work: [u32; 28380]
fn main() {
  cant lib::x25519_work(&mut work, &scalar, &u)
}
";

/// `x25519_work` stops with SAssert on `engine` when word `at` of its work
/// is 1.
fn dirty_work_stops(at: usize, engine: &str) {
    let file = Temp::with("std-x25519-stops.rc", STOPS);
    let set = format!("work[{at}]=1");
    let mut args = vec!["run", file.path().to_str().unwrap()];
    args.extend(limits(engine));
    args.extend(["--set", &set]);
    let result = recant(&args);
    assert_ne!(result.code, Exit::Ok, "{at} {engine}: {result:?}");
    let stops: &[&str] = if engine == "both" {
        &["mir: stop SAssert", "emu: stop SAssert"]
    } else {
        &["stop SAssert"]
    };
    for stop in stops {
        assert!(result.out.contains(stop), "{at} {engine}: {result:?}");
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_stdlib_x25519_matches_recant_workloads_on_both_engines_with_and_without_opt() {
    let _budget = recant_meter_budgets::budget!();
    let cases = vectors();
    let (_, program) = run_batch(&cases, "mir", &[]);
    let (out, _) = run_batch(&[cases[0], cases[6]], "both", &["--round-trip"]);
    assert!(out.contains("engines: match"), "{out}");
    assert_eq!(out.matches("roundtrip: ok").count(), 2, "{out}");
    let mut lcg = Lcg(9728);
    check_field(&[WIDEST; 22], &[WIDEST; 22], false, &["--opt"]);
    let (x, y) = (random_digits(&mut lcg), random_digits(&mut lcg));
    check_field(&x, &y, true, &["--opt"]);
    for (x2, want) in around_p() {
        assert_eq!(finish(&x2, &["--opt"]), words(want), "{x2:?}");
    }
    dirty_work_stops(WORK - 1, "mir");
    dirty_work_stops(100, "both");
    let costs = erased(program.path().to_str().unwrap());
    for name in [
        "x25519",
        "x25519_work",
        "x25519_ladder",
        "x25519_step",
        "x25519_invert",
        "x25519_finish",
        "x25519_encode",
        "fe_mul",
        "fe_sq",
    ] {
        assert!(costs.iter().any(|(p, _)| p.contains(name)), "{name}");
    }
    assert!(costs.iter().all(|(_, bits)| *bits == 0), "{costs:?}");
}

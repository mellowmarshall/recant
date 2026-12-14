#![doc = "64-bit `/`, `%`, `/$`, `%$`, `*^` and `*^$` (#2087): random programs of them, each run on R-MIR and natively from random and edge stores, forward and then backward from the final store; both engines give one outcome, and the backward run gives the start back."]

use crate::support::{Temp, recant_native};
use std::path::PathBuf;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[(self.next() % xs.len() as u64) as usize]
    }
}

const EDGE: [u64; 10] = [
    0,
    1,
    2,
    u64::MAX,
    u64::MAX - 1,
    1 << 63,
    (1 << 63) - 1,
    1 << 32,
    (1 << 32) - 1,
    0x1234_5678_9ABC_DEF0,
];

const UNSIGNED: [&str; 9] = [
    "a / b",
    "a % b",
    "a *^ b",
    "(a / (b | 1)) + c",
    "(a % (b | 1)) * c",
    "(a *^ c) ^ (b / (c | 1))",
    "((a ^ c) / (b >> 7 | 1)) - (a *^ a)",
    "c / (a % (b | 1) | 1)",
    "(a *^ b) + (a * b) + (c % 0xFFFFFFFF00000001)",
];

const SIGNED: [&str; 7] = [
    "x /$ y",
    "x %$ y",
    "x *^$ y",
    "(x /$ (y | 1)) + (x %$ (y | 1))",
    "(x *^$ y) - (y /$ -3)",
    "((x >>$ 3) /$ (y | 1)) ^ (x *^$ x)",
    "(x %$ -9223372036854775807) *^$ y",
];

const UPDATES: [&str; 3] = ["+=", "-=", "^="];

fn program(rng: &mut Rng) -> String {
    let mut body = Vec::new();
    for k in 0..6 {
        let (target, e) = match k % 2 {
            0 => (format!("u{k}"), rng.pick(&UNSIGNED)),
            _ => (format!("s{k}"), rng.pick(&SIGNED)),
        };
        body.push(format!("  {target} {} {e}", rng.pick(&UPDATES)));
    }
    let vars = "a: u64\nb: u64\nc: u64\nx: i64\ny: i64\nu0: u64\ns1: i64\nu2: u64\ns3: i64\nu4: u64\ns5: i64\n";
    format!(
        "edition \"2027\"\n\n{vars}\nfn main() {{\n{}\n}}\n",
        body.join("\n")
    )
}

fn store(rng: &mut Rng) -> String {
    let mut words = Vec::new();
    for _ in 0..11 {
        let w = match rng.next() % 3 {
            0 => EDGE[(rng.next() % EDGE.len() as u64) as usize],
            1 => rng.next() >> (rng.next() % 64),
            _ => rng.next(),
        };
        words.extend([w as u32, (w >> 32) as u32]);
    }
    words
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

fn tmp() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("native-wide-division");
    std::fs::create_dir_all(&d).expect("the native cache directory");
    d
}

fn run(file: &str, store: &str, engine: &str, back: bool) -> String {
    let mut args = vec!["run", file, "--store", store, "--engine", engine];
    if back {
        args.push("--backward");
    }
    let r = recant_native(&args, &tmp(), None);
    r.out.trim_end().to_owned()
}

fn words(line: &str) -> Option<String> {
    let inner = line.strip_prefix('[')?.strip_suffix(']')?;
    Some(inner.split(", ").collect::<Vec<_>>().join(","))
}

#[test]
fn random_wide_division_programs_agree_on_mir_and_native_both_ways() {
    let mut rng = Rng(2087);
    let (mut finished, mut stopped) = (0, 0);
    for _ in 0..8 {
        let src = program(&mut rng);
        let file = Temp::with("wide_division.rc", &src);
        let path = file.path().to_str().expect("utf-8 path");
        for _ in 0..6 {
            let start = store(&mut rng);
            let mir = run(path, &start, "mir", false);
            let native = run(path, &start, "native", false);
            assert_eq!(mir, native, "forward from {start}:\n{src}");
            let Some(end) = words(&mir) else {
                assert!(mir.ends_with("stop SAssert"), "{mir}\n{src}");
                stopped += 1;
                continue;
            };
            for engine in ["mir", "native"] {
                let back = run(path, &end, engine, true);
                assert_eq!(
                    words(&back).as_deref(),
                    Some(start.as_str()),
                    "{engine} backward:\n{src}"
                );
            }
            finished += 1;
        }
    }
    assert!(
        finished >= 30 && stopped >= 1,
        "{finished} finished, {stopped} stopped"
    );
}

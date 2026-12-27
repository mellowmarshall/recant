//! Generated programs for the FIPS std modules `std/sha2.rc` and
//! `std/aes.rc` (#2000): a program that imports one module and declares word
//! arrays, its store layout from `recant build --stats --json`, run lines
//! whose expected stores come from `recant_workloads`, and `recant run` with
//! both engines, round trips and named results.

use crate::support::{Ran, Temp, csv, examples_dir, recant};
use recant_cli::exit::Exit;

/// The limits of one hash or cipher run: R-MIR fuel and budget, PISA-T steps.
pub const LIMITS: [&str; 6] = [
    "--fuel", "4000000", "--budget", "4000000", "--steps", "40000000",
];

/// The path of the std module `name` (`sha2.rc`, `aes.rc`).
pub fn module(name: &str) -> String {
    examples_dir()
        .join("scoped")
        .join(name)
        .to_str()
        .unwrap()
        .to_owned()
}

/// The number after `"key":` in the JSON text `out`.
pub fn field(out: &str, key: &str) -> usize {
    let tail = out
        .split(&format!("\"{key}\":"))
        .nth(1)
        .unwrap_or_else(|| panic!("{key} in {out}"));
    let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap()
}

/// The words of the line `name = [...]` that `recant run --named` prints.
pub fn named(out: &str, name: &str) -> Vec<u32> {
    let line = out
        .lines()
        .find_map(|l| l.strip_prefix(&format!("{name} = [")))
        .unwrap_or_else(|| panic!("{name} in {out}"));
    let list = line.strip_suffix(']').unwrap();
    list.split(", ").map(|w| w.parse().unwrap()).collect()
}

/// A run line's array values: `(before, after)`, one word list per array.
pub type Case = (Vec<Vec<u32>>, Vec<Vec<u32>>);

/// A program that imports a std module as `lib` and declares arrays; its
/// store is the compiler's words, the arrays in order, then local memory.
pub struct Program {
    file: Temp,
    vars: usize,
    msize: usize,
    lens: Vec<usize>,
    vectors: usize,
}

impl Program {
    /// `arrays` are `(name, element type, length)`; `body` is `main`'s.
    pub fn new(module: &str, arrays: &[(&str, &str, usize)], body: &str) -> Program {
        let imports = format!("import \"std/{module}\" as lib\n");
        Program::importing(module, &imports, arrays, body)
    }

    /// A program with the `imports` lines, in a file tagged `tag`.
    pub fn importing(
        tag: &str,
        imports: &str,
        arrays: &[(&str, &str, usize)],
        body: &str,
    ) -> Program {
        let mut source = format!("edition \"2027\"\n{imports}");
        for (name, ty, len) in arrays {
            source += &format!("{name}: [{ty}; {len}]\n");
        }
        source += &format!("fn main() {{\n{body}\n}}\n");
        let file = Temp::with(tag, &source);
        let path = file.path().to_str().unwrap();
        let stats = recant(&["build", path, "--stats", "--json"]);
        assert_eq!(stats.code, Exit::Ok, "{source}\n{stats:?}");
        let words = |ty: &str| if ty.ends_with("64") { 2 } else { 1 };
        Program {
            vars: field(&stats.out, "vars"),
            msize: field(&stats.out, "msize"),
            lens: arrays.iter().map(|a| a.2 * words(a.1)).collect(),
            file,
            vectors: 0,
        }
    }

    /// The arrays of the R-MIR end store that `recant run` printed in `out`,
    /// one word list per array as [`Program::store`] takes them.
    pub fn arrays(&self, out: &str) -> Vec<Vec<u32>> {
        let line = out
            .lines()
            .find_map(|l| l.strip_prefix("mir: ["))
            .unwrap_or_else(|| panic!("no R-MIR store in {out}"));
        let words: Vec<u32> = line
            .trim_end_matches(']')
            .split(", ")
            .map(|w| w.parse().unwrap())
            .collect();
        let mut at = self.vars;
        self.lens
            .iter()
            .map(|&n| {
                at += n;
                words[at - n..at].to_vec()
            })
            .collect()
    }

    /// Its path.
    pub fn path(&self) -> &str {
        self.file.path().to_str().unwrap()
    }

    /// The whole store with each array's words (two, low word first, for a
    /// 64-bit element); local memory is zero.
    pub fn store(&self, arrays: &[Vec<u32>]) -> Vec<u32> {
        let mut all = vec![0; self.vars];
        for (words, len) in arrays.iter().zip(&self.lens) {
            assert_eq!(words.len(), *len);
            all.extend(words);
        }
        all.resize(self.vars + self.msize, 0);
        all
    }

    /// Append one run line for each case.
    pub fn expect(&mut self, cases: &[Case]) {
        let mut source = std::fs::read_to_string(self.file.path()).unwrap();
        for (before, after) in cases {
            source += &format!(
                "// run: {:?} -> {:?} with fuel 4000000 with budget 4000000\n",
                self.store(before),
                self.store(after)
            );
        }
        std::fs::write(self.file.path(), source).unwrap();
        self.vectors += cases.len();
    }

    /// `recant test` runs every run line forward and backward on R-MIR and
    /// PISA-T, without and with `--opt`.
    pub fn verify(&self) {
        let n = self.vectors;
        for opt in [None, Some("--opt")] {
            let mut args = vec!["test", self.path(), "--engine", "both"];
            args.extend(opt);
            let result = recant(&args);
            assert_eq!(result.code, Exit::Ok, "{result:?}");
            let passed = format!("{n}/{n} vectors passed (0 failed)");
            assert!(result.out.contains(&passed), "{result:?}");
        }
    }

    /// `recant run` from the arrays `start` on both engines with `extra` flags.
    pub fn run(&self, start: &[Vec<u32>], extra: &[&str]) -> Ran {
        let store = csv(&self.store(start));
        let mut args = vec!["run", self.path(), "--store", &store, "--engine", "both"];
        args.extend(LIMITS);
        args.extend(extra);
        recant(&args)
    }

    /// The named results of a run from `start` with `extra` flags that ends
    /// on both engines with equal stores.
    pub fn named_run(&self, start: &[Vec<u32>], extra: &[&str]) -> String {
        let mut args = vec!["--named"];
        args.extend(extra);
        let result = self.run(start, &args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert!(result.out.contains("engines: match"), "{result:?}");
        result.out
    }

    /// The named results of a run from `start` with `extra` flags whose
    /// round trip restores `start` on both engines.
    pub fn round_trip(&self, start: &[Vec<u32>], extra: &[&str]) -> String {
        let mut args = vec!["--round-trip"];
        args.extend(extra);
        let out = self.named_run(start, &args);
        assert_eq!(out.matches("roundtrip: ok").count(), 2, "{out}");
        out
    }

    /// Both engines stop with `stop` from `start` with `extra` flags.
    pub fn stops(&self, start: &[Vec<u32>], extra: &[&str], stop: &str) {
        let result = self.run(start, extra);
        assert_ne!(result.code, Exit::Ok, "{result:?}");
        assert!(
            result.out.contains(&format!("mir: stop {stop}")),
            "{result:?}"
        );
        assert!(
            result.out.contains(&format!("emu: stop {stop}")),
            "{result:?}"
        );
    }
}

/// The erased bits of each procedure that `recant cost --json` names in
/// `path`, by name.
pub fn erased(path: &str) -> Vec<(String, usize)> {
    let cost = recant(&["cost", path, "--json"]);
    assert_eq!(cost.code, Exit::Ok, "{cost:?}");
    cost.out
        .split("{\"name\":\"")
        .skip(1)
        .map(|p| {
            let name = p.split('"').next().unwrap().to_owned();
            (name, field(p, "erased_bits"))
        })
        .collect()
}

#[test]
fn stdlib_fips_modules_are_canonical_lint_clean_and_documented() {
    let (sha, aes) = (module("sha2.rc"), module("aes.rc"));
    let result = recant(&["fmt", "--check", &sha, &aes]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let result = recant(&["lint", &sha, &aes]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(
        result.out.contains("2 files, 0 unfixed lints"),
        "{result:?}"
    );
    let procedures: [(&str, &[&str]); 2] = [
        (
            &sha,
            &[
                "sha256_schedule",
                "sha256_round",
                "sha256_compress",
                "sha256_block",
            ],
        ),
        (
            &aes,
            &[
                "aes128_key_step",
                "aes128_expand_key",
                "aes128_encrypt_block",
                "aes128_decrypt_block",
            ],
        ),
    ];
    for (path, names) in procedures {
        let docs = recant(&["doc", path, "--json"]);
        assert_eq!(docs.code, Exit::Ok, "{docs:?}");
        assert!(docs.out.contains("with zero erasure"), "{docs:?}");
        for name in names {
            assert!(docs.out.contains(&format!("\"{name}\"")), "{name} missing");
        }
        assert!(
            docs.out.matches("erased_bits").count() >= names.len(),
            "{docs:?}"
        );
    }
}

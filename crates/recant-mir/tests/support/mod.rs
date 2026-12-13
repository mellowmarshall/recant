//! What the R-MIR tests share: the examples with their run lines, a
//! deterministic generator of well-formed programs, and the conversion of
//! an interpreter result to a run-line outcome.

use recant_ast::runs::{Outcome, Run, runs};
use recant_mir::interp::Stop;
use std::path::{Path, PathBuf};

/// An example of spec/lang/examples.
pub struct Example {
    /// The file name.
    pub file: String,
    /// Its path on disk.
    pub path: PathBuf,
    /// Its source.
    pub src: String,
    /// Its run lines.
    pub runs: Vec<Run>,
}

/// Every example of spec/lang/examples, sorted by file name.
pub fn examples() -> Vec<Example> {
    read("")
}

/// The examples of spec/lang/examples/memory: the data memory, park and
/// burn statements (#315), which R-MIR runs and the backend compiles
/// (#329).
#[allow(dead_code)]
pub fn memory_examples() -> Vec<Example> {
    read("memory")
}

/// The examples of spec/lang/examples/scoped: derived forms (`local`/`delocal`,
/// counted `for`, `~`).
#[allow(dead_code)]
pub fn scoped_examples() -> Vec<Example> {
    read("scoped")
}

/// [`examples`], [`memory_examples`], and [`scoped_examples`].
#[allow(dead_code)]
pub fn all_examples() -> Vec<Example> {
    let mut all = examples();
    all.extend(memory_examples());
    all.extend(scoped_examples());
    all
}

/// The examples of directory `sub` of spec/lang/examples.
fn read(sub: &str) -> Vec<Example> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/examples")
        .join(sub);
    let mut out: Vec<Example> = std::fs::read_dir(&dir)
        .expect("spec/lang/examples exists")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rc"))
        .map(|p| {
            let file = p
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut src = std::fs::read_to_string(&p).expect("readable");
            let runs = runs(&src).unwrap_or_else(|e| panic!("{file}: {e}"));
            let runs = filled(&p, &src, runs);
            if let Err(ds) = recant_syntax::parse_file_checked(&p, &src)
                && ds.iter().all(|d| d.code == recant_ast::diag::Code::NoMain)
            {
                assert!(runs.is_empty(), "{file}: a runnable example needs main");
                assert!(recant_syntax::edition::is_modern(
                    &recant_syntax::lexer::lex(&src).tokens
                ));
                src.push_str("\nfn main() {}\n");
            }
            Example {
                file,
                path: p,
                src,
                runs,
            }
        })
        .collect();
    out.sort_by(|a, b| a.file.cmp(&b.file));
    assert!(out.len() >= 4, "the examples are there: {}", out.len());
    out
}

/// `runs` with their stores filled to the declared data memory of the
/// program at `path` (#2012), or as they are when it does not lower.
fn filled(path: &Path, src: &str, runs: Vec<Run>) -> Vec<Run> {
    let Ok(c) = recant_syntax::contracts::parse_file(path, src) else {
        return runs;
    };
    let Ok((m, _)) = recant_mir::lower::lower_contracted(&c) else {
        return runs;
    };
    let memory = m.declared_memory(&c.arrays);
    (runs.iter())
        .map(|r| (r.filled(&m.vars, memory)).unwrap_or_else(|e| panic!("{path:?}: {e}")))
        .collect()
}

/// An interpreter result as a run-line outcome.
pub fn outcome(r: Result<Vec<u32>, Stop>) -> Outcome {
    match r {
        Ok(s) => Outcome::Ok(s),
        Err(why) => Outcome::Stop(why.name().to_string()),
    }
}

/// A generated program with the runs to make of it.
pub struct Case {
    /// The program, in Recant syntax.
    pub src: String,
    /// The fuel.
    pub fuel: u32,
    /// The iteration budget.
    pub budget: u32,
    /// The store for the forward run.
    pub start: Vec<u32>,
    /// Another store, for a backward run.
    pub other: Vec<u32>,
}

/// splitmix64: a small deterministic generator.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number in `0..n`.
    fn below(&mut self, n: u32) -> u32 {
        (self.next() % u64::from(n.max(1))) as u32
    }

    fn chance(&mut self, percent: u32) -> bool {
        self.below(100) < percent
    }

    /// A word: mostly small, so conditions and assertions are often true.
    fn word(&mut self) -> u32 {
        if self.chance(80) {
            self.below(5)
        } else {
            self.next() as u32
        }
    }
}

/// The words of a generated program's data memory (with [`Gen::mem`]).
const MEM_WORDS: u32 = 4;

/// The program generator.
struct Gen {
    rng: Rng,
    vars: usize,
    procs: usize,
    /// Also memory, park and burn statements, and a data memory of
    /// [`MEM_WORDS`] words in each store.
    mem: bool,
    /// The variable parked last, which memory statements pick often, so a
    /// parked operand meets an address past the end (SParked must come
    /// before SMem).
    parked: Option<String>,
    /// Parks mostly as `park x; body; wake x` in one mode, so the park-flag
    /// check (`recant_mir::park`) accepts many of the programs.
    paired: bool,
}

impl Gen {
    fn var(&mut self) -> String {
        format!("v{}", self.rng.below(self.vars as u32))
    }

    /// An expression that does not read variable `avoid`.
    fn expr(&mut self, avoid: Option<&str>, depth: u32) -> String {
        if depth == 0 || self.rng.chance(40) {
            let v = self.var();
            return match self.rng.chance(50) || avoid == Some(v.as_str()) {
                true => self.rng.word().to_string(),
                false => v,
            };
        }
        let a = self.expr(avoid, depth - 1);
        match self.rng.below(11) {
            8 => format!("!{a}"),
            9 => format!("({a} << {})", self.rng.below(40)),
            10 => format!("({a} >> {})", self.rng.below(40)),
            k => {
                let op = ["+", "-", "^", "&", "|", "==", "<", "*"][k as usize];
                format!("({a} {op} {})", self.expr(avoid, depth - 1))
            }
        }
    }

    /// A condition or assertion: often a comparison with a small number.
    fn cond(&mut self) -> String {
        if self.rng.chance(70) {
            let op = if self.rng.chance(70) { "==" } else { "<" };
            format!("{} {op} {}", self.var(), self.rng.below(4))
        } else {
            self.expr(None, 2)
        }
    }

    fn body(&mut self, depth: u32) -> String {
        let n = 1 + self.rng.below(3);
        let stmts: Vec<String> = (0..n).map(|_| self.stmt(depth)).collect();
        stmts.join(";\n")
    }

    /// A memory, park or burn statement: an address is mostly in range
    /// (a small word, or a variable that often holds one), parks and
    /// wakes pick their mode at random, so every stop of R-MEM, R-PARK and
    /// R-HORIZON occurs.
    fn mem_stmt(&mut self, depth: u32) -> String {
        if self.paired {
            return self.paired_stmt(depth);
        }
        let x = match (self.parked.clone(), self.rng.chance(50)) {
            (Some(p), true) => p,
            _ => self.var(),
        };
        match self.rng.below(8) {
            0..=2 => {
                let op = ["<=>", "^="][self.rng.below(2) as usize];
                // msize itself often: the first address past the end
                let a = match self.rng.below(10) {
                    0..=3 => MEM_WORDS.to_string(),
                    4..=6 => self.rng.below(MEM_WORDS).to_string(),
                    _ => self.expr(Some(&x), 1),
                };
                format!("{x} {op} m[{a}]")
            }
            3 | 4 => {
                self.parked = Some(x.clone());
                format!("{} {x}", ["park", "parkz"][self.rng.below(2) as usize])
            }
            5 | 6 => format!("{} {x}", ["wake", "wakez"][self.rng.below(2) as usize]),
            _ => format!("burn {x}"),
        }
    }

    /// With [`Gen::paired`]: a memory statement, `park x; body; wake x`
    /// in one mode (`parkz` after a `burn`, so the word is 0 and `SNull`
    /// does not hide the body),
    /// a lone park or wake (so a procedure can end with a parked variable
    /// for its caller), or a burn.
    fn paired_stmt(&mut self, depth: u32) -> String {
        let x = self.var();
        match self.rng.below(10) {
            0..=2 => {
                let op = ["<=>", "^="][self.rng.below(2) as usize];
                let a = self.rng.below(MEM_WORDS + 1);
                format!("{x} {op} m[{a}]")
            }
            3..=6 if depth < 3 => {
                let z = self.rng.chance(40);
                let body = self.body(depth + 1);
                match z {
                    true => format!("burn {x};\nparkz {x};\n{body};\nwakez {x}"),
                    false => format!("park {x};\n{body};\nwake {x}"),
                }
            }
            7 => format!("{} {x}", ["park", "parkz"][self.rng.below(2) as usize]),
            8 => format!("{} {x}", ["wake", "wakez"][self.rng.below(2) as usize]),
            _ => format!("burn {x}"),
        }
    }

    fn stmt(&mut self, depth: u32) -> String {
        if self.mem && self.rng.chance(30) {
            return self.mem_stmt(depth);
        }
        let nested = depth < 3;
        match self.rng.below(100) {
            0..=39 => {
                let x = self.var();
                let op = ["+=", "-=", "^=", "rotl=", "rotr="][self.rng.below(5) as usize];
                format!("{x} {op} {}", self.expr(Some(&x), 2))
            }
            40..=49 if self.vars > 1 => {
                let x = self.rng.below(self.vars as u32);
                let y = (x + 1 + self.rng.below(self.vars as u32 - 1)) % self.vars as u32;
                format!("v{x} <=> v{y}")
            }
            50..=64 if nested => {
                let c = self.cond();
                let d = if self.rng.chance(50) {
                    c.clone()
                } else {
                    self.cond()
                };
                let (t, f) = (self.body(depth + 1), self.body(depth + 1));
                format!("if {c} then\n{t}\nelse\n{f}\nfi {d}")
            }
            65..=79 if nested => {
                let (b, r) = (self.body(depth + 1), self.body(depth + 1));
                if self.rng.chance(60) {
                    // a counting loop, which often runs a few times, then
                    // the counter's reset, so an enclosing loop or a second
                    // call can run it again
                    let c = self.var();
                    let k = 1 + self.rng.below(5);
                    format!(
                        "from {c} == 0 do\n{c} += 1;\n{b}\nloop\n{r}\nuntil {c} == {k};\n{c} -= {k}"
                    )
                } else {
                    let (a, c) = (self.cond(), self.cond());
                    format!("from {a} do\n{b}\nloop\n{r}\nuntil {c}")
                }
            }
            80..=94 if self.procs > 0 => {
                let word = if self.rng.chance(60) {
                    "call"
                } else {
                    "uncall"
                };
                format!("{word} p{}", self.rng.below(self.procs as u32))
            }
            _ => String::from("skip"),
        }
    }

    fn program(&mut self) -> String {
        let names: Vec<String> = (0..self.vars).map(|i| format!("v{i}")).collect();
        let mut src = names.join(" ") + "\n";
        for p in 0..self.procs {
            src += &format!("\nprocedure p{p}\n{}\n", self.body(1));
        }
        src + &format!("\nprocedure main\n{}\n", self.body(0))
    }

    fn store(&mut self) -> Vec<u32> {
        let words = self.vars + if self.mem { MEM_WORDS as usize } else { 0 };
        (0..words).map(|_| self.rng.word()).collect()
    }
}

/// `count` generated programs from `seed`: 2 to 4 variables, up to 3
/// procedures (which may call each other and themselves), nested `if`s and
/// loops, fuel 0 to 5 and budget 0 to 4, so every stop occurs.
pub fn programs(seed: u64, count: usize) -> Vec<Case> {
    generate(seed, count, false, false)
}

/// [`programs`] that also exchange and xor with a data memory, park, wake
/// and burn (each store holds the memory after its variables).
#[allow(dead_code)]
pub fn memory_programs(seed: u64, count: usize) -> Vec<Case> {
    generate(seed, count, true, false)
}

/// [`memory_programs`] whose parks are mostly paired with a wake in the
/// same mode around a body ([`Gen::paired`]).
#[allow(dead_code)]
pub fn park_programs(seed: u64, count: usize) -> Vec<Case> {
    generate(seed, count, true, true)
}

fn generate(seed: u64, count: usize, mem: bool, paired: bool) -> Vec<Case> {
    let mut rng = Rng(seed);
    (0..count)
        .map(|_| {
            let vars = 2 + rng.below(3) as usize;
            let procs = rng.below(4) as usize;
            let mut g = Gen {
                rng: Rng(rng.next()),
                vars,
                procs,
                mem,
                parked: None,
                paired,
            };
            let src = g.program();
            Case {
                src,
                fuel: g.rng.below(6),
                budget: g.rng.below(5),
                start: g.store(),
                other: g.store(),
            }
        })
        .collect()
}

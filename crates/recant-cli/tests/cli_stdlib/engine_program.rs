use crate::support::Temp;
use recant_backend::{Compiled, exec::Outcome};
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::{Stop, run};
use recant_mir::ir::{Dir, FlagOp, Instr};
use recant_mir::wf::{Checked, check};

const FUEL: u32 = 100_000_000;
const STEPS: u64 = 2_000_000_000;

pub struct EngineProgram {
    mir: Checked<'static>,
    pisa: Compiled,
    lens: Vec<usize>,
    vars: usize,
    words: usize,
}

impl EngineProgram {
    pub fn new(imports: &str, arrays: &[(&str, &str, usize)], body: &str) -> Self {
        let mut source = format!("edition \"2027\"\n{imports}");
        for (name, ty, len) in arrays {
            source += &format!("{name}: [{ty}; {len}]\n");
        }
        source += &format!("fn main() {{\n{body}\n}}\n");
        let file = Temp::with("engine-program.rc", &source);
        let parsed = recant_syntax::contracts::parse_file(file.path(), &source)
            .unwrap_or_else(|d| panic!("{source}\n{d:?}"));
        let words = recant_ast::contracts::declared_words(&parsed.arrays).unwrap_or(0);
        let module = recant_mir::lower::lower_contracted(&parsed).unwrap().0;
        let mir = check(Box::leak(Box::new(module))).unwrap();
        let has_burn = mir
            .module()
            .procs
            .iter()
            .chain([&mir.module().main])
            .flat_map(|p| &p.blocks)
            .flat_map(|b| &b.body)
            .any(|i| {
                matches!(
                    i,
                    Instr::Flag {
                        op: FlagOp::Burn | FlagOp::Unburn,
                        ..
                    }
                )
            });
        assert!(!has_burn, "expected zero erasure:\n{source}");
        let pisa = recant_backend::compile_mem(&mir, words).unwrap();
        let width = |ty: &str| if ty.ends_with("64") { 2 } else { 1 };
        EngineProgram {
            mir,
            pisa,
            lens: arrays.iter().map(|a| a.2 * width(a.1)).collect(),
            vars: parsed.program.vars.len(),
            words: words as usize,
        }
    }

    fn store(&self, arrays: &[&[u32]]) -> Vec<u32> {
        assert_eq!(arrays.len(), self.lens.len());
        let mut all = vec![0; self.vars];
        for (words, len) in arrays.iter().zip(&self.lens) {
            assert!(words.len() <= *len);
            all.extend(*words);
            all.resize(all.len() + len - words.len(), 0);
        }
        all.resize(self.vars + self.words, 0);
        all
    }

    pub fn round_trip(&self, arrays: &[&[u32]]) -> Vec<Vec<u32>> {
        let start = self.store(arrays);
        let end = run(&self.mir, Dir::Forward, FUEL, FUEL, &start).unwrap();
        let back = run(&self.mir, Dir::Backward, FUEL, FUEL, &end).unwrap();
        assert!(back == start, "R-MIR round trip");
        for (from, to, dir) in [
            (&start, &end, EmuDir::Forward),
            (&end, &start, EmuDir::Backward),
        ] {
            let Outcome::Done(got) = self.pisa.run(self.pisa.load(from, dir), STEPS) else {
                panic!("PISA-T stops {dir:?}")
            };
            assert!(got == *to, "PISA-T differs from R-MIR {dir:?}");
        }
        assert!(end[..self.vars].iter().all(|&w| w == 0));
        let mut rest = &end[self.vars..];
        let arrays = self
            .lens
            .iter()
            .map(|&len| {
                let (words, tail) = rest.split_at(len);
                rest = tail;
                words.to_vec()
            })
            .collect();
        assert!(rest.iter().all(|&w| w == 0));
        arrays
    }

    pub fn stops_assert(&self, arrays: &[&[u32]]) {
        let start = self.store(arrays);
        for (dir, emu_dir) in [
            (Dir::Forward, EmuDir::Forward),
            (Dir::Backward, EmuDir::Backward),
        ] {
            assert_eq!(
                run(&self.mir, dir, FUEL, FUEL, &start),
                Err(Stop::Assert),
                "R-MIR did not stop with Assert ({dir:?})"
            );
            let got = self.pisa.run(self.pisa.load(&start, emu_dir), STEPS);
            assert!(
                matches!(got, Outcome::Assert(_)),
                "PISA-T did not stop with Assert ({emu_dir:?})"
            );
        }
    }
}

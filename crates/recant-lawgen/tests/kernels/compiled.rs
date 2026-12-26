#![doc = "Compiled by the core-model integration suite, which owns the compiler,
emulator and pipeline dependencies. The generator itself needs only std."]

#[path = "../../src/kernels.rs"]
mod kernels;
#[path = "../../src/pipeline.rs"]
pub(crate) mod pipeline;
#[path = "../../src/smt_laws.rs"]
pub(crate) mod smt_laws;
#[path = "../../src/smt_laws_hazards.rs"]
mod smt_laws_hazards;

use crate::support::timing;
use kernels::{Kernel, Stop};
use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_core_model::lockstep::there_and_back;
use recant_core_model::pipeline::UnFetch;
use recant_emu::machine::{Dir, Trap};
use recant_mir::cost::{self, Events};
use recant_mir::interp::{self, Ran, State};
use recant_mir::ir;
use recant_mir::wf::{self, Checked};

const LIMIT: u64 = 100_000;

fn interpret(
    checked: &Checked<'_>,
    bound: Events,
    dir: ir::Dir,
    start: &[u32],
) -> Result<Vec<u32>, interp::Stop> {
    let state = State::flat(checked.module().vars.len(), start).unwrap();
    let mut actual = Events::default();
    let result = interp::run_seen(checked, dir, 70, 0, state, |step| {
        actual = actual.plus(match step.ran {
            Ran::Instr(i) => Events::of(i),
            Ran::End(_) => Events::end(),
        });
    });
    assert!(actual.within(bound), "{actual:?} exceeds {bound:?}");
    assert!(actual.steps() > 0);
    result.map(|s| s.words())
}

fn stopped(compiled: &Compiled, start: &[u32], stop: Stop, dir: Dir) {
    let machine = compiled.load(start, dir);
    let result = compiled.run(machine, LIMIT);
    let at = match (stop, result) {
        (Stop::Memory, Outcome::Trap(Trap::TMem, m)) => {
            assert_eq!(compiled.core_stop(Trap::TMem, &m), Some(interp::Stop::Mem));
            m
        }
        (Stop::Array | Stop::Frame | Stop::Ancilla, Outcome::Assert(m)) => m,
        (want, got) => panic!("expected {want:?}, got {got:?}"),
    };
    if matches!(stop, Stop::Memory | Stop::Array) {
        assert_eq!(compiled.store(&at), start, "guard must precede the access");
        assert!(
            at.mem[compiled.layout.msize() as usize..]
                .iter()
                .all(|w| *w == 0)
        );
    }
    if stop == Stop::Frame {
        let frame = &at.mem[..compiled.layout.msize() as usize];
        assert_eq!(frame, (2..=65).rev().collect::<Vec<_>>());
        assert_eq!(at.mem[frame.len()], 0);
    }
}

fn check_kernel(kernel: &Kernel) {
    let parsed = recant_syntax::contracts::parse(&kernel.source).expect("parse and check");
    let (module, _) = recant_mir::lower::lower_contracted(&parsed).expect("lower");
    let checked = wf::check(&module).expect("well formed");
    if !parsed.arrays.is_empty() {
        assert_eq!(
            module.declared_memory(&parsed.arrays),
            kernel.memory_words as usize
        );
    }
    let bound = cost::infer(&module).main.expect("bounded kernel");
    assert_eq!(bound.0[cost::class("erased_bits").unwrap()], 0);
    let compiled = recant_backend::compile_mem(&checked, kernel.memory_words).expect("compile");
    let n = module.vars.len();
    for case in &kernel.cases {
        let start = &case.start;
        assert_eq!(
            start.len(),
            n + kernel.memory_words as usize,
            "{}",
            kernel.source
        );
        let forward = interpret(&checked, bound, ir::Dir::Forward, start);
        let machine = compiled.load(start, Dir::Forward);
        let lock =
            there_and_back(timing(), UnFetch::Carried, vec![machine.clone()], LIMIT).unwrap();
        assert_eq!(lock.tank[1].burns, 0);
        match &case.expected {
            Ok(end) => {
                assert_eq!(forward.as_ref(), Ok(end), "{}", kernel.source);
                assert!(end[parsed.declared..n].iter().all(|w| *w == 0));
                assert_eq!(compiled.run(machine, LIMIT), Outcome::Done(end.clone()));
                assert_eq!(
                    lock.legs[0].map(|leg| leg.trap),
                    [Some(Trap::THalt), Some(Trap::TPc)]
                );
                assert_eq!(
                    interpret(&checked, bound, ir::Dir::Backward, end).as_ref(),
                    Ok(start)
                );
                assert_eq!(
                    compiled.run(compiled.load(end, Dir::Backward), LIMIT),
                    Outcome::Done(start.clone())
                );
            }
            Err(stop) => {
                let (reason, trap) = match stop {
                    Stop::Memory => (interp::Stop::Mem, Trap::TMem),
                    Stop::Array | Stop::Frame | Stop::Ancilla => {
                        (interp::Stop::Assert, Trap::TCome)
                    }
                };
                assert_eq!(forward, Err(reason), "{}", kernel.source);
                assert_eq!(lock.legs[0][0].trap, Some(trap));
                stopped(&compiled, start, *stop, Dir::Forward);
                if matches!(stop, Stop::Memory | Stop::Array) {
                    assert_eq!(lock.emu_mem, 0);
                    assert_eq!(lock.events.mem_accesses, 0);
                    assert_eq!(
                        interpret(&checked, bound, ir::Dir::Backward, start),
                        Err(reason)
                    );
                    stopped(&compiled, start, *stop, Dir::Backward);
                }
            }
        }
    }
}

#[test]
fn generated_laws_agree_with_mir_emulator_and_lockstep() {
    for kernel in kernels::generate() {
        check_kernel(&kernel);
    }
}

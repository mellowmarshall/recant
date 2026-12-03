#![doc = "Shared borrow execution on R-MIR and PISA-T."]

use recant_backend::{compile, exec::Outcome};
use recant_emu::machine::Dir as EmuDir;
use recant_mir::{interp, ir::Dir, lower, park, wf};

#[test]
fn shared_aliases_survive_nested_specialization_and_execute_in_both_directions() {
    let source = "u32 x\nu32 out
        procedure shared(&u32 a, &u32 b, &mut u32 c) c += a * b + x
        procedure forward(&u32 a, &mut u32 c) call shared(&a, &a, &mut c)
        procedure main call forward(&x, &mut out); park x; wake x";
    let source = recant_syntax::contracts::parse(source).unwrap();
    let (module, _) = lower::lower_contracted(&source).unwrap();
    let checked = wf::check(&module).unwrap();
    park::check(&checked).unwrap();
    let native = compile(&checked).unwrap();
    let x = 0x8123_4567_u32;
    let init = [x, 17];
    let end = [x, x.wrapping_mul(x).wrapping_add(x).wrapping_add(17)];
    for (mir, emu, start, want) in [
        (Dir::Forward, EmuDir::Forward, init, end),
        (Dir::Backward, EmuDir::Backward, end, init),
    ] {
        assert_eq!(interp::run(&checked, mir, 24, 24, &start).unwrap(), want);
        let Outcome::Done(words) = native.run(native.load(&start, emu), 100_000) else {
            panic!("PISA-T stopped in {dir:?}", dir = emu);
        };
        assert_eq!(words, want);
    }
}

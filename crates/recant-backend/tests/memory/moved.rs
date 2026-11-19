//! Code moved across a statement that stops (#332): the stop code stays
//! the same, but a variable at the stop is not R-MIR's before the stopping
//! statement, which the effect check sees ([`super::effect::kept`]). Each
//! case's real code passes; the moved code is caught. R6 is a control that
//! pins the swap's value-to-variable mapping (`a <=> b; wake c`).

use super::{Built, build, module};
use recant_mir::interp::{State, Stop};
use recant_mir::ir::Dir;

/// `b`'s code with `asm` in place of its assembly text.
fn moved<'m>(b: &Built<'m>, name: &str, asm: String) -> Built<'m> {
    assert_ne!(asm, b.p.asm, "{name}: the edit changes the code");
    let program = recant_emu::asm::assemble(&asm).expect("assembles");
    Built {
        name: name.to_string(),
        c: b.c.clone(),
        p: recant_backend::Compiled {
            asm,
            program,
            ..b.p.clone()
        },
    }
}

/// `b` from `s` forward stops as `want` on its real code, and the code
/// `asm` is caught by the effect check.
fn caught(b: &Built<'_>, s: &State, want: Stop, name: &str, asm: String) {
    assert_eq!(
        b.agrees(s, Dir::Forward),
        Err(want),
        "{name}: the real code"
    );
    let m = moved(b, name, asm);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| m.agrees(s, Dir::Forward)));
    let why = r.expect_err(name);
    let msg = why.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(
        msg.contains("not R-MIR's before the stopping statement"),
        "{name}: {msg}"
    );
}

/// The lines `x` and `y` of `asm` swapped.
fn swapped(asm: &str, x: &str, y: &str) -> String {
    asm.replace(x, "@X\n").replace(y, x).replace("@X\n", y)
}

/// R0: `a += 1` above `wake b` (b live: the wake stops).
#[test]
fn r0_an_update_above_a_wake_of_another_variable() {
    let m = module("r0", "a b\nprocedure main\n  wake b;\n  a += 1");
    let b = build("r0", &m, 0);
    let s = State::flat(2, &[3, 4]).expect("a store");
    let asm = swapped(&b.p.asm, "    WAKE r2\n", "    ADDI r1, 1\n");
    caught(&b, &s, Stop::Parked, "r0", asm);
}

/// R1: `a += 1` above `wake a`: a flag step that stops writes nothing.
#[test]
fn r1_an_update_above_a_wake_of_the_same_variable() {
    let m = module("r1", "a\nprocedure main\n  wake a;\n  a += 1");
    let b = build("r1", &m, 0);
    let s = State::flat(1, &[3]).expect("a store");
    let asm = swapped(&b.p.asm, "    WAKE r1\n", "    ADDI r1, 1\n");
    caught(&b, &s, Stop::Parked, "r1", asm);
}

/// R2: `a += 1` above `a += b` with `b` parked: an update that stops
/// writes nothing, its own variable included.
#[test]
fn r2_an_update_above_an_update_that_stops() {
    let m = module("r2", "a b\nprocedure main\n  a += b;\n  a += 1");
    let b = build("r2", &m, 0);
    let mut s = State::flat(2, &[3, 4]).expect("a store");
    s.vars[1].park = Some(false);
    let asm = swapped(&b.p.asm, "    ADD r1, r2\n", "    ADDI r1, 1\n");
    caught(&b, &s, Stop::Parked, "r2", asm);
}

/// R3: `a += 1` above `call f`, where `f` only wakes `b` and stops: `a` is
/// outside `f`'s footprint.
#[test]
fn r3_an_update_above_a_call_that_stops_in_its_callee() {
    let src = "a b\nprocedure f\n  wake b\nprocedure main\n  call f;\n  a += 1";
    let m = module("r3", src);
    let b = build("r3", &m, 0);
    let s = State::flat(2, &[3, 4]).expect("a store");
    let asm = b.p.asm.replacen("    ADDI r1, 1\n", "", 1).replacen(
        "main_b0:\n",
        "main_b0:\n    ADDI r1, 1\n",
        1,
    );
    caught(&b, &s, Stop::Parked, "r3", asm);
}

/// R4 and R5: in a spilled layout (30 variables), `v29 += 1` (its frame
/// word's five lines) and `v3 += 1` (a register) above `wake v0`.
#[test]
fn r4_r5_a_spilled_and_a_register_update_above_a_wake() {
    let names: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let words: Vec<u32> = (0..30).map(|i| 100 + i).collect();
    let s = State::flat(30, &words).expect("a store");
    let pin = "if 1 == 2 then from 1 == 1 do v0 += v1; v2 += v3; v4 += v5; v6 += v7; v8 += v9; v10 += v11; v12 += v13; v14 += v15; v16 += v17; v18 += v19; v20 += 1 loop skip until 1 == 1 else skip fi 1 == 2";
    let src = format!(
        "{}\nprocedure main\n  wake v0;\n  v29 += 1;\n  {pin}",
        names.join(" ")
    );
    let m = module("r4", &src);
    let b = build("r4", &m, 0);
    let seq = "    XORI r29, 9\n    EXCH r23, [r29]\n    ADDI r23, 1\n    EXCH r23, [r29]\n    XORI r29, 9\n";
    assert!(
        b.p.asm.contains(seq),
        "v29 is spilled to word 9\n{}",
        b.p.asm
    );
    let asm =
        b.p.asm
            .replacen(seq, "", 1)
            .replacen("    WAKE r1\n", &format!("{seq}    WAKE r1\n"), 1);
    caught(&b, &s, Stop::Parked, "r4", asm);
    let src = format!("{}\nprocedure main\n  wake v0;\n  v3 += 1", names.join(" "));
    let m = module("r5", &src);
    let b = build("r5", &m, 0);
    let asm = b.p.asm.replacen("    ADDI r4, 1\n", "", 1).replacen(
        "    WAKE r1\n",
        "    ADDI r4, 1\n    WAKE r1\n",
        1,
    );
    caught(&b, &s, Stop::Parked, "r5", asm);
}

/// R6: a stop after a swap: the real code passes, so the swap's new
/// values have their variables right (`dst.k` that of `src.k`). Backward,
/// the inverse of `wake c` parks `c`, then the swap: the run ends and
/// agrees too.
#[test]
fn r6_a_stop_after_a_swap() {
    let m = module("r6", "a b c\nprocedure main\n  a <=> b;\n  wake c");
    let b = build("r6", &m, 0);
    let s = State::flat(3, &[3, 4, 5]).expect("a store");
    assert_eq!(b.agrees(&s, Dir::Forward), Err(Stop::Parked));
    assert!(b.agrees(&s, Dir::Backward).is_ok());
}

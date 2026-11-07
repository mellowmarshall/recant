//! The decoded table (`recant_emu::code`, #282): a run that fetches from
//! the table takes exactly the steps of a run that decodes each word
//! (`run_seen`), on every opcode, canonical words and not, from machine
//! states that reach every operand check: parked registers, registers past
//! the file, any BR, either direction. A table of other words is not used.

use recant_emu::code::Code;
use recant_emu::encoding::{decode_raw, encode};
use recant_emu::machine::{Dir, Machine, Res};
use recant_emu::step::{run_code, run_seen};

/// splitmix64, as 32-bit words.
fn next(s: &mut u64) -> u32 {
    *s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *s;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (z ^ (z >> 31)) as u32
}

/// A word with opcode `op`: the canonical encoding of its fields three
/// times in four, else the raw word (reserved bits set, mostly illegal).
fn word(s: &mut u64, op: u32) -> u32 {
    let raw = (op << 26) | (next(s) & 0x03ff_ffff);
    match next(s) % 4 {
        0 => raw,
        _ => encode(decode_raw(raw)),
    }
}

/// A machine for `prog` with few registers (so some operands are past
/// the file), words that are small data addresses or anything, park
/// flags of every kind, BR 0 or a small offset, any PC and direction.
fn machine(s: &mut u64, prog: Vec<u32>) -> Machine {
    let len = prog.len() as u32;
    let mut m = Machine::new(prog, 8 + (next(s) % 25) as usize, 16);
    for r in 1..m.regs.len() {
        m.regs[r] = match next(s) % 3 {
            0 => next(s) % 20,
            1 => 0,
            _ => next(s),
        };
        m.park[r] = match next(s) % 8 {
            0 => 1,
            1 => 2,
            2 => next(s) % 5,
            _ => 0,
        };
    }
    m.br = match next(s) % 3 {
        0 => next(s) % 4,
        1 => 0u32.wrapping_sub(next(s) % 4),
        _ => 0,
    };
    m.pc = next(s) % (len + 2);
    if next(s).is_multiple_of(2) {
        m.dir = Dir::Backward;
    }
    m
}

/// The machines a run shows before each step, and how it ended.
fn steps(run: impl FnOnce(&mut dyn FnMut(&Machine)) -> Res) -> (Vec<Machine>, Res) {
    let mut seen = Vec::new();
    let end = run(&mut |m: &Machine| seen.push(m.clone()));
    (seen, end)
}

#[test]
fn a_run_from_the_table_takes_the_steps_of_a_run_that_decodes() {
    let mut s = 0x282;
    let mut stops = 0;
    for op in 0..64 {
        for _ in 0..400 {
            let prog: Vec<u32> = (0..6).map(|_| word(&mut s, op)).collect();
            let code = Code::new(&prog);
            let m = machine(&mut s, prog);
            let words = steps(|f| run_seen(6, Res::Run(m.clone()), f));
            let table = steps(|f| run_code(6, Res::Run(m.clone()), &code, f));
            assert_eq!(table, words, "opcode {op}: {m:?}");
            stops += usize::from(words.1.trap().is_some());
        }
    }
    // the states reach the checks: most runs stop on one
    assert!(stops > 64 * 200, "{stops} runs stopped");
}

#[test]
fn a_table_of_other_words_is_not_used() {
    let mut s = 0x2820;
    for op in 0..33 {
        let prog: Vec<u32> = (0..6).map(|_| word(&mut s, op)).collect();
        let other: Vec<u32> = prog.iter().map(|w| w ^ (1 << 21)).collect();
        let code = Code::new(&other);
        assert!(!code.is_of(&prog) && Code::new(&prog).is_of(&prog));
        let m = machine(&mut s, prog);
        let words = steps(|f| run_seen(6, Res::Run(m.clone()), f));
        let table = steps(|f| run_code(6, Res::Run(m.clone()), &code, f));
        assert_eq!(table, words, "opcode {op}");
    }
}

use super::{LIMIT, build, module};
use recant_backend::exec::Outcome;
use recant_backend::regs::{Home, MAX_BASE};
use recant_backend::rules::{Inst, is_pow2_msize};
use recant_emu::encoding::decode;
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::{Dir as EmuDir, Trap};
use recant_emu::trace::step_pc;
use recant_mir::interp::{State, Stop};
use recant_mir::ir::Dir;

const ARRAY_REVERSE: &str = include_str!("../../../../spec/lang/examples/memory/array_reverse.rc");
const PARKED_BOUNDS: &str = include_str!("../../../../spec/lang/examples/memory/parked_bounds.rc");
const CRC32_TABLE: &str = include_str!("../../../recant-core-model/tests/programs/crc32_table.rc");

fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0u32;
    while i < 256 {
        let mut c = i;
        let mut b = 0;
        while b < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            b += 1;
        }
        table[i as usize] = c;
        i += 1;
    }
    table
}

fn crc_memory(input: &[u8], msize: usize) -> Vec<u32> {
    let table = crc_table();
    let mut full = vec![0u32; 768];
    for (slot, byte) in full.iter_mut().zip(input) {
        *slot = u32::from(*byte);
    }
    for (x, t) in (0u32..).zip(table) {
        full[256 + x as usize] = t ^ (x << 24);
        full[512 + (t >> 24) as usize] = x;
    }
    full.resize(msize, 0);
    full
}

fn crc_store(input: &[u8], crc: u32, msize: usize) -> Vec<u32> {
    let mut words = vec![crc, 0, 0, 0, 0, 0, input.len() as u32];
    words.extend(crc_memory(input, msize));
    words
}

fn assert_guard_shape(b: &super::Built<'_>, msize: u32, expected_rule: &str) {
    let pow2 = is_pow2_msize(msize);
    let expected_lines = if pow2 { 7 } else { 15 };
    let guarded: Vec<&Inst> =
        b.p.steps
            .iter()
            .flat_map(|s| &s.insts)
            .filter(|i| i.rule.ends_with("-guarded"))
            .collect();
    assert!(!guarded.is_empty(), "{} at msize {msize}", b.name);
    for inst in guarded {
        assert_eq!(inst.rule, expected_rule, "{} at msize {msize}", b.name);
        assert_eq!(inst.k, msize, "{} at msize {msize}", b.name);
        let text = inst.text().expect("rule text");
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        assert_eq!(lines.len(), expected_lines, "{text}");
        if pow2 {
            let shift = msize.trailing_zeros();
            assert!(lines[0].starts_with("SRLX "), "{text}");
            assert!(lines[0].ends_with(&format!(", {shift}")), "{text}");
            assert_eq!(lines[0], lines[6], "{text}");
            assert_eq!(lines[1], lines[5], "{text}");
            assert_eq!(lines[2], lines[4], "{text}");
            assert!(lines[1].starts_with("NEG "), "{text}");
            assert!(lines[2].starts_with("ORX "), "{text}");
        } else {
            assert!(text.contains("SLTUX "), "{text}");
        }
    }
}

#[test]
fn all_pow2_msizes_and_controls_select_rules_and_agree_both_ways() {
    let arr_mod = module("array_reverse", ARRAY_REVERSE);
    let park_mod = module("parked_bounds", PARKED_BOUNDS);
    let pow2_sizes: Vec<u32> = (0u32..=14).map(|k| 1u32 << k).collect();
    let controls: [u32; 6] = [0, 3, 5, 6, 768, MAX_BASE];

    for msize in pow2_sizes.iter().copied().chain(controls) {
        let pow2 = is_pow2_msize(msize);
        let arr_rule = if pow2 {
            "exch-pow2-guarded"
        } else {
            "exch-guarded"
        };
        let arr_built = build(&format!("arr_{msize}"), &arr_mod, msize);
        assert_guard_shape(&arr_built, msize, arr_rule);

        let park_rule = if pow2 {
            "mxor-pow2-guarded"
        } else {
            "mxor-guarded"
        };
        let park_built = build(&format!("park_{msize}"), &park_mod, msize);
        assert_guard_shape(&park_built, msize, park_rule);

        if msize > 0 {
            let mut valid = vec![10, msize - 1, 0];
            valid.resize(3 + msize as usize, 0);
            valid[3] = 0x1111_2222;
            valid[3 + (msize - 1) as usize] = 0x3333_4444;
            let s = State::flat(3, &valid).expect("valid state");
            assert!(park_built.agrees_both_ways(&s) >= 2);
        }

        for bad in [
            msize,
            msize.saturating_add(1),
            0x7FFF_FFFF,
            0x8000_0000,
            u32::MAX,
        ] {
            let mut oob = vec![10, bad, 0];
            oob.resize(3 + msize as usize, 0);
            let s = State::flat(3, &oob).expect("oob state");
            for dir in [Dir::Forward, Dir::Backward] {
                assert_eq!(
                    park_built.agrees(&s, dir),
                    Err(Stop::Mem),
                    "parked_bounds msize={msize} bad={bad:#x} {dir:?}"
                );
            }
            let mut parked_oob = vec![10, bad, 1];
            parked_oob.resize(3 + msize as usize, 0);
            let sp = State::flat(3, &parked_oob).expect("parked oob state");
            assert_eq!(
                park_built.agrees(&sp, Dir::Forward),
                Err(Stop::Parked),
                "parked_bounds parked msize={msize} bad={bad:#x}"
            );
        }
    }

    assert!(!is_pow2_msize(0));
    assert!(!is_pow2_msize(32768));
}

#[test]
fn msize_one_exch_and_mxor_and_park_precedence_match_both_ways() {
    for (name, src, rule) in [
        (
            "exch_1",
            "x a\nprocedure main\n  x <=> m[a]",
            "exch-pow2-guarded",
        ),
        (
            "mxor_1",
            "x a\nprocedure main\n  x ^= m[a]",
            "mxor-pow2-guarded",
        ),
    ] {
        let m = module(name, src);
        let b = build(name, &m, 1);
        assert_guard_shape(&b, 1, rule);
        assert_eq!(b.p.stubs().len(), 1);
        let stub_pc = *b.p.stubs().iter().next().expect("stub pc");

        let ok = State::flat(2, &[0x1234_5678, 0, 0x9ABC_DEF0]).expect("ok");
        assert!(b.agrees_both_ways(&ok) >= 2);

        for bad in [1, 2, 3, 0x7FFF_FFFF, 0x8000_0000, u32::MAX] {
            let s = State::flat(2, &[0x1234_5678, bad, 0x9ABC_DEF0]).expect("bad");
            for dir in [Dir::Forward, Dir::Backward] {
                assert_eq!(
                    b.agrees(&s, dir),
                    Err(Stop::Mem),
                    "{name} bad={bad:#x} {dir:?}"
                );
                let res = b.p.run(b.p.load(&s.words(), super::emu(dir)), LIMIT);
                match res {
                    Outcome::Trap(Trap::TMem, mach) => {
                        assert_eq!(step_pc(&mach), stub_pc, "{name} {dir:?}");
                    }
                    other => panic!("{name} {dir:?}: expected TMem, got {other:?}"),
                }
            }
        }

        for (park_var, addr, expected_fwd_off, expected_bwd_off) in [
            (1usize, 0u32, 0u32, 6u32),
            (1usize, 5u32, 0u32, 6u32),
            (0usize, 0u32, 3u32, 3u32),
            (0usize, 5u32, 3u32, 3u32),
        ] {
            let mut s = State::flat(2, &[0x55, addr, 0xAA]).expect("park");
            s.vars[park_var].park = Some(false);
            for (dir, off) in [
                (Dir::Forward, expected_fwd_off),
                (Dir::Backward, expected_bwd_off),
            ] {
                assert_eq!(b.agrees(&s, dir), Err(Stop::Parked));
                let res = recant_emu::step::run(
                    LIMIT,
                    recant_emu::machine::Res::Run(b.machine(&s, super::emu(dir))),
                );
                match res {
                    recant_emu::machine::Res::Stop(Trap::TPark, mach) => {
                        let start_pc = stub_pc - 3;
                        assert_eq!(
                            step_pc(&mach),
                            start_pc + off,
                            "{name} park={park_var} addr={addr} {dir:?}"
                        );
                    }
                    other => panic!("{name}: expected TPark, got {other:?}"),
                }
            }
        }
    }

    let bad_inst = Inst {
        rule: "exch-pow2-guarded".into(),
        regs: vec![
            Reg::from_bits(1),
            Reg::from_bits(2),
            Reg::from_bits(3),
            Reg::from_bits(4),
        ],
        k: 3,
    };
    assert!(bad_inst.text().is_none());
    assert!(
        Inst {
            k: 0,
            ..bad_inst.clone()
        }
        .text()
        .is_none()
    );
    assert!(
        Inst {
            k: 32768,
            ..bad_inst
        }
        .text()
        .is_none()
    );
}

#[test]
fn crc32_table_pow2_1024_and_truncated_capacities_trap_on_mxor() {
    let m = module("crc32_table", CRC32_TABLE);

    let b768 = build("crc768", &m, 768);
    assert_eq!(b768.p.program.lines.len(), 76);
    assert_guard_shape(&b768, 768, "mxor-guarded");

    let b1024 = build("crc1024", &m, 1024);
    assert_eq!(b1024.p.program.lines.len(), 52);
    assert_guard_shape(&b1024, 1024, "mxor-pow2-guarded");
    assert_eq!(b1024.p.stubs().len(), 3);

    for (payload, want_crc) in [
        (&b""[..], 0x0000_0000u32),
        (&b"123456789"[..], 0xCBF4_3926u32),
        (&b"abc"[..], 0x3524_41C2u32),
    ] {
        let start = crc_store(payload, 0, 1024);
        let end = crc_store(payload, want_crc, 1024);
        let fwd = b1024.p.run(b1024.p.load(&start, EmuDir::Forward), LIMIT);
        assert_eq!(fwd, Outcome::Done(end.clone()));
        let bwd = b1024.p.run(b1024.p.load(&end, EmuDir::Backward), LIMIT);
        assert_eq!(bwd, Outcome::Done(start.clone()));
        let s = State::flat(m.vars.len(), &start).expect("crc state");
        assert_eq!(b1024.agrees(&s, Dir::Forward).expect("fwd").words(), end);
    }

    for cap in [512u32, 256, 1] {
        let b = build(&format!("crc_{cap}"), &m, cap);
        assert_guard_shape(&b, cap, "mxor-pow2-guarded");
        let start = crc_store(b"123456789", 0, cap as usize);
        let s = State::flat(m.vars.len(), &start).expect("trunc state");
        for dir in [Dir::Forward, Dir::Backward] {
            assert_eq!(b.agrees(&s, dir), Err(Stop::Mem), "crc cap={cap} {dir:?}");
            let res = b.p.run(b.p.load(&start, super::emu(dir)), LIMIT);
            match res {
                Outcome::Trap(Trap::TMem, mut mach) => {
                    let pc = step_pc(&mach);
                    assert!(b.p.stubs().contains(&pc), "cap={cap} {dir:?}");
                    let ins = decode(mach.prog[pc as usize]);
                    assert!(
                        matches!(ins, Instr::Mxor { .. }),
                        "cap={cap} {dir:?}: expected MXOR trap, got {ins:?}"
                    );
                    mach.dir = match dir {
                        Dir::Forward => EmuDir::Backward,
                        Dir::Backward => EmuDir::Forward,
                    };
                    assert_eq!(b.p.run(mach, LIMIT), Outcome::Done(start.clone()));
                }
                other => panic!("cap={cap} {dir:?}: expected TMem, got {other:?}"),
            }
        }
    }

    let b30 = build("crc_spilled_check", &m, 1024);
    for i in 0..m.vars.len() {
        assert!(matches!(b30.p.layout.home(i), Home::Reg(_)));
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn pow2_guarded_programs_match_core_bend_both_ways() {
    use recant_ast::corebend::{Exec, exec_all};
    use recant_ast::runs::Outcome as RunOutcome;

    let cases: [(&str, &str, u32, Vec<u32>); 7] = [
        (
            "exch1_ok",
            "x a\nprocedure main\n  x <=> m[a]",
            1,
            vec![7, 0, 9],
        ),
        (
            "exch1_oob",
            "x a\nprocedure main\n  x <=> m[a]",
            1,
            vec![7, 1, 9],
        ),
        (
            "mxor1_ok",
            "x a\nprocedure main\n  x ^= m[a]",
            1,
            vec![7, 0, 9],
        ),
        (
            "mxor1_oob",
            "x a\nprocedure main\n  x ^= m[a]",
            1,
            vec![7, 2, 9],
        ),
        (
            "arr4_ok",
            ARRAY_REVERSE,
            4,
            vec![0, 4, 2, 0, 10, 20, 30, 40],
        ),
        (
            "arr4_oob",
            ARRAY_REVERSE,
            4,
            vec![0, 5, 2, 0, 10, 20, 30, 40],
        ),
        ("crc1_oob", CRC32_TABLE, 1, crc_store(b"A", 0, 1)),
    ];

    let read = |r: Result<State, Stop>| match r {
        Ok(end) => RunOutcome::Ok(end.words()),
        Err(why) => RunOutcome::Stop(why.name().to_string()),
    };
    let mut execs = Vec::new();
    let mut want = Vec::new();
    for (name, src, msize, start) in cases {
        let p = recant_syntax::parse(src).unwrap_or_else(|d| panic!("{name}: {d:?}"));
        let t = recant_ast::lower::lower(&p).unwrap_or_else(|d| panic!("{name}: {d:?}"));
        let m = module(name, src);
        let b = build(name, &m, msize);
        let s = State::flat(m.vars.len(), &start).expect("state");
        let fwd = b.agrees(&s, Dir::Forward);
        let mut outs = vec![read(fwd.clone())];
        if let Ok(end) = &fwd {
            outs.push(read(b.agrees(end, Dir::Backward)));
        }
        want.push(outs);
        want.push(vec![read(b.agrees(&s, Dir::Backward))]);
        for (inverse, and_back) in [(false, fwd.is_ok()), (true, false)] {
            execs.push(Exec {
                procs: t.procs.clone(),
                prog: t.prog.clone(),
                inverse,
                and_back,
                fuel: super::GENEROUS,
                budget: super::GENEROUS,
                start: start.clone(),
                vars: t.vars,
            });
        }
    }
    let core = include_str!("../../../../spec/core/core.bend");
    let got = exec_all(core, &execs, "recant-backend-pow2-guard").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got, want);
}

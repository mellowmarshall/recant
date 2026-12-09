use crate::bindgen_native::{case, compile_with_c_flags, golden};
use crate::support::{Temp, recant};
use recant_ast::runs::Outcome;
use recant_backend::exec::Outcome as MachineOutcome;
use recant_cli::exit::Exit;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::{State, Stop, run_before_stop, run_state};
use recant_mir::ir::Dir;

pub(super) fn raw_engines(source: &str, words: &[u32], backward: bool, expected: &Outcome) {
    let parsed = recant_syntax::contracts::parse(source).unwrap();
    let (module, _) = recant_mir::lower::lower_contracted(&parsed).unwrap();
    let checked = recant_mir::wf::check(&module).unwrap();
    let compiled =
        recant_backend::compile_mem(&checked, (words.len() - module.vars.len()) as u32).unwrap();
    let dir = if backward {
        Dir::Backward
    } else {
        Dir::Forward
    };
    let emu_dir = if backward {
        EmuDir::Backward
    } else {
        EmuDir::Forward
    };
    let state = State::flat(module.vars.len(), words).unwrap();
    match expected {
        Outcome::Ok(want) => {
            assert_eq!(
                run_state(&checked, dir, 4096, 4096, state).unwrap().words(),
                *want
            );
            assert_eq!(
                compiled.run(compiled.load(words, emu_dir), 1_000_000),
                MachineOutcome::Done(want.clone())
            );
        }
        Outcome::Stop(_) => {
            let (stop, before) =
                run_before_stop(&checked, dir, 4096, 4096, state.clone()).unwrap_err();
            assert_eq!(stop, Stop::Assert);
            assert_eq!(before.state.unwrap(), state, "MIR changed state on failure");
            let MachineOutcome::Assert(at) = compiled.run(compiled.load(words, emu_dir), 1_000_000)
            else {
                panic!("expected SAssert")
            };
            assert_eq!(
                compiled.store(&at),
                words,
                "PISA-T changed state on failure"
            );
        }
    }
}

#[test]
fn retag_bindgen_all_words_and_raw_engine_failures() {
    for (definition, words) in [
        ("enum Phase { Idle, Active }", 1),
        ("enum Phase { Idle, Active(u64) }", 3),
        (
            "enum Phase { Idle, Active { key: secret u32, nonce: u64 } }",
            4,
        ),
        (
            "struct Pair<const N: u32> { x: u64, y: u32 }\nenum Packet<const N: u32> { Idle, Active(Pair<N>) }\ntype Phase = Packet<4>",
            4,
        ),
    ] {
        let source = format!(
            "edition \"2027\"\n{definition}\ns: Phase\n#[budget(erased_bits <= 0)]\nfn main() {{ retag s: Phase::Idle -> Phase::Active }}"
        );
        let file = Temp::with("retag.rc", &source);
        let path = file.path().to_str().unwrap();
        let paths = std::iter::once("s.tag".into())
            .chain((0..words - 1).map(|i| format!("s.p{i}")))
            .collect::<Vec<_>>();
        let mut cases = Vec::new();
        for backward in [false, true] {
            let mut start = vec![0; words];
            start[0] = u32::from(backward);
            let mut end = start.clone();
            end[0] ^= 1;
            cases.push((start.clone(), backward, Outcome::Ok(end)));
            for field in 0..words {
                let mut dirty = start.clone();
                dirty[field] = if field == 0 { u32::from(!backward) } else { 1 };
                cases.push((dirty, backward, Outcome::Stop("SAssert".into())));
            }
            start[0] = u32::MAX;
            cases.push((start, backward, Outcome::Stop("SAssert".into())));
        }
        for (start, backward, expected) in &cases {
            assert_eq!(golden(path, start, *backward, 4096, 4096), *expected);
            raw_engines(&source, start, *backward, expected);
        }
        for lang in ["c", "rust"] {
            let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
            assert_eq!(binding.code, Exit::Ok, "{binding:?}");
            let body = cases
                .iter()
                .map(|(start, backward, expected)| case(lang, &paths, start, expected, *backward))
                .collect::<String>();
            compile_with_c_flags(
                lang,
                &binding.out,
                &body,
                &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
            );
        }
    }
}

#[test]
fn retag_indexed_bindgen_and_raw_atomic_stops() {
    let source = "edition \"2027\"\nenum Phase { Idle, Active { key: secret u32, nonce: u64 } }\nstates: [Phase; 2]\ni: u32\nfn main() { retag states[i]: Phase::Idle -> Phase::Active }";
    let file = Temp::with("retag-indexed.rc", source);
    let path = file.path().to_str().unwrap();
    let vars = recant_syntax::parse_checked(source).unwrap().vars.len();
    let host_paths = [
        "i",
        "states[0].tag",
        "states[1].tag",
        "states[0].p0",
        "states[1].p0",
        "states[0].p1",
        "states[1].p1",
        "states[0].p2",
        "states[1].p2",
    ]
    .map(str::to_owned);
    let mut cases = Vec::new();
    for backward in [false, true] {
        let mut start = vec![0; 9];
        start[0] = 1;
        start[2] = u32::from(backward);
        let mut end = start.clone();
        end[2] ^= 1;
        cases.push((start.clone(), backward, Outcome::Ok(end)));
        for field in [2, 4, 6, 8] {
            let mut dirty = start.clone();
            dirty[field] = if field == 2 { u32::from(!backward) } else { 1 };
            cases.push((dirty, backward, Outcome::Stop("SAssert".into())));
        }
        start[0] = 2;
        cases.push((start, backward, Outcome::Stop("SAssert".into())));
    }
    let flat = |host: &[u32]| {
        let mut words = vec![0; vars + 8];
        words[0] = host[0];
        words[vars..].copy_from_slice(&host[1..]);
        words
    };
    for (start, backward, expected) in &cases {
        let expected = match expected {
            Outcome::Ok(want) => Outcome::Ok(flat(want)),
            other => other.clone(),
        };
        let start = flat(start);
        assert_eq!(golden(path, &start, *backward, 4096, 4096), expected);
        raw_engines(source, &start, *backward, &expected);
    }
    for lang in ["c", "rust"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        let body = cases
            .iter()
            .map(|(start, backward, expected)| case(lang, &host_paths, start, expected, *backward))
            .collect::<String>();
        compile_with_c_flags(
            lang,
            &binding.out,
            &body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

#[test]
fn retag_ed2027_showcase_round_trip() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/retag_fsm.rc");
    let path = path.to_str().unwrap();
    let run = recant(&["test", path, "--engine", "both"]);
    assert_eq!(run.code, Exit::Ok, "{run:?}");
    let source = std::fs::read_to_string(path).unwrap();
    let program = recant_syntax::parse_checked(&source).unwrap();
    let mut start = vec![0; program.vars.len() + 4];
    start[5] = 1;
    let mut end = start.clone();
    end[0] = 2;
    end[2] = 1;
    end[6] = 3;
    end[program.vars.len() + 1] = 1;
    assert_eq!(
        golden(path, &start, false, 4096, 4096),
        Outcome::Ok(end.clone())
    );
    assert_eq!(golden(path, &end, true, 4096, 4096), Outcome::Ok(start));
    for lang in ["c", "rust"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        let body = if lang == "c" {
            "KernelState s = {0}; s.i = 1; assert(kernel_forward(&s) == 0); assert(s.state.tag == 2 && s.session.tag == 1 && s.states[1].tag == 1 && s.out == 3); assert(kernel_backward(&s) == 0); assert(s.state.tag == 0 && s.session.tag == 0 && s.states[1].tag == 0 && s.out == 0 && s.i == 1);"
        } else {
            "let mut s = KernelState::default(); s.i = 1; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!((s.state.tag, s.session.tag, s.states[1].tag, s.out), (2, 1, 1, 3)); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        };
        compile_with_c_flags(
            lang,
            &binding.out,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

use crate::bindgen_native::{case, compile_with_c_flags, golden};
use crate::support::{Temp, recant};
use recant_ast::runs::Outcome;
use recant_cli::exit::Exit;

#[test]
fn scalar_match_bindgen_engines_forward_reverse_and_invalid_domains() {
    for (ty, arms, trials) in [
        (
            "bool",
            "0 => { out += 1 }, 1 => { out += 2 }",
            vec![(0u64, Some(1)), (1, Some(2)), (2, None)],
        ),
        (
            "u8",
            "0..=255 => { out += 3 }",
            vec![(0, Some(3)), (255, Some(3)), (300, None)],
        ),
        (
            "i8",
            "-128..=-1 => { out += 4 }, 0..=127 => { out += 5 }",
            vec![
                (u64::MAX - 127, Some(4)),
                (u64::MAX, Some(4)),
                (127, Some(5)),
                (128, None),
            ],
        ),
        (
            "u16",
            "0..=65535 => { out += 3 }",
            vec![(0, Some(3)), (65535, Some(3)), (65536, None)],
        ),
        (
            "i16",
            "-32768..=32767 => { out += 4 }",
            vec![
                ((-32768i64) as u64, Some(4)),
                (32767, Some(4)),
                (32768, None),
            ],
        ),
        (
            "word",
            "0..=4294967295 => { out += 5 }",
            vec![(0, Some(5)), (4294967295, Some(5))],
        ),
        (
            "u32",
            "0..=4294967295 => { out += 5 }",
            vec![(0, Some(5)), (4294967295, Some(5))],
        ),
        (
            "i32",
            "i32::MIN..=i32::MAX => { out += 6 }",
            vec![(i32::MIN as u64, Some(6)), (i32::MAX as u64, Some(6))],
        ),
        (
            "u64",
            "0x1_0000_0000..=0x1_0000_000f => { out += 6 }, u64::MAX => { out += 7 }, _ => { out += 8 }",
            vec![
                (0x1_0000_0000, Some(6)),
                (0x1_0000_000f, Some(6)),
                (0x2_0000_0000, Some(8)),
                (u64::MAX, Some(7)),
            ],
        ),
        (
            "i64",
            "i64::MIN..=-11 => { out += 9 }, -10..=-1 => { out += 10 }, 0..=i64::MAX => { out += 11 }",
            vec![
                (i64::MIN as u64, Some(9)),
                ((-11i64) as u64, Some(9)),
                ((-10i64) as u64, Some(10)),
                (u64::MAX, Some(10)),
                (0, Some(11)),
                (i64::MAX as u64, Some(11)),
            ],
        ),
    ] {
        let src =
            format!("edition \"2027\"\nx: {ty}\nout: u32\nfn main() {{ match x {{ {arms} }} }}");
        let file = Temp::with("scalar-match.rc", &src);
        let path = file.path().to_str().unwrap();
        let wide = ty.ends_with("64");
        let fields = if wide {
            vec!["x.lo".to_owned(), "x.hi".to_owned(), "out".to_owned()]
        } else {
            vec!["x".to_owned(), "out".to_owned()]
        };
        let mut cases = Vec::new();
        for (value, delta) in trials {
            let mut start = vec![value as u32];
            if wide {
                start.push((value >> 32) as u32);
            }
            start.push(0);
            for backward in [false, true] {
                let mut input = start.clone();
                let expected = if let Some(delta) = delta {
                    if backward {
                        *input.last_mut().unwrap() = delta;
                        Outcome::Ok(start.clone())
                    } else {
                        let mut end = start.clone();
                        *end.last_mut().unwrap() = delta;
                        Outcome::Ok(end)
                    }
                } else {
                    Outcome::Stop("SAssert".into())
                };
                assert_eq!(
                    golden(path, &input, backward, 128, 64),
                    expected,
                    "{ty} {value} {backward}"
                );
                cases.push((input, expected, backward));
            }
        }
        for lang in ["c", "rust"] {
            let bindings = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
            assert_eq!(bindings.code, Exit::Ok, "{bindings:?}");
            let body = cases
                .iter()
                .map(|(input, expected, backward)| {
                    native_case(lang, ty, &fields, input, expected, *backward)
                })
                .collect::<String>();
            compile_with_c_flags(
                lang,
                &bindings.out,
                &body,
                &["-fsanitize=undefined", "-fno-sanitize-recover=undefined"],
            );
        }
    }
}

#[test]
fn scalar_match_showcase_vectors() {
    let file = Temp::with(
        "scalar-match-showcase.rc",
        include_str!("../../../../spec/lang/ed2027/scalar_match.rc"),
    );
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for run in recant_ast::runs::runs(include_str!("../../../../spec/lang/ed2027/scalar_match.rc"))
        .unwrap()
    {
        if let Outcome::Ok(end) = run.want {
            assert_eq!(
                golden(file.path().to_str().unwrap(), &end, true, 4096, 4096),
                Outcome::Ok(run.start)
            );
        }
    }
}

fn native_case(
    lang: &str,
    ty: &str,
    fields: &[String],
    input: &[u32],
    expected: &Outcome,
    backward: bool,
) -> String {
    if !ty.ends_with("64") {
        return case(lang, fields, input, expected, backward);
    }
    let value = u64::from(input[0]) | (u64::from(input[1]) << 32);
    let out = input[2];
    let dir = if backward { "backward" } else { "forward" };
    let Outcome::Ok(end) = expected else {
        panic!("wide domains are complete")
    };
    let want = end[2];
    if lang == "rust" {
        format!(
            "{{ let mut s = KernelState::default(); s.x = {value}u64 as {ty}; s.out = {out}; let x = s.x; assert_eq!(kernel_{dir}(&mut s), Ok(())); assert_eq!(s.x, x); assert_eq!(s.out, {want}); }}"
        )
    } else {
        let host = if ty == "i64" { "int64_t" } else { "uint64_t" };
        format!(
            "{{ KernelState s = {{0}}; s.x = ({host}){value}ULL; s.out = {out}u; {host} x = s.x; assert(kernel_{dir}(&s) == 0); assert(s.x == x); assert(s.out == {want}u); }}"
        )
    }
}

#[test]
fn scalar_match_indexed_bindgen_and_axis_bounds() {
    let source = r#"edition "2027"
struct Packet { ops: [u64; 2] }
p: Packet
ops: [u64; 2]
mat: [[u64; 3]; 2]
i: u32
r: u32
c: u32
out: u32
fn shared(a: &[u64; 2], index: &u32, dst: &mut u32) {
  match a[index] { 0 | 0x1_0000_0000..=0x1_0000_000f => { dst += 1 }, _ => {} }
}
fn mutable(a: &mut [u64; 2], index: &u32, dst: &mut u32) {
  match a[index] { 0 => { dst += 2 }, _ => {} }
}
fn main() {
  cant shared(&ops, &i, &mut out)
  cant mutable(&ops, &i, &mut out)
  match p.ops[i] { 0 => { out += 4 }, _ => {} }
  match mat[r][c] { 0 => { out += 8 }, _ => {} }
  local local_ops: [u64; 2] {
    match local_ops[1] { 0 => { out += 16 }, _ => {} }
  } delocal local_ops
}
"#;
    let source = source.replace("mutable(&ops", "mutable(&mut ops");
    let parsed = recant_syntax::contracts::parse(&source).unwrap();
    let mem = vec![0; parsed.arrays.iter().map(|a| a.base + a.len).max().unwrap() as usize];
    let slot = |key: &str| {
        parsed
            .program
            .vars
            .iter()
            .position(|n| n.text == key)
            .unwrap()
    };
    let file = Temp::with("scalar-indexed.rc", &source);
    let path = file.path().to_str().unwrap();
    for (name, value) in [("i", 0), ("i", 2), ("r", 2), ("c", 3), ("r", 0x8000_0000)] {
        let bad = value != 0;
        for backward in [false, true] {
            let mut words = vec![0; parsed.program.vars.len()];
            words[slot(name)] = value;
            words[slot("out")] = if backward && !bad { 31 } else { 0 };
            let store = format!(
                "{} m {}",
                crate::support::csv(&words),
                crate::support::csv(&mem)
            );
            for engine in ["mir", "emu"] {
                let mut args = vec!["run", path, "--engine", engine, "--store", &store];
                if engine == "mir" {
                    args.extend(["--fuel", "4096", "--budget", "4096"]);
                }
                if backward {
                    args.push("--backward");
                }
                let result = recant(&args);
                assert_eq!(
                    result.code,
                    if bad { Exit::Stop } else { Exit::Ok },
                    "{result:?}"
                );
                if bad {
                    assert!(result.out.contains("SAssert"), "{result:?}");
                } else {
                    words[slot("out")] = if backward { 0 } else { 31 };
                    assert_eq!(
                        recant_ast::runs::outcome(result.out.trim()).unwrap(),
                        Outcome::Ok([words.clone(), mem.clone()].concat()),
                        "{result:?}"
                    );
                }
            }
        }
    }
    for lang in ["c", "rust"] {
        let bindings = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(bindings.code, Exit::Ok, "{bindings:?}");
        let body = if lang == "rust" {
            "let mut s = KernelState::default(); s.ops[0] = 4294967297; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, 29); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        } else {
            "KernelState s = {0}; s.ops[0] = 4294967297ULL; assert(kernel_forward(&s) == 0); assert(s.out == 29); assert(kernel_backward(&s) == 0); assert(s.out == 0 && s.ops[0] == 4294967297ULL);"
        };
        compile_with_c_flags(
            lang,
            &bindings.out,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=undefined"],
        );
    }
}

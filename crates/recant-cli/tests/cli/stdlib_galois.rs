use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;

#[cfg(feature = "opt-in")]
#[path = "stdlib_galois_sweep.rs"]
mod sweep;

pub(super) const INPUT: [u32; 16] = [
    0x19, 0x3d, 0xe3, 0xbe, 0xa0, 0xf4, 0xe2, 0x2b, 0x9a, 0xc6, 0x8d, 0x2a, 0xe9, 0xf8, 0x48, 0x08,
];
pub(super) const MIXED: [u32; 16] = [
    0x04, 0x66, 0x81, 0xe5, 0xe0, 0xcb, 0x19, 0x9a, 0x48, 0xf8, 0xd3, 0x7a, 0x28, 0x06, 0x26, 0x4c,
];

pub(super) fn run_mir_pisa(
    mut source: String,
    scalars: usize,
    cases: &[(Vec<u32>, Option<Vec<u32>>)],
) -> Temp {
    let file = Temp::with("galois.rc", &source);
    let parsed = recant_syntax::contracts::parse_file(file.path(), &source)
        .unwrap_or_else(|d| panic!("{d:?}"));
    let count = parsed.program.vars.len()
        + parsed
            .arrays
            .iter()
            .map(|a| a.base + a.len)
            .max()
            .unwrap_or(0) as usize;
    let state = |values: &[u32]| {
        let mut all = values[..scalars].to_vec();
        all.resize(parsed.program.vars.len(), 0);
        all.extend_from_slice(&values[scalars..]);
        all.resize(count, 0);
        format!("{all:?}")
    };
    for (before, after) in cases {
        source += &format!(
            "// run: {} -> {} with fuel 4000000 with budget 4000000\n",
            state(before),
            after
                .as_ref()
                .map_or_else(|| "stop SAssert".into(), |v| state(v))
        );
    }
    std::fs::write(file.path(), &source).unwrap();
    let path = file.path().to_str().unwrap();
    let result = recant(&["check", path]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let result = recant(&["test", path, "--engine", "mir"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let module = recant_mir::lower::lower_contracted(&parsed).unwrap().0;
    let checked = recant_mir::wf::check(&module).unwrap();
    let pisa =
        recant_backend::compile_mem(&checked, (count - parsed.program.vars.len()) as u32).unwrap();
    for run in recant_ast::runs::runs(&source).unwrap() {
        use recant_backend::exec::Outcome;
        use recant_emu::machine::Dir;
        if let recant_ast::runs::Outcome::Ok(after) = run.want {
            for (before, after, dir) in [
                (&run.start, &after, Dir::Forward),
                (&after, &run.start, Dir::Backward),
            ] {
                assert_eq!(
                    pisa.run(pisa.load(before, dir), 20_000_000),
                    Outcome::Done(after.clone())
                );
            }
        } else {
            for dir in [Dir::Forward, Dir::Backward] {
                let Outcome::Assert(machine) = pisa.run(pisa.load(&run.start, dir), 20_000_000)
                else {
                    panic!("expected SAssert");
                };
                assert_eq!(pisa.store(&machine), run.start);
            }
        }
    }
    file
}

#[test]
fn stdlib_galois_doc_lint_fmt_and_showcase() {
    let showcase = examples_dir().join("../ed2027/galois_showcase.rc");
    let both = recant(&["test", showcase.to_str().unwrap(), "--engine", "both"]);
    assert_eq!(both.code, Exit::Ok, "{both:?}");
    let source = include_str!("../../../../spec/lang/ed2027/galois_showcase.rc");
    let text = source
        .lines()
        .filter(|line| !line.starts_with("// run:"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut start = vec![0xFFFFFFFF, 0x80];
    start.extend_from_slice(&INPUT);
    let mut want = vec![0xCBF43926, 0x48];
    want.extend_from_slice(&MIXED);
    run_mir_pisa(text, 2, &[(start, Some(want))]);
    run_mir_pisa(
        "edition \"2027\"\nimport \"std/galois.rc\"\nx: u8\ny: u8\n#[budget(erased_bits <= 0)]\nfn main() { assert SBOX[0x53] == 0xed; cant gf256_xtime_acc(&mut y,&x) }".into(),
        2,
        &[(vec![0x80, 0x5a], Some(vec![0x80, 0x41]))],
    );
}

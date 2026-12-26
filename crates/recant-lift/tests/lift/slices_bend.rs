use crate::slices::{arrays_ir, check_run};
use recant_ast::corebend::{Exec, exec_all};
use recant_ast::runs::Outcome;
use recant_lift::lift_with;
use recant_lift::wrap::FUEL;
use recant_lift_kernels::crc32;

#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn crc32_slices_run_on_core_bend() {
    let rfc = b"123456789";
    for (func, tag) in [
        ("arrays::crc32::checksum", "recant-lift-crc32-slice"),
        (
            "arrays::crc32::checksum_table",
            "recant-lift-crc32-table-slice",
        ),
    ] {
        let l = lift_with(arrays_ir(), func, &[("data.0", 9)]).expect(func);
        let w = l.memory.as_ref().expect("mem");
        let table_words: Vec<u32> = w
            .memory
            .arrays
            .iter()
            .skip(1)
            .flat_map(|a| a.init.clone().unwrap_or_default())
            .collect();
        let t = recant_ast::lower::lower(&w.program).expect("core terms");
        let (mut execs, mut want) = (Vec::new(), Vec::new());
        for len in [0usize, 4, 9] {
            let mut mem = vec![0x5au32; 9];
            for i in 0..len {
                mem[i] = u32::from(rfc[i]);
            }
            mem.extend_from_slice(&table_words);
            let (start, end) = check_run(&l, &[len as u32], &mem, crc32::checksum(&rfc[..len]));
            let mk = |inverse: bool, and_back: bool, s: &[u32]| Exec {
                procs: t.procs.clone(),
                prog: t.prog.clone(),
                inverse,
                and_back,
                fuel: FUEL,
                budget: 64,
                start: s.to_vec(),
                vars: t.vars,
            };
            execs.push(mk(false, true, &start));
            execs.push(mk(true, false, &end));
            want.push(vec![Outcome::Ok(end), Outcome::Ok(start.clone())]);
            want.push(vec![Outcome::Ok(start)]);
        }
        let core = include_str!("../../../../spec/core/core.bend");
        let got = exec_all(core, &execs, tag).unwrap_or_else(|e| panic!("{func}: {e}"));
        assert_eq!(got, want, "{func}");
    }
}

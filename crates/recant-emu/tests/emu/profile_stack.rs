//! PISA-T execution parity, dynamic frame attribution and bounded storage.

use std::fmt::Write;

use recant_emu::asm::{Program, assemble};
use recant_emu::code::Code;
use recant_emu::machine::{Dir, Machine, Res, Trap};
use recant_emu::profile::{OpcodeClass, ProfileConfig};
use recant_emu::profile_arch::ArchKind;
use recant_emu::profile_stack::{
    MAX_STACK_DEPTH, MAX_STACK_PATHS, StackProfile, profile_stack_program,
    profile_stack_program_round_trip, profile_stack_round_trip, profile_stack_run,
};
use recant_emu::step::run;
use recant_meter::{Unit, measure};

pub(super) const NEST: &str = include_str!("../../programs/ex_nest.s");

pub(super) fn recursive(n: usize) -> Program {
    assemble(&format!(
        ".mem {}
        .reg r1, {n}
        ADDI r31, f_entry - site
site:   SWAPBR r31
        ADDI r31, f_exit - site
        HALT
f_entry: SWAPBR r31
        ADDI r30, 1
        EXCH r31, [r30]
        XORI r2, 1
        SLTUX r2, r0, r1
skip:   BNZ r2, join
        ADDI r1, -1
        ADDI r31, f_entry - recurse
recurse: SWAPBR r31
        ADDI r31, f_exit - recurse
        ADDI r1, 1
join:   CBNZ r2, skip
        SLTUX r2, r0, r1
        XORI r2, 1
        ADDI r3, 1
        EXCH r31, [r30]
        ADDI r30, -1
        ADDI r31, f_exit - f_entry
        NEG r31
f_exit: SWAPBR r31",
        n + 2
    ))
    .unwrap()
}

fn conservation(p: &StackProfile) {
    assert_eq!(
        p.paths.values().map(|r| r.self_steps).sum::<u64>(),
        p.total_steps
    );
    assert_eq!(p.root().inclusive_steps, p.total_steps);
    for row in p.paths.values() {
        assert_eq!(row.self_steps, row.self_opcodes.iter().sum());
        assert_eq!(row.inclusive_steps, row.inclusive_opcodes.iter().sum());
    }
    for c in OpcodeClass::ALL {
        let sum: u64 = p.paths.values().map(|r| r.self_opcodes[c as usize]).sum();
        assert_eq!(sum, p.root().inclusive_opcodes[c as usize]);
    }
    for arch in ArchKind::ALL {
        let costs = p.arch_cost(arch);
        assert_eq!(costs.opcode_costs.iter().sum::<f64>(), costs.total_cost);
        assert_eq!(
            costs.hotspots.iter().map(|r| r.self_cost).sum::<f64>(),
            costs.total_cost
        );
        assert!(
            costs
                .hotspots
                .windows(2)
                .all(|w| w[0].self_cost >= w[1].self_cost)
        );
        assert!(costs.dominant_share_pct.is_finite());
    }
}

fn parity(m: Machine, code: Option<&Code>, config: &ProfileConfig) -> Res {
    let (reference, work) = measure(|| run(config.step_limit, Res::Run(m.clone())));
    let (profile, actual) = measure(|| profile_stack_run(m, code, config));
    assert_eq!(profile.result, reference);
    assert_eq!(actual.get(Unit::Emu), work.get(Unit::Emu));
    assert_eq!(profile.report.attempted_steps, work.get(Unit::Emu));
    assert_eq!(profile.report.stop_trap, reference.trap());
    conservation(&profile.report);
    reference
}

fn reversible(p: &Program) -> StackProfile {
    let cfg = ProfileConfig::default();
    let end = parity(p.machine.clone(), Some(p.code()), &cfg);
    parity(end.machine().with_dir(Dir::Backward), Some(p.code()), &cfg);
    let (sym, work) = measure(|| profile_stack_program_round_trip(p, &cfg));
    assert_eq!(sym.forward.stop_trap, Some(Trap::THalt));
    assert_eq!(sym.backward.stop_trap, Some(Trap::TPc));
    assert_eq!(sym.forward.final_stack_depth, 0);
    assert_eq!(sym.backward.final_stack_depth, 0);
    assert!(sym.state_restored && sym.steps_symmetric && sym.paths_symmetric && sym.symmetric);
    assert_eq!(sym.forward.paths, sym.backward.paths);
    assert_eq!(work.get(Unit::Emu), 2 * (sym.forward.total_steps + 1));
    conservation(&sym.forward);
    sym.forward
}

#[test]
fn nested_sites_belong_to_their_callers() {
    let report = reversible(&assemble(NEST).unwrap());
    assert_eq!(report.total_steps, 23);
    assert_eq!(report.max_stack_depth, 2);
    let rows: Vec<_> = report
        .paths
        .iter()
        .map(|(path, row)| {
            (
                path.join(";"),
                row.self_steps,
                row.inclusive_steps,
                row.self_opcodes[5],
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("main".into(), 5, 23, 2),
            ("main;f".into(), 13, 18, 4),
            ("main;f;g".into(), 5, 5, 2),
        ]
    );
    let calls = reversible(&assemble(include_str!("../../programs/ex_call.s")).unwrap());
    assert_eq!(calls.paths.len(), 2);
    assert_eq!(calls.paths.last_key_value().unwrap().1.calls, 2);
}

#[test]
fn recursion_preserves_each_link_in_both_directions() {
    let p = recursive(3);
    let report = reversible(&p);
    assert_eq!((report.total_steps, report.max_stack_depth), (82, 4));
    assert_eq!(report.paths.len(), 5);
    for (depth, (path, row)) in report.paths.iter().enumerate().skip(1) {
        assert_eq!(path.join(";"), format!("main{}", ";f".repeat(depth)));
        assert_eq!(row.self_steps, if depth == 4 { 15 } else { 21 });
        assert_eq!(row.inclusive_steps, 15 + 21 * (4 - depth as u64));
        assert_eq!(row.self_opcodes[OpcodeClass::Memory as usize], 2);
    }
    let cfg = ProfileConfig::default().with_labels(&p.labels, p.machine.prog.len());
    let end = profile_stack_program(&p, &cfg).result;
    assert_eq!(end.machine().regs[3], 4);
    let reverse = profile_stack_round_trip(end.machine().with_dir(Dir::Backward), None, &cfg);
    assert!(reverse.symmetric);
    assert_eq!(reverse.forward.paths, report.paths);
}

#[test]
fn backend_uncall_inverts_the_body_and_reverse_swaps_the_endpoints() {
    let p = assemble(
        "
        .reg r1, 7
        .reg r2, 3
top:    CBNZ r3, back
        ADDI r31, p0_entry - apply
apply:  SWAPBR r31
        ADDI r31, p0_exit - apply
        ADDI r31, p0_inv_entry - undo
undo:   SWAPBR r31
        ADDI r31, p0_inv_exit - undo
        ADDI r2, -1
        ADDI r3, 1
back:   BNZ r2, top
        HALT
p0_entry: SWAPBR r31
        ADDI r1, 9
        ADDI r31, p0_exit - p0_entry
        NEG r31
p0_exit: SWAPBR r31
p0_inv_entry: SWAPBR r31
        ADDI r1, -9
        ADDI r31, p0_inv_exit - p0_inv_entry
        NEG r31
p0_inv_exit: SWAPBR r31",
    )
    .unwrap();
    let report = reversible(&p);
    assert_eq!(report.total_steps, 66);
    assert_eq!(
        report.root().self_opcodes[OpcodeClass::BranchControl as usize],
        6
    );
    for name in ["p0", "p0_inv"] {
        let r = &report.paths[&vec!["main".into(), name.into()]];
        assert_eq!((r.calls, r.self_steps), (3, 15));
    }
    let end = profile_stack_program(&p, &ProfileConfig::default()).result;
    assert_eq!(end.machine().regs[1], 7);
    let raw = profile_stack_round_trip(p.machine.clone(), None, &ProfileConfig::default());
    assert!(raw.symmetric);
    assert_eq!(raw.forward.paths.len(), 3);
}

#[test]
fn traps_limits_stale_code_and_short_register_files() {
    let p = recursive(2);
    let stale = Code::new(&[0]);
    for n in 0..70 {
        let cfg = ProfileConfig::default().with_step_limit(n);
        let end = parity(p.machine.clone(), Some(&stale), &cfg);
        parity(end.machine().with_dir(Dir::Backward), None, &cfg);
    }
    let mut broken = p.clone();
    broken.machine.mem.clear();
    let cfg = ProfileConfig::default();
    let trapped = profile_stack_program(&broken, &cfg);
    assert_eq!(trapped.report.stop_trap, Some(Trap::TMem));
    assert_eq!(trapped.report.final_stack_depth, 1);
    assert_eq!(trapped.report.total_steps, 4);
    assert_eq!(trapped.report.attempted_steps, 5);
    assert!(!profile_stack_program_round_trip(&broken, &cfg).symmetric);
    for src in [
        ".regs 4\nADDI r1, 5\nSWAPBR r31",
        "PARK r31\nSWAPBR r31",
        "SWAPBR r0",
        "BRA 2\nHALT\nADDI r1, 9",
        include_str!("../../programs/op_swapbr.s"),
    ] {
        let p = assemble(src).unwrap();
        parity(p.machine.clone(), Some(p.code()), &cfg);
        assert_eq!(profile_stack_program(&p, &cfg).report.max_stack_depth, 0);
    }
}

#[test]
fn deep_recursion_collapses_then_resumes_the_parent() {
    let report = reversible(&recursive(MAX_STACK_DEPTH + 8));
    assert_eq!(report.max_stack_depth, MAX_STACK_DEPTH);
    assert_eq!(report.truncated_paths, 9);
    assert_eq!(report.paths.len(), MAX_STACK_DEPTH + 2);
    let bucket = &report.paths[&vec!["main".into(), "<truncated>".into()]];
    assert_eq!(bucket.self_steps, 8 * 21 + 15);
    assert_eq!(
        report.paths.last_key_value().unwrap().1.inclusive_steps,
        9 * 21 + 15
    );
    assert_eq!(report.root().self_steps, 4);
}

#[test]
fn many_siblings_keep_the_same_paths_in_reverse_order() {
    let mut src = String::new();
    let count = MAX_STACK_PATHS + 4;
    for i in 0..count {
        writeln!(
            src,
            "ADDI r31, f{i}_entry - s{i}\ns{i}: SWAPBR r31\nADDI r31, f{i}_exit - s{i}"
        )
        .unwrap();
    }
    src.push_str("HALT\n");
    for i in 0..count {
        writeln!(src, "f{i}_entry: SWAPBR r31\nADDI r31, f{i}_exit - f{i}_entry\nNEG r31\nf{i}_exit: SWAPBR r31").unwrap();
    }
    let report = reversible(&assemble(&src).unwrap());
    assert_eq!(report.paths.len(), MAX_STACK_PATHS);
    assert_eq!(report.truncated_paths, 6);
    assert_eq!(report.total_steps, 8 * count as u64);
    assert_eq!(
        report.paths[&vec!["main".into(), "<truncated>".into()]].self_steps,
        24
    );
}

#[test]
fn architecture_breakdown_and_irreversible_horizon() {
    let program = assemble(".input 12\nIN_EXCH r1\nSWAP r1, r2\nEXCH r2, [r0]\nMXOR r3, [r0]\nPARK r3\nWAKE r3\nOUT_COMMIT r3\nBURN r3\nHALT").unwrap();
    let cfg = ProfileConfig::default();
    parity(program.machine.clone(), Some(program.code()), &cfg);
    let sym = profile_stack_program_round_trip(&program, &cfg);
    assert!(!sym.symmetric && !sym.state_restored && !sym.paths_symmetric);
    assert_eq!(sym.backward.stop_trap, Some(Trap::THorizon));
    assert_eq!(
        sym.forward.root().self_opcodes,
        [0, 0, 1, 0, 2, 0, 2, 1, 2, 0]
    );
    for (arch, expected) in ArchKind::ALL.into_iter().zip([8.0, 233.0, 225.0, 296.0]) {
        let summary = sym.forward.arch_cost(arch);
        assert_eq!(summary.total_cost, expected);
        let class = if arch == ArchKind::PisaT {
            OpcodeClass::Memory
        } else {
            OpcodeClass::Burn
        };
        assert_eq!(summary.dominant_class, Some(class));
        assert_eq!(
            summary.dominant_share_pct,
            100.0 * summary.opcode_costs[class as usize] / expected
        );
    }
    let swap = profile_stack_program(&assemble("SWAP r1, r2\nHALT").unwrap(), &cfg);
    let optical = swap.report.arch_cost(ArchKind::OpticalMzi);
    assert_eq!(optical.total_cost, 0.0);
    assert_eq!(optical.dominant_class, None);
    assert_eq!(optical.dominant_share_pct, 0.0);
}

#[test]
fn truncation_never_replaces_a_real_frame_or_loses_its_work() {
    let p = recursive(MAX_STACK_DEPTH);
    let cfg = ProfileConfig::default().with_proc_spans(vec![recant_emu::profile::ProcSpan::new(
        "<truncated>",
        p.labels["f_entry"],
        p.labels["f_exit"] + 1,
    )]);
    let sym = profile_stack_program_round_trip(&p, &cfg);
    assert!(sym.symmetric);
    conservation(&sym.forward);
    let rows = &sym.forward.paths;
    assert_eq!(
        rows[&vec!["main".into(), "<truncated>".into()]].self_steps,
        21
    );
    assert_eq!(rows.values().find(|r| r.truncated).unwrap().self_steps, 15);
    assert_eq!(
        sym.forward
            .to_flamegraph_svg(ArchKind::PisaT)
            .matches("<rect ")
            .count(),
        rows.len()
    );
}

#[test]
fn labeled_transfer_can_use_a_preloaded_link_at_site_zero() {
    let p = assemble(
        "
        .reg r6, sub_entry - site
site:   SWAPBR r6
        ADDI r6, sub_exit - site
        HALT
sub_entry: SWAPBR r6
        XORI r2, 1
        ADDI r6, sub_exit - sub_entry
        NEG r6
sub_exit: SWAPBR r6
        HALT",
    )
    .unwrap();
    let report = reversible(&p);
    assert_eq!(report.to_folded_steps(), "main 3\nmain;sub 5\n");
    let limit = ProfileConfig::default().with_step_limit(1);
    let out = profile_stack_program(&p, &limit);
    assert_eq!(out.report.final_stack_depth, 1);
    assert_eq!(out.report.root().self_steps, 1);
    let end = profile_stack_program(&p, &ProfileConfig::default()).result;
    let cfg = limit
        .with_step_limit(2)
        .with_labels(&p.labels, p.machine.prog.len());
    let entering = profile_stack_run(end.machine().with_dir(Dir::Backward), Some(p.code()), &cfg);
    assert_eq!(entering.report.final_stack_depth, 1);
    assert_eq!(entering.report.root().self_steps, 2);
}

#[test]
fn every_checked_in_program_matches_the_runner_in_both_directions() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("programs");
    let cfg = ProfileConfig::default().with_step_limit(100_000);
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "s") {
            let p = assemble(&std::fs::read_to_string(path).unwrap()).unwrap();
            let end = parity(p.machine.clone(), Some(p.code()), &cfg);
            parity(
                end.machine().with_dir(p.machine.dir.flip()),
                Some(p.code()),
                &cfg,
            );
            checked += 1;
        }
    }
    assert!(checked >= 48);
}

//! End-to-end Slice 9 (`map_mem`, `map_mem_on`) verification of all 14 lifted
//! C99 RV32IM array and struct kernels from `crates/recant-lift/tests/data/clang_c99/`
//! against both `recant_mir::interp` and compiled-C `-O0` golden vectors.

use crate::map::QR;
use crate::map_mem::verify_mem;
use recant_engine::map::{Mapped, map_mem, map_mem_on};
use recant_lift::{Contract, Lifted, lift_clang};
use recant_mir::wf;
use recant_workloads::chacha20;

const ARRAYS_IR: &str = include_str!("../../../recant-lift/tests/data/clang_c99/arrays_rv32im.ll");
const ARRAYS_GOLDEN: &str =
    include_str!("../../../recant-lift/tests/data/clang_c99/arrays_golden.tsv");
const STRUCTS_IR: &str =
    include_str!("../../../recant-lift/tests/data/clang_c99/structs_rv32im.ll");
const STRUCTS_GOLDEN: &str =
    include_str!("../../../recant-lift/tests/data/clang_c99/structs_golden.tsv");

type GoldenRow = (String, Vec<u32>, Vec<u32>, Vec<u32>, Vec<u32>);

/// Authoritative measurement pin for one lifted C99 memory kernel:
/// `(name, vars, msize, K, sent_count, slots, cycles, link_words)`.
type C99Pin = (&'static str, usize, usize, usize, usize, usize, u64, u64);

fn parse_words(s: &str) -> Vec<u32> {
    if s == "-" {
        Vec::new()
    } else {
        s.split(',')
            .map(|w| u32::from_str_radix(w, 16).expect("hex"))
            .collect()
    }
}

fn parse_golden(tsv: &str) -> Vec<GoldenRow> {
    tsv.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|line| {
            let mut p = line.split('\t');
            (
                p.next().expect("name").to_string(),
                parse_words(p.next().expect("args")),
                parse_words(p.next().expect("mem")),
                parse_words(p.next().expect("rets")),
                parse_words(p.next().expect("stored")),
            )
        })
        .collect()
}

fn mask(v: u32, w: u32) -> u32 {
    if w >= 32 { v } else { v & ((1u32 << w) - 1) }
}

fn wrapped_expect(l: &Lifted, args: &[u32], mem: &[u32], rets: &[u32], stored: &[u32]) -> Vec<u32> {
    let w = l.memory.as_ref().expect("wrapped");
    let vars = w.module.vars.len();
    let mut start = w.store(l, args);
    start.extend_from_slice(mem);
    let mut expect = match l.contract {
        Contract::Copy => {
            let mut e = start;
            for (word, x) in w.memory.words.iter().zip(&w.inputs) {
                e[*x] = mem[w.memory.address(word) as usize];
            }
            e
        }
        Contract::Consume => {
            let mut e = vec![0; vars];
            e.extend_from_slice(mem);
            e
        }
    };
    let mut k = 0;
    for word in &w.memory.words {
        if word.stored {
            expect[vars + w.memory.address(word) as usize] = stored[k];
            k += 1;
        }
    }
    for (j, r) in rets.iter().enumerate() {
        expect[l.outputs[j]] = mask(*r, l.out_widths[j]);
    }
    expect
}

fn check_c99_kernel(ir: &str, tsv: &str, pin: C99Pin, sites: Option<usize>) -> Mapped {
    let (name, want_vars, want_msize, want_k, want_sent, want_slots, want_cyc, want_links) = pin;
    let l = lift_clang(ir, name).unwrap_or_else(|e| panic!("{name}: {e}"));
    let w = l.memory.as_ref().expect("wrapped");
    let msize = w.msize() as usize;
    let c = wf::check(&w.module).expect("wf");
    let vars = w.module.vars.len();
    let scalar_arity = l.inputs.len() - w.memory.words.len();
    let recv: Vec<usize> = (0..scalar_arity).chain(vars..vars + msize).collect();
    let rows: Vec<GoldenRow> = parse_golden(tsv)
        .into_iter()
        .filter(|r| r.0 == name)
        .take(6)
        .collect();
    assert_eq!(rows.len(), 6, "{name}: 6 golden rows");
    let lanes: Vec<Vec<Vec<u32>>> = rows
        .chunks(3)
        .map(|chunk| {
            chunk
                .iter()
                .map(|(_, args, mem, ..)| args.iter().chain(mem).copied().collect())
                .collect()
        })
        .collect();
    let expected: Vec<(Vec<u32>, Vec<u32>)> = rows
        .iter()
        .map(|(_, args, mem, rets, stored)| {
            let mut s = w.store(&l, args);
            s.extend_from_slice(mem);
            (s, wrapped_expect(&l, args, mem, rets, stored))
        })
        .collect();
    let golden = |start: &[u32]| {
        expected
            .iter()
            .find(|(s, _)| s.as_slice() == start)
            .map(|(_, e)| e.clone())
    };
    let m = match sites {
        None => map_mem(&c, msize, &recv, &lanes),
        Some(k) => map_mem_on(&c, msize, &recv, &lanes, k),
    }
    .unwrap_or_else(|e| panic!("{name} (sites={sites:?}): {e}"));
    let (m, act, _) = verify_mem(name, &c, msize, &recv, &lanes, &golden, m);
    if sites.is_none() {
        assert_eq!(
            (
                m.vars,
                m.msize,
                m.lanes[0].sites.len(),
                m.sent.len(),
                m.iteration.len(),
                m.plan.config.cycles(),
                act.link_words
            ),
            (
                want_vars, want_msize, want_k, want_sent, want_slots, want_cyc, want_links
            ),
            "{name}: pinned metrics"
        );
    }
    m
}

#[test]
fn lifted_clang_c99_array_kernels_map_end_to_end() {
    let array_pins: [C99Pin; 8] = [
        ("dot4", 10, 8, 1, 18, 57, 171, 0),
        ("fir4_q15", 14, 8, 1, 22, 375, 1125, 0),
        ("crc32_buf4", 25, 4, 2, 21, 145, 1779, 132),
        ("sum8", 9, 8, 1, 17, 48, 144, 0),
        ("chacha_qr_buf", 4, 4, 1, 4, 28, 84, 0),
        ("rev4", 4, 4, 1, 4, 16, 48, 0),
        ("xor_mask4", 9, 8, 1, 16, 48, 144, 0),
        ("indexed_lut4", 3, 4, 1, 6, 61, 183, 0),
    ];
    for pin in array_pins {
        check_c99_kernel(ARRAYS_IR, ARRAYS_GOLDEN, pin, None);
    }
    // Forced K=2 cluster parity on constant-address (dot4) and runtime-indexed (indexed_lut4).
    check_c99_kernel(ARRAYS_IR, ARRAYS_GOLDEN, array_pins[0], Some(2));
    check_c99_kernel(ARRAYS_IR, ARRAYS_GOLDEN, array_pins[7], Some(2));

    // Standard RFC 8439 §2.1.1 vector on chacha_qr_buf and IEEE CRC-32 "1234" on crc32_buf4.
    let qr = lift_clang(ARRAYS_IR, "chacha_qr_buf").expect("qr");
    let qw = qr.memory.as_ref().expect("wrapped");
    let qc = wf::check(&qw.module).expect("wf");
    let qv = qw.module.vars.len();
    let qm = map_mem(
        &qc,
        4,
        &(qv..qv + 4).collect::<Vec<_>>(),
        &[vec![QR.to_vec()]],
    )
    .expect("qr");
    let qrun = qm.plan.execute().expect("runs qr");
    let qout = &qm.outputs(&qrun)[0][0];
    let got_mem: Vec<u32> = (0..4)
        .map(|i| qout[qm.sent.iter().position(|&x| x == qv + i).expect("mem")])
        .collect();
    let (a, b, c, d) = chacha20::quarter_round(QR[0], QR[1], QR[2], QR[3]);
    assert_eq!(got_mem, vec![a, b, c, d]);

    let crc = lift_clang(ARRAYS_IR, "crc32_buf4").expect("crc");
    let cw = crc.memory.as_ref().expect("wrapped");
    let cc = wf::check(&cw.module).expect("wf");
    let cv = cw.module.vars.len();
    let crecv: Vec<usize> = [0].into_iter().chain(cv..cv + 4).collect();
    let crec = vec![u32::MAX, b'1' as u32, b'2' as u32, b'3' as u32, b'4' as u32];
    let cm = map_mem(&cc, 4, &crecv, &[vec![crec]]).expect("maps crc");
    let crun = cm.plan.execute().expect("runs crc");
    let out_pos = cm
        .sent
        .iter()
        .position(|&x| x == crc.outputs[0])
        .expect("out");
    assert_eq!(!cm.outputs(&crun)[0][0][out_pos], 0x9be3_e0a3);
}

#[test]
fn lifted_clang_c99_struct_kernels_map_end_to_end() {
    let struct_pins: [C99Pin; 6] = [
        ("chacha_qr_struct", 4, 4, 1, 4, 28, 84, 0),
        ("pid_step_q15", 20, 7, 1, 26, 223, 669, 0),
        ("fir4_ctx_q15", 24, 12, 2, 36, 1284, 3852, 348),
        ("crc32_ctx_buf4", 27, 6, 2, 24, 173, 1863, 192),
        ("vec2_mix", 8, 6, 1, 13, 79, 237, 0),
        ("nested_pair_xor", 14, 13, 1, 26, 112, 336, 0),
    ];
    for pin in struct_pins {
        check_c99_kernel(STRUCTS_IR, STRUCTS_GOLDEN, pin, None);
    }
    check_c99_kernel(STRUCTS_IR, STRUCTS_GOLDEN, struct_pins[1], Some(2));
}

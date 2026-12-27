#![doc = "Pure `QF_BV` state-machine encodings for disjoint spatial regions under Law L13."]

use crate::smtlib::{Script, Sort, and, eq, ite};
use crate::spatial_l13_cert::FifoConfig;
use crate::spatial_l13_fifo::{FifoState, SendFault, bv_add, bv_xor, idx_lit, step_send};

const REGION_WORDS: usize = 4;

#[derive(Clone, Debug)]
pub(crate) struct RegionState {
    pub(crate) words: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RegionFault {
    None,
    AliasWriteToRegionB,
}

pub(crate) fn declare_region_state(
    s: &mut Script,
    prefix: &str,
    word_bits: u32,
) -> (RegionState, Vec<String>) {
    let names = ["a0", "a1", "b0", "b1"];
    let mut words = Vec::with_capacity(REGION_WORDS);
    for slot in names {
        words.push(s.declare(&format!("{prefix}_{slot}"), Sort::Bv(word_bits)));
    }
    (
        RegionState {
            words: words.clone(),
        },
        words,
    )
}

fn region_write_word(
    s: &mut Script,
    tag: &str,
    st: &RegionState,
    target_idx: usize,
    val: &str,
    word_bits: u32,
) -> RegionState {
    let target = idx_lit(target_idx);
    let words = st
        .words
        .iter()
        .enumerate()
        .map(|(i, old)| {
            let term = ite(&eq(&target, &idx_lit(i)), val, old);
            s.define(&format!("{tag}_w{i}_"), Sort::Bv(word_bits), &term)
        })
        .collect();
    RegionState { words }
}

pub(crate) fn region_eq(a: &RegionState, b: &RegionState) -> String {
    let parts: Vec<String> = a
        .words
        .iter()
        .zip(&b.words)
        .map(|(u, v)| eq(u, v))
        .collect();
    and(&parts)
}

pub(crate) fn step_region_a(
    s: &mut Script,
    tag: &str,
    st: &RegionState,
    c_ab: &FifoState,
    cfg: FifoConfig,
    fault: RegionFault,
) -> (RegionState, FifoState) {
    let a0_next = s.define(
        &format!("{tag}_a0_"),
        Sort::Bv(cfg.word_bits),
        &bv_add(&st.words[0], &st.words[1]),
    );
    let a1_tx = s.define(
        &format!("{tag}_a1_"),
        Sort::Bv(cfg.word_bits),
        &bv_xor(&st.words[1], &a0_next),
    );
    let st1 = region_write_word(s, &format!("{tag}_w0"), st, 0, &a0_next, cfg.word_bits);
    let (c_ab_next, a1_cleared) =
        step_send(s, &format!("{tag}_cab"), c_ab, &a1_tx, cfg, SendFault::None);
    let st2 = region_write_word(s, &format!("{tag}_w1"), &st1, 1, &a1_cleared, cfg.word_bits);
    let st3 = match fault {
        RegionFault::None => st2,
        RegionFault::AliasWriteToRegionB => {
            let leaked = s.define(
                &format!("{tag}_leak_"),
                Sort::Bv(cfg.word_bits),
                &bv_xor(&st2.words[2], &a0_next),
            );
            region_write_word(s, &format!("{tag}_alias"), &st2, 2, &leaked, cfg.word_bits)
        }
    };
    (st3, c_ab_next)
}

pub(crate) fn step_region_b(
    s: &mut Script,
    tag: &str,
    st: &RegionState,
    c_bc: &FifoState,
    cfg: FifoConfig,
) -> (RegionState, FifoState) {
    let b0_next = s.define(
        &format!("{tag}_b0_"),
        Sort::Bv(cfg.word_bits),
        &bv_xor(&st.words[2], &st.words[3]),
    );
    let b1_tx = s.define(
        &format!("{tag}_b1_"),
        Sort::Bv(cfg.word_bits),
        &bv_add(&st.words[3], &b0_next),
    );
    let st1 = region_write_word(s, &format!("{tag}_w2"), st, 2, &b0_next, cfg.word_bits);
    let (c_bc_next, b1_cleared) =
        step_send(s, &format!("{tag}_cbc"), c_bc, &b1_tx, cfg, SendFault::None);
    let st2 = region_write_word(s, &format!("{tag}_w3"), &st1, 3, &b1_cleared, cfg.word_bits);
    (st2, c_bc_next)
}

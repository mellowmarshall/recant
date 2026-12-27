#![doc = "Pure `QF_BV` state-machine encodings for bounded SPSC ring-buffer FIFOs under Law L13."]

use crate::smtlib::{Script, Sort, and, app, eq, ite, lit, not};
use crate::spatial_l13_cert::FifoConfig;

pub(crate) const INDEX_BITS: u32 = 32;

#[derive(Clone, Debug)]
pub(crate) struct FifoState {
    pub(crate) buf: Vec<String>,
    pub(crate) head: String,
    pub(crate) tail: String,
    pub(crate) count: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SendFault {
    None,
    OffByOneWrap,
    DropCapacityGuard,
    DirtySenderWord,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecvFault {
    None,
    DirtyHeadSlot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnsendFault {
    None,
    SkipTailRetreat,
}

pub(crate) fn bv_add(a: &str, b: &str) -> String {
    app("bvadd", &[a, b])
}

pub(crate) fn bv_sub(a: &str, b: &str) -> String {
    app("bvsub", &[a, b])
}

pub(crate) fn bv_xor(a: &str, b: &str) -> String {
    app("bvxor", &[a, b])
}

pub(crate) fn bv_ult(a: &str, b: &str) -> String {
    app("bvult", &[a, b])
}

pub(crate) fn bv_ule(a: &str, b: &str) -> String {
    app("bvule", &[a, b])
}

pub(crate) fn bv_ugt(a: &str, b: &str) -> String {
    app("bvugt", &[a, b])
}

pub(crate) fn idx_lit(v: usize) -> String {
    lit(INDEX_BITS, v as u64)
}

pub(crate) fn word_lit(bits: u32, v: u64) -> String {
    lit(bits, v)
}

pub(crate) fn inc_mod(s: &mut Script, tag: &str, ptr: &str, capacity: usize) -> String {
    let last = idx_lit(capacity - 1);
    let zero = idx_lit(0);
    let one = idx_lit(1);
    let term = ite(&eq(ptr, &last), &zero, &bv_add(ptr, &one));
    s.define(tag, Sort::Bv(INDEX_BITS), &term)
}

pub(crate) fn dec_mod(s: &mut Script, tag: &str, ptr: &str, capacity: usize) -> String {
    let zero = idx_lit(0);
    let last = idx_lit(capacity - 1);
    let one = idx_lit(1);
    let term = ite(&eq(ptr, &zero), &last, &bv_sub(ptr, &one));
    s.define(tag, Sort::Bv(INDEX_BITS), &term)
}

pub(crate) fn declare_fifo(
    s: &mut Script,
    prefix: &str,
    cfg: FifoConfig,
) -> (FifoState, Vec<String>) {
    let mut inputs = Vec::with_capacity(cfg.capacity + 3);
    let mut buf = Vec::with_capacity(cfg.capacity);
    for i in 0..cfg.capacity {
        let name = s.declare(&format!("{prefix}_b{i}"), Sort::Bv(cfg.word_bits));
        inputs.push(name.clone());
        buf.push(name);
    }
    let head = s.declare(&format!("{prefix}_head"), Sort::Bv(INDEX_BITS));
    let tail = s.declare(&format!("{prefix}_tail"), Sort::Bv(INDEX_BITS));
    let count = s.declare(&format!("{prefix}_count"), Sort::Bv(INDEX_BITS));
    inputs.push(head.clone());
    inputs.push(tail.clone());
    inputs.push(count.clone());
    (
        FifoState {
            buf,
            head,
            tail,
            count,
        },
        inputs,
    )
}

pub(crate) fn fifo_wf(s: &mut Script, tag: &str, q: &FifoState, cfg: FifoConfig) -> String {
    let cap = idx_lit(cfg.capacity);
    let zero_word = word_lit(cfg.word_bits, 0);
    let mut parts = Vec::with_capacity(cfg.capacity + 4);
    parts.push(bv_ult(&q.head, &cap));
    parts.push(bv_ult(&q.tail, &cap));
    parts.push(bv_ule(&q.count, &cap));

    let sum = s.define(
        &format!("{tag}_hc_"),
        Sort::Bv(INDEX_BITS),
        &bv_add(&q.head, &q.count),
    );
    let wrapped = ite(&bv_ult(&sum, &cap), &sum, &bv_sub(&sum, &cap));
    parts.push(eq(&wrapped, &q.tail));

    for (i, slot) in q.buf.iter().enumerate() {
        let slot_idx = idx_lit(i);
        let dist_term = ite(
            &bv_ule(&q.head, &slot_idx),
            &bv_sub(&slot_idx, &q.head),
            &bv_sub(&bv_add(&slot_idx, &cap), &q.head),
        );
        let dist = s.define(&format!("{tag}_d{i}_"), Sort::Bv(INDEX_BITS), &dist_term);
        let occupied = bv_ult(&dist, &q.count);
        parts.push(app("=>", &[&not(&occupied), &eq(slot, &zero_word)]));
    }
    and(&parts)
}

pub(crate) fn fifo_eq(a: &FifoState, b: &FifoState) -> String {
    let mut parts = Vec::with_capacity(a.buf.len() + 3);
    for (u, v) in a.buf.iter().zip(&b.buf) {
        parts.push(eq(u, v));
    }
    parts.push(eq(&a.head, &b.head));
    parts.push(eq(&a.tail, &b.tail));
    parts.push(eq(&a.count, &b.count));
    and(&parts)
}

pub(crate) fn fifo_read_at(q: &FifoState, idx: &str) -> String {
    let n = q.buf.len();
    let mut acc = q.buf[n - 1].clone();
    for i in (0..n - 1).rev() {
        acc = ite(&eq(idx, &idx_lit(i)), &q.buf[i], &acc);
    }
    acc
}

pub(crate) fn fifo_write_at(
    s: &mut Script,
    tag: &str,
    q: &FifoState,
    idx: &str,
    val: &str,
    word_bits: u32,
) -> Vec<String> {
    q.buf
        .iter()
        .enumerate()
        .map(|(i, old)| {
            let term = ite(&eq(idx, &idx_lit(i)), val, old);
            s.define(&format!("{tag}_b{i}_"), Sort::Bv(word_bits), &term)
        })
        .collect()
}

pub(crate) fn step_send(
    s: &mut Script,
    tag: &str,
    q: &FifoState,
    x_in: &str,
    cfg: FifoConfig,
    fault: SendFault,
) -> (FifoState, String) {
    let buf = fifo_write_at(s, tag, q, &q.tail, x_in, cfg.word_bits);
    let tail = match fault {
        SendFault::OffByOneWrap => s.define(
            &format!("{tag}_tail_"),
            Sort::Bv(INDEX_BITS),
            &bv_add(&q.tail, &idx_lit(1)),
        ),
        SendFault::None | SendFault::DropCapacityGuard | SendFault::DirtySenderWord => {
            inc_mod(s, &format!("{tag}_tail_"), &q.tail, cfg.capacity)
        }
    };
    let count = s.define(
        &format!("{tag}_cnt_"),
        Sort::Bv(INDEX_BITS),
        &bv_add(&q.count, &idx_lit(1)),
    );
    let x_out = match fault {
        SendFault::DirtySenderWord => x_in.to_string(),
        SendFault::None | SendFault::OffByOneWrap | SendFault::DropCapacityGuard => {
            word_lit(cfg.word_bits, 0)
        }
    };
    (
        FifoState {
            buf,
            head: q.head.clone(),
            tail,
            count,
        },
        x_out,
    )
}

pub(crate) fn step_unsend(
    s: &mut Script,
    tag: &str,
    q: &FifoState,
    x_in: &str,
    cfg: FifoConfig,
    fault: UnsendFault,
) -> (FifoState, String) {
    let prev_tail = match fault {
        UnsendFault::None => dec_mod(s, &format!("{tag}_ptail_"), &q.tail, cfg.capacity),
        UnsendFault::SkipTailRetreat => q.tail.clone(),
    };
    let popped = s.define(
        &format!("{tag}_pop_"),
        Sort::Bv(cfg.word_bits),
        &fifo_read_at(q, &prev_tail),
    );
    let x_out = s.define(
        &format!("{tag}_x_"),
        Sort::Bv(cfg.word_bits),
        &bv_xor(x_in, &popped),
    );
    let zero_word = word_lit(cfg.word_bits, 0);
    let buf = fifo_write_at(s, tag, q, &prev_tail, &zero_word, cfg.word_bits);
    let count = s.define(
        &format!("{tag}_cnt_"),
        Sort::Bv(INDEX_BITS),
        &bv_sub(&q.count, &idx_lit(1)),
    );
    (
        FifoState {
            buf,
            head: q.head.clone(),
            tail: prev_tail,
            count,
        },
        x_out,
    )
}

pub(crate) fn step_recv(
    s: &mut Script,
    tag: &str,
    q: &FifoState,
    dst_in: &str,
    cfg: FifoConfig,
    fault: RecvFault,
) -> (FifoState, String) {
    let popped = s.define(
        &format!("{tag}_pop_"),
        Sort::Bv(cfg.word_bits),
        &fifo_read_at(q, &q.head),
    );
    let dst_out = s.define(
        &format!("{tag}_dst_"),
        Sort::Bv(cfg.word_bits),
        &bv_xor(dst_in, &popped),
    );
    let zero_word = word_lit(cfg.word_bits, 0);
    let buf = match fault {
        RecvFault::None => fifo_write_at(s, tag, q, &q.head, &zero_word, cfg.word_bits),
        RecvFault::DirtyHeadSlot => q.buf.clone(),
    };
    let head = inc_mod(s, &format!("{tag}_head_"), &q.head, cfg.capacity);
    let count = s.define(
        &format!("{tag}_cnt_"),
        Sort::Bv(INDEX_BITS),
        &bv_sub(&q.count, &idx_lit(1)),
    );
    (
        FifoState {
            buf,
            head,
            tail: q.tail.clone(),
            count,
        },
        dst_out,
    )
}

pub(crate) fn step_unrecv(
    s: &mut Script,
    tag: &str,
    q: &FifoState,
    dst_in: &str,
    cfg: FifoConfig,
) -> (FifoState, String) {
    let prev_head = dec_mod(s, &format!("{tag}_phead_"), &q.head, cfg.capacity);
    let buf = fifo_write_at(s, tag, q, &prev_head, dst_in, cfg.word_bits);
    let count = s.define(
        &format!("{tag}_cnt_"),
        Sort::Bv(INDEX_BITS),
        &bv_add(&q.count, &idx_lit(1)),
    );
    (
        FifoState {
            buf,
            head: prev_head,
            tail: q.tail.clone(),
            count,
        },
        word_lit(cfg.word_bits, 0),
    )
}

pub(crate) fn step_commit(s: &mut Script, tag: &str, q: &FifoState, cfg: FifoConfig) -> FifoState {
    let zero_word = word_lit(cfg.word_bits, 0);
    let buf = fifo_write_at(s, tag, q, &q.head, &zero_word, cfg.word_bits);
    let head = inc_mod(s, &format!("{tag}_head_"), &q.head, cfg.capacity);
    let count = s.define(
        &format!("{tag}_cnt_"),
        Sort::Bv(INDEX_BITS),
        &bv_sub(&q.count, &idx_lit(1)),
    );
    FifoState {
        buf,
        head,
        tail: q.tail.clone(),
        count,
    }
}

pub(crate) fn flip_head_state(
    s: &mut Script,
    tag: &str,
    q: &FifoState,
    cfg: FifoConfig,
) -> FifoState {
    let head_val = s.define(
        &format!("{tag}_hv_"),
        Sort::Bv(cfg.word_bits),
        &fifo_read_at(q, &q.head),
    );
    let flipped = s.define(
        &format!("{tag}_hf_"),
        Sort::Bv(cfg.word_bits),
        &bv_xor(&head_val, &word_lit(cfg.word_bits, 1)),
    );
    let buf = fifo_write_at(s, tag, q, &q.head, &flipped, cfg.word_bits);
    FifoState {
        buf,
        head: q.head.clone(),
        tail: q.tail.clone(),
        count: q.count.clone(),
    }
}

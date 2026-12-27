#![doc = "Independent concrete replay. Use host integers for indices and physical writes, never SMT terms."]

use super::{Law, verify::Model};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Ring {
    head: usize,
    tail: usize,
    len: usize,
    buf: Vec<u32>,
}

impl Ring {
    fn read(m: &Model, prefix: &str, n: usize) -> Self {
        Self {
            head: m[&format!("{prefix}_head")] as usize,
            tail: m[&format!("{prefix}_tail")] as usize,
            len: m[&format!("{prefix}_len")] as usize,
            buf: (0..n).map(|i| m[&format!("{prefix}_b{i}")]).collect(),
        }
    }

    fn valid(&self) -> bool {
        let n = self.buf.len();
        self.head < n
            && self.len <= n
            && self.tail == (self.head + self.len) % n
            && (self.len..n).all(|i| self.buf[(self.head + i) % n] == 0)
    }

    fn push(&mut self, word: u32, front: bool) {
        let n = self.buf.len();
        if front {
            self.head = (self.head + n - 1) % n;
            self.buf[self.head] = word;
        } else {
            self.buf[self.tail] = word;
            self.tail = (self.tail + 1) % n;
        }
        self.len += 1;
    }

    fn pop(&mut self, back: bool, clear: bool) -> u32 {
        let n = self.buf.len();
        let at = if back {
            self.tail = (self.tail + n - 1) % n;
            self.tail
        } else {
            let at = self.head;
            self.head = (self.head + 1) % n;
            at
        };
        self.len -= 1;
        let value = self.buf[at];
        if clear {
            self.buf[at] = 0;
        }
        value
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Lane(Ring, u32);

impl Lane {
    fn ready(&self, op: u32) -> bool {
        match op {
            0 | 3 => self.0.len < self.0.buf.len(),
            1 | 2 => self.0.len > 0 && self.1 == 0,
            4 => self.0.len > 0,
            5 => true,
            _ => false,
        }
    }

    fn run(&mut self, op: u32) {
        if !self.ready(op) {
            return;
        }
        match op {
            0 | 3 => self.0.push(std::mem::take(&mut self.1), op == 3),
            1 | 2 => self.1 = self.0.pop(op == 2, true),
            4 => {
                self.0.pop(false, true);
            }
            5 => self.1 = !self.1,
            _ => unreachable!(),
        }
    }
}

fn routed(law: Law, q: Ring, p: Ring, w: usize, m: &Model) -> bool {
    let a = m["a"] as usize;
    let b = m["b"] as usize;
    let op = m["op_a"];
    let lanes = [Lane(q, m["x"]), Lane(p, m["y"])];
    if a > 1 || b > 1 || !lanes[a].ready(op) {
        return false;
    }
    let mut ab = lanes.clone();
    ab[a].run(op);
    if law == Law::Isolation {
        ab[a].1 &= u32::MAX >> (32 - w);
        return a != b && ab[a] != lanes[b];
    }
    let other = m["op_b"];
    if op > 4 || other > 4 || !lanes[b].ready(other) {
        return false;
    }
    ab[b].run(other);
    let mut ba = lanes;
    ba[b].run(other);
    ba[a].run(op);
    a == b && ab != ba
}

pub(super) fn violates(law: Law, n: usize, w: usize, m: &Model) -> bool {
    use Law::*;
    if law == Optical {
        let native = u64::from(m["OpticalWdm"]);
        let charge = u64::from(m["c_eoe"]);
        return charge > 0
            && ["SyncWire", "HybridBond", "SerDes"]
                .into_iter()
                .all(|link| {
                    let base = u64::from(m[link]);
                    native <= base && base + charge > native
                })
            && u64::from(m["SerDes"]) <= native;
    }
    let mut q = Ring::read(m, "q", n);
    if !q.valid() {
        return false;
    }
    if law == Single {
        return n == 1 && q.len == 1;
    }
    if matches!(law, Commit | Isolation | Disjoint) {
        let mut p = Ring::read(m, "p", n);
        if !p.valid() {
            return false;
        }
        if law == Commit {
            return q.len > 0
                && p.len > 0
                && m["channel_q"] == m["channel_p"]
                && q != p
                && q.pop(false, true) != p.pop(false, true)
                && q == p;
        }
        return routed(law, q, p, w, m);
    }
    let x = m["x"];
    match law {
        Send if q.len < n => {
            let before = q.clone();
            q.push(x, false);
            q.valid() && q.pop(true, true) == x && q == before && x != 0
        }
        Recv if q.len > 0 => {
            let before = q.clone();
            let word = q.pop(false, true);
            q.push(word, true);
            q == before && x != 0
        }
        Unsend if q.len > 0 && x == 0 => {
            let before = q.clone();
            q.pop(true, true);
            q.push(0, false);
            before != q
        }
        Unrecv if q.len < n => {
            q.head = q.head.wrapping_sub(1) & 15;
            q.len += 1;
            if q.head < n {
                q.buf[q.head] = x;
            }
            !q.valid()
        }
        EmptySlots if q.len > 0 => {
            q.pop(false, false);
            !q.valid()
        }
        Narrow if q.len < n => {
            let bits = m["bits"];
            if bits == 0 || bits as usize >= w || q.buf.iter().any(|v| v >> bits != 0) {
                return false;
            }
            q.push(x, false);
            q.buf.iter().any(|v| v >> bits != 0)
        }
        Concurrent if q.len > 0 => {
            let mut rs = q.clone();
            q.push(x, false);
            let first = q.pop(false, true);
            let second = rs.pop(false, true);
            rs.push(x, false);
            x != second && (first != second || q != rs)
        }
        _ => false,
    }
}

//! Re-execute the faulty machine with native word exchanges and indices.
//! Build the reference queue by walking the slots, then use Vec operations.

use super::{Law, Model};
use std::mem::replace;

#[derive(Clone, PartialEq, Eq)]
struct Ring {
    slots: Vec<u32>,
    h: usize,
    t: usize,
    k: usize,
    committed: bool,
}

impl Ring {
    fn alpha(&self) -> Option<Vec<u32>> {
        let n = self.slots.len();
        if self.h >= n || self.t >= n || self.k > n {
            return None;
        }
        let mut linear = self.slots.clone();
        linear.rotate_left(self.h);
        if (self.h + self.k) % n != self.t || linear[self.k..].iter().any(|&v| v != 0) {
            return None;
        }
        linear.truncate(self.k);
        Some(linear)
    }

    fn send(&mut self, x: u32, fault: Option<Law>) -> u32 {
        let i = if fault == Some(Law::Commute) {
            self.h
        } else {
            self.t
        };
        self.t += 1;
        if fault != Some(Law::Send) {
            self.t %= self.slots.len();
        }
        if fault != Some(Law::SendUndo) {
            self.k += 1;
        }
        replace(&mut self.slots[i], x)
    }

    fn recv(&mut self, fault: Option<Law>) -> u32 {
        let value = self.slots[self.h];
        if fault != Some(Law::Recv) {
            self.slots[self.h] = 0;
        }
        self.h = (self.h + 1) % self.slots.len();
        if fault != Some(Law::RecvUndo) {
            self.k -= 1;
        }
        value
    }

    fn unsend(&mut self, fault: Option<Law>) -> Option<u32> {
        let n = self.slots.len();
        self.t = match fault {
            Some(Law::Unsend) if n == 1 => self.t.checked_sub(1)?,
            Some(Law::Unsend) => (self.h + n - 1) % n,
            _ => (self.t + n - 1) % n,
        };
        self.k -= 1;
        Some(replace(&mut self.slots[self.t], 0))
    }

    fn unrecv(&mut self, x: u32, fault: Option<Law>) -> Option<u32> {
        let n = self.slots.len();
        self.h = if fault == Some(Law::Unrecv) {
            self.h.checked_sub(1)?
        } else {
            (self.h + n - 1) % n
        };
        self.k += 1;
        Some(replace(&mut self.slots[self.h], x))
    }

    fn commute(&self, x: u32, fault: Option<Law>) -> bool {
        let (mut sr, mut rs) = (self.clone(), self.clone());
        let src1 = sr.send(x, fault);
        let dst2 = rs.recv(fault);
        if sr.alpha().is_none() || rs.alpha().is_none() {
            return false;
        }
        let dst1 = sr.recv(fault);
        let src2 = rs.send(x, fault);
        self.h != self.t
            && sr == rs
            && sr.alpha().is_some()
            && src1 == 0
            && src2 == 0
            && dst1 == dst2
    }
}

pub(super) fn violates(law: Law, n: usize, m: &Model) -> bool {
    !violation(law, n, m, None) && violation(law, n, m, Some(law))
}

fn violation(law: Law, n: usize, m: &Model, fault: Option<Law>) -> bool {
    use Law::*;
    if law == Project {
        return project(n, m, fault);
    }
    let original = Ring {
        slots: (0..n).map(|i| m[&format!("b{i}")]).collect(),
        h: m["h"] as usize,
        t: m["t"] as usize,
        k: m["k"] as usize,
        committed: m["committed"] == 1,
    };
    let mut p = original.clone();
    let Some(mut seq) = p.alpha() else {
        return false;
    };
    let room = p.k < n;
    let data = p.k > 0;
    let open = !p.committed;
    let enabled = match law {
        Send => room,
        Recv => data && m["dst"] == 0,
        Unsend => open && data,
        Unrecv | SendUndo => open && room,
        RecvUndo => open && data && m["dst"] == 0,
        Commute => data && room && m["dst"] == 0,
        Target | Output => data,
        _ => true,
    };
    if !enabled {
        return false;
    }
    match law {
        Send => {
            seq.push(m["x"]);
            let src = p.send(m["x"], fault);
            src != 0
                || p.alpha() != Some(seq)
                || p.h != original.h
                || p.committed != original.committed
        }
        Recv => {
            let dst = p.recv(fault);
            dst != seq.remove(0) || p.slots[original.h] != 0 || p.alpha() != Some(seq)
        }
        Unsend => {
            let src = p.unsend(fault);
            src != seq.pop()
                || p.alpha() != Some(seq)
                || p.send(src.unwrap(), fault) != 0
                || p != original
        }
        Unrecv => {
            seq.insert(0, m["x"]);
            p.unrecv(m["x"], fault) != Some(0)
                || p.alpha() != Some(seq)
                || p.recv(fault) != m["x"]
                || p != original
        }
        SendUndo => {
            let src = p.send(m["x"], fault);
            src != 0
                || p.alpha().is_none()
                || p.k == 0
                || p.unsend(fault) != Some(m["x"])
                || p != original
        }
        RecvUndo => {
            let dst = p.recv(fault);
            p.alpha().is_none() || p.k == n || p.unrecv(dst, fault) != Some(0) || p != original
        }
        Space | Data | Single | Target => {
            let allow_send = room || matches!(fault, Some(Space | Single));
            let allow_recv = data || fault == Some(Data);
            match law {
                Space => allow_send != (seq.len() < n) || (allow_send && p.slots[p.t] != 0),
                Data => allow_recv == seq.is_empty(),
                Single => allow_send && allow_recv,
                Target => (allow_recv && (fault == Some(Target) || m["x"] == 0)) != (m["x"] == 0),
                _ => unreachable!(),
            }
        }
        Commute => !p.commute(m["x"], fault),
        Commit => {
            p.committed = true;
            let reversible = !p.committed || fault == Some(Commit);
            let uncommit = p.committed && reversible;
            let unsend = data && reversible;
            let unrecv = room && reversible;
            uncommit || unsend || unrecv || p.alpha() != Some(seq)
        }
        Output => {
            let emitted = p.recv(fault);
            p.committed = true;
            let receipt = if fault == Some(Output) { 0 } else { emitted };
            receipt != seq.remove(0) || p.alpha() != Some(seq)
        }
        Project => unreachable!(),
        Rebuild => {
            seq.resize(n, 0);
            seq.rotate_right(p.h);
            if fault == Some(Rebuild) {
                seq[0] = 0;
            }
            p.slots != seq
        }
    }
}

fn project(n: usize, m: &Model, fault: Option<Law>) -> bool {
    let h = m["h"] as usize;
    let k = m["k"] as usize;
    let seq: Vec<_> = (0..n).map(|i| m[&format!("a{i}")]).collect();
    if h >= n || k > n || seq[k..].iter().any(|&x| x != 0) {
        return false;
    }
    let mut slots = seq.clone();
    slots.rotate_right(h);
    let ring = Ring {
        slots,
        h,
        t: (h + k) % n,
        k,
        committed: m["committed"] == 1,
    };
    let Some(mut projected) = ring.alpha() else {
        return true;
    };
    if fault == Some(Law::Project)
        && let Some(first) = projected.first_mut()
    {
        *first = 0;
    }
    projected != seq[..k]
}

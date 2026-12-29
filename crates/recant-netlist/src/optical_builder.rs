#![doc = "Stateful reversible gate builder with known-bit constant folding, scratch pool, and Takahashi zero-ancilla arithmetic."]

use crate::optical::{MAX_OPTICAL_GATES, RevCircuit, RevGate, RevGateCounts};

pub(crate) fn gate_mentions_wire(gate: RevGate, wire: usize) -> bool {
    match gate {
        RevGate::Not { target } | RevGate::OeoAbsorb { target } => target == wire,
        RevGate::Swap { a, b } => a == wire || b == wire,
        RevGate::Cnot { control, target } => control == wire || target == wire,
        RevGate::Toffoli {
            control1,
            control2,
            target,
        } => control1 == wire || control2 == wire || target == wire,
        RevGate::Fredkin { control, a, b } => control == wire || a == wire || b == wire,
    }
}

#[derive(Clone)]
pub(crate) struct RevBuilder {
    pub(crate) vars: Vec<String>,
    pub(crate) width: usize,
    pub(crate) zero_vars: Vec<usize>,
    pub(crate) store_bits: usize,
    pub(crate) total_bits: usize,
    pub(crate) known: Vec<Option<bool>>,
    pub(crate) free_scratch: Vec<usize>,
    pub(crate) gates: Vec<RevGate>,
    pub(crate) gate_counts: RevGateCounts,
    pub(crate) staged: bool,
    pub(crate) ready: Vec<usize>,
}

impl RevBuilder {
    pub(crate) fn new(vars: Vec<String>, width: usize, zero_vars: Vec<usize>) -> Self {
        let store_bits = vars.len() * width;
        let mut known = vec![None; store_bits];
        for &z in &zero_vars {
            for b in 0..width {
                known[z * width + b] = Some(false);
            }
        }
        Self {
            vars,
            width,
            zero_vars,
            store_bits,
            total_bits: store_bits,
            known,
            free_scratch: Vec::new(),
            gates: Vec::new(),
            gate_counts: RevGateCounts::default(),
            staged: false,
            ready: vec![0; store_bits],
        }
    }

    pub(crate) fn fork_empty(&self) -> Self {
        Self {
            vars: self.vars.clone(),
            width: self.width,
            zero_vars: self.zero_vars.clone(),
            store_bits: self.store_bits,
            total_bits: self.total_bits,
            known: self.known.clone(),
            free_scratch: self.free_scratch.clone(),
            gates: Vec::new(),
            gate_counts: RevGateCounts::default(),
            staged: self.staged,
            ready: self.ready.clone(),
        }
    }

    pub(crate) fn sync_scratch_from(&mut self, other: &Self) {
        if other.total_bits > self.total_bits {
            self.total_bits = other.total_bits;
            self.known.resize(self.total_bits, Some(false));
            self.ready.resize(self.total_bits, 0);
        }
        self.free_scratch = other.free_scratch.clone();
    }

    pub(crate) fn alloc_scratch(&mut self) -> usize {
        if let Some(w) = self.free_scratch.pop() {
            self.known[w] = Some(false);
            return w;
        }
        let w = self.total_bits;
        self.total_bits += 1;
        self.known.push(Some(false));
        self.ready.push(0);
        w
    }

    pub(crate) fn free_scratch(&mut self, w: usize) {
        self.known[w] = Some(false);
        self.free_scratch.push(w);
    }

    pub(crate) fn alloc_scratch_disjoint(&mut self, a: &[RevGate], b: &[RevGate]) -> usize {
        let pos = self.free_scratch.iter().rposition(|&w| {
            !a.iter().any(|&g| gate_mentions_wire(g, w))
                && !b.iter().any(|&g| gate_mentions_wire(g, w))
        });
        if let Some(idx) = pos {
            let w = self.free_scratch.remove(idx);
            self.known[w] = Some(false);
            return w;
        }
        let w = self.total_bits;
        self.total_bits += 1;
        self.known.push(Some(false));
        self.ready.push(0);
        w
    }

    pub(crate) fn push_raw(&mut self, gate: RevGate) -> Result<(), String> {
        if self.gates.len() >= MAX_OPTICAL_GATES {
            return Err(format!(
                "optical circuit exceeded {MAX_OPTICAL_GATES} reversible gates"
            ));
        }
        self.advance(gate);
        self.gates.push(gate);
        self.gate_counts.record(gate);
        Ok(())
    }

    pub(crate) fn emit_not(&mut self, target: usize) -> Result<(), String> {
        self.push_raw(RevGate::Not { target })?;
        if let Some(b) = self.known[target] {
            self.known[target] = Some(!b);
        }
        Ok(())
    }

    pub(crate) fn emit_swap(&mut self, a: usize, b: usize) -> Result<(), String> {
        if a == b {
            return Ok(());
        }
        if self.known[a].is_some() && self.known[a] == self.known[b] {
            return Ok(());
        }
        self.push_raw(RevGate::Swap { a, b })?;
        self.known.swap(a, b);
        Ok(())
    }

    pub(crate) fn emit_cnot(&mut self, control: usize, target: usize) -> Result<(), String> {
        match self.known[control] {
            Some(false) => Ok(()),
            Some(true) => self.emit_not(target),
            None => {
                self.push_raw(RevGate::Cnot { control, target })?;
                self.known[target] = None;
                Ok(())
            }
        }
    }

    pub(crate) fn emit_toffoli(
        &mut self,
        control1: usize,
        control2: usize,
        target: usize,
    ) -> Result<(), String> {
        match (self.known[control1], self.known[control2]) {
            (Some(false), _) | (_, Some(false)) => Ok(()),
            (Some(true), _) => self.emit_cnot(control2, target),
            (_, Some(true)) => self.emit_cnot(control1, target),
            (None, None) => {
                self.push_raw(RevGate::Toffoli {
                    control1,
                    control2,
                    target,
                })?;
                self.known[target] = None;
                Ok(())
            }
        }
    }

    pub(crate) fn emit_fredkin(
        &mut self,
        control: usize,
        a: usize,
        b: usize,
    ) -> Result<(), String> {
        if a == b {
            return Ok(());
        }
        if self.known[a].is_some() && self.known[a] == self.known[b] {
            return Ok(());
        }
        match self.known[control] {
            Some(false) => Ok(()),
            Some(true) => self.emit_swap(a, b),
            None => {
                self.push_raw(RevGate::Fredkin { control, a, b })?;
                self.known[a] = None;
                self.known[b] = None;
                Ok(())
            }
        }
    }

    pub(crate) fn emit_oeo_absorb(&mut self, target: usize) -> Result<(), String> {
        self.push_raw(RevGate::OeoAbsorb { target })?;
        self.known[target] = Some(false);
        Ok(())
    }

    pub(crate) fn emit_controlled_seq(
        &mut self,
        ctrl: usize,
        seq: &[RevGate],
    ) -> Result<(), String> {
        let needs_tmp = seq
            .iter()
            .any(|g| matches!(g, RevGate::Toffoli { .. } | RevGate::Fredkin { .. }));
        let tmp = if needs_tmp {
            let ctrl_guard = [RevGate::Not { target: ctrl }];
            Some(self.alloc_scratch_disjoint(seq, &ctrl_guard))
        } else {
            None
        };
        let res = self.emit_controlled_seq_inner(ctrl, seq, tmp);
        if let Some(w) = tmp {
            self.free_scratch(w);
        }
        res
    }

    fn emit_controlled_seq_inner(
        &mut self,
        ctrl: usize,
        seq: &[RevGate],
        tmp: Option<usize>,
    ) -> Result<(), String> {
        for &gate in seq {
            match gate {
                RevGate::Not { target } => {
                    self.push_raw(RevGate::Cnot {
                        control: ctrl,
                        target,
                    })?;
                    self.known[target] = None;
                }
                RevGate::Swap { a, b } => {
                    self.push_raw(RevGate::Fredkin {
                        control: ctrl,
                        a,
                        b,
                    })?;
                    self.known[a] = None;
                    self.known[b] = None;
                }
                RevGate::Cnot { control, target } => {
                    self.push_raw(RevGate::Toffoli {
                        control1: ctrl,
                        control2: control,
                        target,
                    })?;
                    self.known[target] = None;
                }
                RevGate::Toffoli {
                    control1,
                    control2,
                    target,
                } => {
                    let t = tmp.expect("tmp allocated for controlled toffoli");
                    self.push_raw(RevGate::Toffoli {
                        control1: ctrl,
                        control2: control1,
                        target: t,
                    })?;
                    self.push_raw(RevGate::Toffoli {
                        control1: t,
                        control2,
                        target,
                    })?;
                    self.push_raw(RevGate::Toffoli {
                        control1: ctrl,
                        control2: control1,
                        target: t,
                    })?;
                    self.known[target] = None;
                }
                RevGate::Fredkin { control, a, b } => {
                    let t = tmp.expect("tmp allocated for controlled fredkin");
                    self.push_raw(RevGate::Toffoli {
                        control1: ctrl,
                        control2: control,
                        target: t,
                    })?;
                    self.push_raw(RevGate::Fredkin { control: t, a, b })?;
                    self.push_raw(RevGate::Toffoli {
                        control1: ctrl,
                        control2: control,
                        target: t,
                    })?;
                    self.known[a] = None;
                    self.known[b] = None;
                }
                RevGate::OeoAbsorb { .. } => {
                    return Err(
                        "burn inside a data-dependent branch is not supported in optical synthesis"
                            .into(),
                    );
                }
            }
        }
        Ok(())
    }

    pub(crate) fn known_word(&self, wires: &[usize]) -> Option<u32> {
        let mut acc = 0u32;
        for (i, &w) in wires.iter().enumerate() {
            if self.known[w]? {
                acc |= 1u32 << i;
            }
        }
        Some(acc)
    }

    pub(crate) fn emit_const_update(
        &mut self,
        wires: &[usize],
        old: u32,
        new: u32,
    ) -> Result<(), String> {
        let diff = old ^ new;
        for (i, &w) in wires.iter().enumerate() {
            if (diff >> i) & 1 == 1 {
                self.emit_not(w)?;
            }
        }
        Ok(())
    }

    pub(crate) fn emit_add_inplace(&mut self, a: &[usize], b: &[usize]) -> Result<(), String> {
        let w = a.len();
        if w == 0 {
            return Ok(());
        }
        if let (Some(av), Some(bv)) = (self.known_word(a), self.known_word(b)) {
            let mask = if w >= 32 { u32::MAX } else { (1u32 << w) - 1 };
            return self.emit_const_update(b, bv, bv.wrapping_add(av) & mask);
        }
        if w == 1 {
            return self.emit_cnot(a[0], b[0]);
        }
        if self.staged {
            return self.emit_carry_add(a, b);
        }
        let saved_a: Vec<Option<bool>> = a.iter().map(|&wire| self.known[wire]).collect();
        for i in 1..w - 1 {
            self.emit_cnot(a[i], b[i])?;
        }
        for i in (1..w - 1).rev() {
            self.emit_cnot(a[i], a[i + 1])?;
        }
        for i in 0..w - 1 {
            self.emit_toffoli(b[i], a[i], a[i + 1])?;
        }
        self.emit_cnot(a[w - 1], b[w - 1])?;
        self.emit_toffoli(b[w - 2], a[w - 2], a[w - 1])?;
        for i in (1..w - 1).rev() {
            self.emit_cnot(a[i], b[i])?;
            self.emit_toffoli(b[i - 1], a[i - 1], a[i])?;
        }
        for i in 1..w - 1 {
            self.emit_cnot(a[i], a[i + 1])?;
        }
        for i in 0..w - 1 {
            self.emit_cnot(a[i], b[i])?;
        }
        for (&wire, k) in a.iter().zip(saved_a) {
            self.known[wire] = k;
        }
        Ok(())
    }

    pub(crate) fn emit_sub_inplace(&mut self, a: &[usize], b: &[usize]) -> Result<(), String> {
        let w = a.len();
        if w == 0 {
            return Ok(());
        }
        if let (Some(av), Some(bv)) = (self.known_word(a), self.known_word(b)) {
            let mask = if w >= 32 { u32::MAX } else { (1u32 << w) - 1 };
            return self.emit_const_update(b, bv, bv.wrapping_sub(av) & mask);
        }
        if w == 1 {
            return self.emit_cnot(a[0], b[0]);
        }
        if self.staged {
            return self.emit_carry_sub(a, b);
        }
        let saved_a: Vec<Option<bool>> = a.iter().map(|&wire| self.known[wire]).collect();
        for i in (0..w - 1).rev() {
            self.emit_cnot(a[i], b[i])?;
        }
        for i in (1..w - 1).rev() {
            self.emit_cnot(a[i], a[i + 1])?;
        }
        for i in 1..w - 1 {
            self.emit_toffoli(b[i - 1], a[i - 1], a[i])?;
            self.emit_cnot(a[i], b[i])?;
        }
        self.emit_toffoli(b[w - 2], a[w - 2], a[w - 1])?;
        self.emit_cnot(a[w - 1], b[w - 1])?;
        for i in (0..w - 1).rev() {
            self.emit_toffoli(b[i], a[i], a[i + 1])?;
        }
        for i in 1..w - 1 {
            self.emit_cnot(a[i], a[i + 1])?;
        }
        for i in (1..w - 1).rev() {
            self.emit_cnot(a[i], b[i])?;
        }
        for (&wire, k) in a.iter().zip(saved_a) {
            self.known[wire] = k;
        }
        Ok(())
    }

    pub(crate) fn emit_rotl(&mut self, wires: &[usize], k: usize) -> Result<(), String> {
        let n = wires.len();
        if n == 0 || k.is_multiple_of(n) {
            return Ok(());
        }
        let off = n - (k % n);
        let mut visited = vec![false; n];
        for start in 0..n {
            if visited[start] {
                continue;
            }
            let mut cycle = Vec::new();
            let mut cur = start;
            while !visited[cur] {
                visited[cur] = true;
                cycle.push(cur);
                cur = (cur + off) % n;
            }
            for pair in cycle.windows(2) {
                self.emit_swap(wires[pair[0]], wires[pair[1]])?;
            }
        }
        Ok(())
    }

    pub(crate) fn finish(self) -> Result<RevCircuit, String> {
        let scratch_bits = self.total_bits - self.store_bits;
        RevCircuit::from_gates(
            self.vars,
            self.width,
            self.zero_vars,
            scratch_bits,
            self.gates,
        )
    }
}

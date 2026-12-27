use super::BridgeSpec;

/// State at a bridge clock edge. Both rails are zero in unused slots.
/// Stalls and rejected requests leave the entire state unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BridgeSim {
    slots: Vec<(u32, u32)>,
    head: usize,
    tail: usize,
    count: usize,
    mask: u32,
    allow_commit_horizon: bool,
}

impl BridgeSim {
    /// Reset both pointers and discharge every slot.
    pub fn new(spec: &BridgeSpec) -> Result<Self, &'static str> {
        spec.validate()?;
        Ok(Self {
            slots: vec![(0, 0); spec.capacity],
            head: 0,
            tail: 0,
            count: 0,
            mask: spec.mask(),
            allow_commit_horizon: spec.allow_commit_horizon,
        })
    }

    /// Index of the oldest word.
    pub fn head(&self) -> usize {
        self.head
    }

    /// Next append position.
    pub fn tail(&self) -> usize {
        self.tail
    }

    /// Number of occupied slots.
    pub fn count(&self) -> usize {
        self.count
    }

    /// Physical order, each pair is (true, complement).
    pub fn slots(&self) -> &[(u32, u32)] {
        &self.slots
    }

    /// A free slot exists at the back.
    pub fn can_send(&self) -> bool {
        self.count < self.slots.len()
    }

    /// There is a word at the front.
    pub fn can_recv(&self) -> bool {
        self.count != 0
    }

    /// There is a word at the back.
    pub fn can_unsend(&self) -> bool {
        self.can_recv()
    }

    /// A free slot exists before the front.
    pub fn can_unrecv(&self) -> bool {
        self.can_send()
    }

    /// Check occupancy, pointer agreement, active rails and zero garbage.
    pub fn check(&self) -> Result<(), &'static str> {
        let n = self.slots.len();
        if self.count > n || self.head >= n || (self.head + self.count) % n != self.tail {
            return Err("inconsistent ring pointers");
        }
        for offset in 0..n {
            let (t, c) = self.slots[(self.head + offset) % n];
            if offset < self.count {
                if t ^ c != self.mask || t & c != 0 {
                    return Err("invalid occupied rails");
                }
            } else if (t, c) != (0, 0) {
                return Err("charged vacant slot");
            }
        }
        Ok(())
    }

    fn store(&mut self, i: usize, word: u32) -> Result<(), &'static str> {
        if !self.can_send() {
            return Err("full bridge");
        }
        if word > self.mask || self.slots[i] != (0, 0) {
            return Err("invalid word or occupied slot");
        }
        self.slots[i] = (word, word ^ self.mask);
        self.count += 1;
        Ok(())
    }

    fn take(&mut self, i: usize) -> Result<u32, &'static str> {
        if !self.can_recv() {
            return Err("empty bridge");
        }
        self.count -= 1;
        Ok(std::mem::take(&mut self.slots[i]).0)
    }

    /// Append a word at the tail.
    pub fn send(&mut self, word: u32) -> Result<(), &'static str> {
        self.store(self.tail, word)?;
        self.tail = (self.tail + 1) % self.slots.len();
        Ok(())
    }

    /// Consume and discharge the oldest word.
    pub fn recv(&mut self) -> Result<u32, &'static str> {
        let word = self.take(self.head)?;
        self.head = (self.head + 1) % self.slots.len();
        Ok(word)
    }

    /// Undo a send and recover the newest word.
    pub fn unsend(&mut self) -> Result<u32, &'static str> {
        let i = (self.tail + self.slots.len() - 1) % self.slots.len();
        let word = self.take(i)?;
        self.tail = i;
        Ok(word)
    }

    /// Restore a received word immediately before the head.
    pub fn unrecv(&mut self, word: u32) -> Result<(), &'static str> {
        let i = (self.head + self.slots.len() - 1) % self.slots.len();
        self.store(i, word)?;
        self.head = i;
        Ok(())
    }

    /// Deliver the oldest word to the external horizon. No undo is recorded.
    pub fn commit(&mut self) -> Result<u32, &'static str> {
        if !self.allow_commit_horizon {
            return Err("commit horizon disabled");
        }
        self.recv()
    }
}

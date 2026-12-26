//! Sparse projection banks for attention and feed-forward coupling.
//! Each projection and its inverse enter and leave with every slot parked.

use crate::emit::ProcWriter;
use crate::transformer_parked::TransformerParkPolicy;

pub(crate) const LOADER: &str = "weight_load";

pub(crate) enum WeightBank {
    Shared { capacity: usize },
    Dedicated { addresses: Vec<u32> },
}

pub(crate) struct Projection {
    shared: bool,
    slots: Vec<Option<usize>>,
}

impl WeightBank {
    pub(crate) fn new(policy: TransformerParkPolicy) -> Self {
        match policy {
            TransformerParkPolicy::SharedBank => Self::Shared { capacity: 0 },
            TransformerParkPolicy::PerLayer => Self::Dedicated { addresses: vec![] },
        }
    }

    pub(crate) fn words(&self) -> usize {
        match self {
            Self::Shared { capacity } => *capacity,
            Self::Dedicated { addresses } => addresses.len(),
        }
    }

    /// Elide the same zero-point-adjusted zeros as the ordinary dense MAC.
    /// Shared slots are cleared before any subsequent projection can reuse them.
    pub(crate) fn projection(
        &mut self,
        out: &mut String,
        tag: &str,
        base: u32,
        weights: &[u32],
    ) -> Projection {
        let mut local = Vec::new();
        let addresses = match self {
            Self::Shared { .. } => &mut local,
            Self::Dedicated { addresses } => addresses,
        };
        let slots = weights
            .iter()
            .enumerate()
            .map(|(i, &w)| {
                (w != 0).then(|| {
                    let slot = addresses.len();
                    addresses.push(base + i as u32);
                    slot
                })
            })
            .collect();
        if let Self::Shared { capacity } = self {
            *capacity = (*capacity).max(local.len());
            let mut loader = ProcWriter::start(out, format_args!("{tag}_load"));
            if local.is_empty() {
                loader.stmt(format_args!("skip"));
            }
            for (i, addr) in local.iter().enumerate() {
                loader.stmt(format_args!("wake wt{i}; wt{i} ^= m[{addr}]; park wt{i}"));
            }
            loader.finish();
        }
        Projection {
            shared: matches!(self, Self::Shared { .. }),
            slots,
        }
    }

    /// Main calls this once from the all-live store and uncalls it at exit.
    pub(crate) fn write_loader(&self, out: &mut String) -> &'static str {
        let mut loader = ProcWriter::start(out, format_args!("{LOADER}"));
        if self.words() == 0 {
            loader.stmt(format_args!("skip"));
        }
        for i in 0..self.words() {
            if let Self::Dedicated { addresses } = self {
                loader.stmt(format_args!("wt{i} ^= m[{}]", addresses[i]));
            }
            loader.stmt(format_args!("park wt{i}"));
        }
        loader.finish();
        LOADER
    }
}

impl Projection {
    pub(crate) fn load(&self, pw: &mut ProcWriter<'_>, tag: &str, direction: &str) {
        if self.shared {
            pw.stmt(format_args!("{direction} {tag}_load"));
        }
    }

    pub(crate) fn write_mac(
        &self,
        pw: &mut ProcWriter<'_>,
        bias: u32,
        offset: usize,
        inputs: &[String],
    ) {
        pw.stmt(format_args!("acc ^= m[{bias}]"));
        for (slot, x) in self.slots[offset..].iter().zip(inputs) {
            if let Some(i) = slot {
                pw.stmt(format_args!("wake wt{i}; acc += {x} * wt{i}; park wt{i}"));
            }
        }
    }
}

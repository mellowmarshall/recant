use super::{Contract, Lifted};
use recant_mir::wf::{self, Checked, WfError};

impl Lifted {
    /// The store index of the output of a one-word program under the copy
    /// contract (the variable after the inputs). It panics on any other
    /// program: a consuming program's results are in input variables and
    /// a program of several words has several outputs ([`Lifted::outputs`]
    /// names them all).
    pub fn out(&self) -> usize {
        assert!(
            self.contract == Contract::Copy && self.outputs.len() == 1,
            "Lifted::out: a one-word copy program only (contract {:?}, {} outputs)",
            self.contract,
            self.outputs.len()
        );
        self.outputs[0]
    }

    /// The start store: the inputs (each cut to its width), then zeros.
    pub fn store(&self, args: &[u32]) -> Vec<u32> {
        let mut s: Vec<u32> = args
            .iter()
            .zip(&self.inputs)
            .map(|(a, w)| a & crate::ops::mask(*w))
            .collect();
        s.resize(self.module.vars.len(), 0);
        s
    }

    /// The lifter's entry contract: per variable, the bits that
    /// [`Lifted::store`] makes 0 for every input (each input's bits at and
    /// above its width, all of every other variable), as
    /// `recant_opt::pipeline::optimize_under` reads it. It is the
    /// complement of the start store from all-ones inputs.
    pub fn contract(&self) -> Vec<u32> {
        let ones = vec![u32::MAX; self.inputs.len()];
        self.store(&ones).iter().map(|w| !w).collect()
    }

    /// The checked R-MIR module, for `recant_mir::interp::run` (`lift`
    /// already checked it once).
    pub fn checked(&self) -> Result<Checked<'_>, Vec<WfError>> {
        wf::check(&self.module)
    }
}

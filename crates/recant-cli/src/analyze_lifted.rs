#![doc = "Repeated analysis sessions for already-lifted LLVM IR functions (`LiftedSession` and `analyze_lifted`)."]

use crate::analyze::{Analysis, Analyzer, finish_analysis};
use crate::analyze_sites::Lines;
use crate::args::RunOpts;
use crate::exit::Exit;
use crate::profile::{CompiledCache, watched_input};
use crate::profile_input::{Prepared, prepare_lifted};

#[doc = "Many analyses of one already-lifted function, each from its own start store, sharing preparation, source map, debug info, and compiled PISA-T program."]
pub(crate) struct LiftedSession<'a> {
    file: &'a str,
    func: &'a str,
    lifted: &'a recant_lift::Lifted,
    prepared: Prepared,
    analyzer: Analyzer<'a>,
    debug: recant_lift::position::Debug<'a>,
    contract: Vec<u32>,
    compiled: CompiledCache,
}

impl<'a> LiftedSession<'a> {
    #[doc = "Create a session on `lifted`, function `func` of `ir_src` (`file`), optionally optimized under its entry contract."]
    pub(crate) fn new(
        file: &'a str,
        ir_src: &'a str,
        func: &'a str,
        lifted: &'a recant_lift::Lifted,
        opt: bool,
        contract: Vec<u32>,
    ) -> Result<Self, Exit> {
        let refused = |why: &str| Err(crate::stages::fail(Exit::Internal, why));
        if opt && !contract.is_empty() {
            return refused("an entry contract with `--opt`");
        }
        let prepared = prepare_lifted(file, ir_src, func, lifted, opt)?;
        if !contract.is_empty() && contract.len() != prepared.module.vars.len() {
            return refused("an entry contract of the wrong length");
        }
        Ok(LiftedSession {
            file,
            func,
            lifted,
            prepared,
            analyzer: Analyzer::new(Lines::empty(), ir_src),
            debug: recant_lift::position::Debug::of(ir_src),
            contract,
            compiled: None,
        })
    }

    #[doc = "Analyze one run as `o` says (`o.store` gives the start store)."]
    pub(crate) fn run(&mut self, o: &RunOpts) -> Result<(Analysis, Exit), Exit> {
        let store =
            crate::profile_lifted::lifted_store(self.lifted, self.func, o.store.as_deref())?;
        self.run_from(&store, o)
    }

    fn run_from(&mut self, store: &[u32], o: &RunOpts) -> Result<(Analysis, Exit), Exit> {
        let a = &mut self.analyzer;
        a.reset();
        let lift = Some(self.func);
        let (profile, exit) = watched_input(
            self.file,
            lift,
            &self.prepared,
            (store, &[]),
            &self.contract,
            o,
            a,
            &mut self.compiled,
        )?;
        finish_analysis(self.file, lift, a, &self.debug, profile, exit)
    }
}

#[doc = "Analyze an already-lifted function `lifted` from `ir_src` once without re-reading the IR file."]
pub(crate) fn analyze_lifted(
    file: &str,
    ir_src: &str,
    func: &str,
    lifted: &recant_lift::Lifted,
    opt: bool,
    o: &RunOpts,
) -> Result<(Analysis, Exit), Exit> {
    let store = crate::profile_lifted::lifted_store(lifted, func, o.store.as_deref())?;
    LiftedSession::new(file, ir_src, func, lifted, opt, Vec::new())?.run_from(&store, o)
}

//! The program `recant profile` runs (`crate::profile`): the native
//! program, or a lifted function with its store, its copy and, under
//! `--opt`, its proof.

use crate::args::RunOpts;
use crate::exit::Exit;
use crate::profile_opt::{self, Proof};
use crate::profile_phase::copy_of_nth;
use crate::stages::{self, fail};
use recant_mir::ir::{Module, Value};
use recant_syntax::ast::Program;

/// The program to profile: its module, start store and lifted parts.
pub(crate) struct Input {
    pub(crate) module: Module,
    pub(crate) store: Vec<u32>,
    pub(crate) copy: Option<(usize, usize, Value)>,
    pub(crate) store_ancillas: Option<usize>,
    pub(crate) lifted: Option<Program>,
    pub(crate) opt: Option<Proof>,
}

/// Build an [`Input`] from an already-lifted function `l` of `src`.
pub(crate) fn input_lifted(
    file: &str,
    src: &str,
    func: &str,
    l: &recant_lift::Lifted,
    o: &RunOpts,
    opt: bool,
) -> Result<Input, Exit> {
    let store = crate::profile_lifted::lifted_store(l, func, o.store.as_deref())?;
    let (base_module, base_program) = match &l.memory {
        Some(w) => (&w.module, &w.program),
        None => (&l.module, &l.program),
    };
    stages::lifted_flags(file, func, base_module)?;
    let (module, proof) = match (opt, l.memory.is_some()) {
        (true, true) => {
            let why = "lifted programs with data memory have no --opt path yet".to_string();
            warn!("recant: --opt: {func}: {why}; running as lifted");
            (base_module.clone(), Some(Proof::Refused(why)))
        }
        (true, false) => {
            let (m, p) = profile_opt::optimized(src, func, l);
            (m, Some(p))
        }
        (false, _) => (base_module.clone(), None),
    };
    // an optimized program has no halves (crate::profile_opt) and its
    // statements name no LLVM line
    let optimized = proof.as_ref().is_some_and(Proof::optimized);
    let copy_target = match &l.memory {
        Some(w) if !w.outputs.is_empty() => {
            let last = *w.outputs.last().expect("non-empty");
            Some((last, w.outputs.iter().filter(|&&v| v == last).count()))
        }
        _ => l.outputs.last().copied().map(|last| (last, 1)),
    };
    let copy = match (l.contract, copy_target) {
        (recant_lift::Contract::Copy, Some((last, n))) if !optimized => Some(
            copy_of_nth(&module, last, n)
                .map_err(|e| fail(Exit::Internal, format!("{func}: the lifted program: {e}")))?,
        ),
        _ => None,
    };
    Ok(Input {
        module,
        store,
        copy,
        store_ancillas: Some(l.stats.ancillas),
        lifted: (!optimized).then(|| base_program.clone()),
        opt: proof,
    })
}

/// The input of `profile FILE`: the native program, or with `lift`, the
/// lifted function.
pub(crate) fn input(file: &str, lift: Option<&str>, o: &RunOpts, opt: bool) -> Result<Input, Exit> {
    let src = stages::read(file)?;
    let Some(func) = lift else {
        let module = stages::module(file, &src, opt)?;
        let store = stages::start(&module, o)?;
        return Ok(Input {
            module,
            store,
            copy: None,
            store_ancillas: None,
            lifted: None,
            opt: None,
        });
    };
    let l = recant_lift::lift(&src, func)
        .map_err(|e| fail(Exit::Compile, format!("{file}: {func}: {e}")))?;
    input_lifted(file, &src, func, &l, o, opt)
}

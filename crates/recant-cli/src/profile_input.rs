//! The program `recant profile` runs (`crate::profile`): the native
//! program, or a lifted function with its copy and, under `--opt`, its
//! proof, prepared once ([`Prepared`]), and the start store of a run.

use crate::args::RunOpts;
use crate::exit::Exit;
use crate::opt_park::Park;
use crate::opt_pebble::{Opt, Pebble};
use crate::profile_opt::{self, Proof};
use crate::profile_phase::copy_of_nth;
use crate::stages::{self, fail};
use recant_ast::ast::Program;
use recant_mir::ir::{Module, Value};

/// The program to profile: its module and lifted parts, the same for
/// every run of it (the start store is a run's).
pub(crate) struct Prepared {
    pub(crate) module: Module,
    pub(crate) copy: Option<(usize, usize, Value)>,
    pub(crate) store_ancillas: Option<usize>,
    pub(crate) lifted: Option<Program>,
    pub(crate) opt: Option<Proof>,
}

/// Prepare an already-lifted function `l` of `src` (its start store is
/// `crate::profile_lifted::lifted_store`'s, per run).
pub(crate) fn prepare_lifted(
    file: &str,
    src: &str,
    func: &str,
    l: &recant_lift::Lifted,
    opt: bool,
) -> Result<Prepared, Exit> {
    let (base_module, base_program) = match &l.memory {
        Some(w) => (&w.module, &w.program),
        None => (&l.module, &l.program),
    };
    stages::lifted_flags(file, func, base_module)?;
    let (module, proof) = match (opt, &l.memory) {
        (true, Some(w)) => {
            let (m, p) = profile_opt::optimized_mem(src, func, l, w);
            (m, Some(p))
        }
        (true, None) => {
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
    Ok(Prepared {
        module,
        copy,
        store_ancillas: Some(l.stats.ancillas),
        lifted: (!optimized).then(|| base_program.clone()),
        opt: proof,
    })
}

#[doc = "Prepare in-memory source `src` named `file` (native or `--lift FUNC`, reusing `prelifted` if present) and its start store."]
#[allow(clippy::too_many_arguments)]
pub(crate) fn input_src(
    file: &str,
    src: &str,
    lift: Option<&str>,
    prelifted: Option<&recant_lift::Lifted>,
    manifest: Option<Option<recant_syntax::manifest::Manifest>>,
    o: &RunOpts,
    (opt, params): (Opt, Option<&str>),
    sets: &[crate::named_store::Set],
) -> Result<(Prepared, Vec<u32>), Exit> {
    let Some(func) = lift else {
        let compiled = stages::compile_native_with_manifest(
            file,
            std::path::Path::new(file),
            src,
            opt.on(),
            !sets.is_empty(),
            manifest,
        )?;
        let parts = (src, &compiled.contracted);
        let pebble = Pebble::new(opt, file, params, parts, &compiled.module);
        let park = Park::new(opt, file, parts, &compiled.module);
        let (module, step_out) =
            crate::opt_pebble::stepped(pebble.as_ref(), park.as_ref(), opt.sched, compiled.module)?;
        let named = crate::named_store::resolve_prepared(
            file,
            src,
            &module,
            sets,
            o,
            &compiled.arrays,
            compiled.layout.as_ref(),
            &|p| compiled.imports.read(p),
        )?;
        let store = stages::start(&module, &named)?;
        if let Some(p) = pebble.as_ref().filter(|_| step_out.burned) {
            p.admits(&module.vars, &store)?;
        } else if let Some(pk) = park.as_ref().filter(|_| step_out.zero_parked) {
            pk.admits(&module.vars, &store)?;
        }
        let p = Prepared {
            module,
            copy: None,
            store_ancillas: None,
            lifted: None,
            opt: None,
        };
        return Ok((p, store));
    };
    if opt.pebble {
        return Err(fail(Exit::Usage, crate::opt_pebble::NOT_LIFTED));
    }
    if opt.park {
        return Err(fail(Exit::Usage, crate::opt_park::NOT_LIFTED));
    }
    if opt.sched {
        return Err(fail(Exit::Usage, crate::opt_sched::NOT_LIFTED));
    }
    let owned;
    let l = match prelifted {
        Some(l) => l,
        None => {
            owned = recant_lift::lift(src, func)
                .map_err(|e| fail(Exit::Compile, format!("{file}: {func}: {e}")))?;
            &owned
        }
    };
    let store = crate::profile_lifted::lifted_store(l, func, o.store.as_deref())?;
    Ok((prepare_lifted(file, src, func, l, opt.on())?, store))
}

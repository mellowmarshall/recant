#![doc = "Z3 translation-validation certificates for `recant-cgen`: proves bit-vector equivalence between emitted C99 (`rc_main_f` and `rc_main_b`) and source R-MIR semantics (forward and inverse), soundly returning `Outcome::Unsupported` for constructs outside the modeled fragment."]

use crate::cert::{self, Certificate, Cex, Claim, Outcome as CertOutcome, two_checks};
use crate::cgen_eval::run_func;
use crate::cgen_parse::parse_unit;
use crate::machine::Mem;
use crate::rmir::{EncodeError, Target};
use crate::rmir_bounded::{
    BoundedError, BoundedOpts, MAX_LOOP_TRIPS, encode_bounded, uses_machine,
};
use crate::smtlib::{Script, Sort, and, app, eq, lit, not};
use crate::solver::Z3;
use recant_mir::ir::Dir;
use recant_mir::park;
use recant_mir::wf::Checked;
use std::fmt;

#[doc = "Why a `recant-cgen` translation-validation certificate could not be built."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CgenError {
    #[doc = "The C99 or R-MIR uses a construct outside the modeled bounded fragment."]
    Unsupported(String),
    #[doc = "The R-MIR encoder failed."]
    Rmir(EncodeError),
    #[doc = "The emitted C99 does not match the module shape or is malformed."]
    Malformed(String),
}

impl fmt::Display for CgenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CgenError::Unsupported(why) => write!(f, "unsupported: {why}"),
            CgenError::Rmir(e) => write!(f, "R-MIR: {e}"),
            CgenError::Malformed(why) => write!(f, "malformed C99: {why}"),
        }
    }
}

impl std::error::Error for CgenError {}

impl From<BoundedError> for CgenError {
    fn from(e: BoundedError) -> Self {
        match e {
            BoundedError::Encode(err) => CgenError::Rmir(err),
            BoundedError::Unsupported(why) => CgenError::Unsupported(why),
        }
    }
}

#[doc = "Verification verdict for a `recant-cgen` translation-validation query."]
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    #[doc = "Proved equivalent across all inputs by Z3."]
    Proved,
    #[doc = "Refuted by Z3 with a concrete counterexample."]
    Refuted(Cex),
    #[doc = "Premises were unsatisfiable (vacuous)."]
    Vacuous,
    #[doc = "Z3 did not decide the query within its resource limit."]
    Unknown(String),
    #[doc = "Sound refusal: C99 or R-MIR contains constructs outside the modeled fragment."]
    Unsupported(String),
}

impl From<CertOutcome> for Outcome {
    fn from(o: CertOutcome) -> Self {
        match o {
            CertOutcome::Proved => Outcome::Proved,
            CertOutcome::Refuted(c) => Outcome::Refuted(c),
            CertOutcome::Vacuous => Outcome::Vacuous,
            CertOutcome::Unknown(s) => Outcome::Unknown(s),
        }
    }
}

#[doc = "Build a two-check `QF_BV`/`QF_ABV` certificate proving `c_src` (`rc_main_f` and `rc_main_b`) matches `c` forward and backward."]
pub fn certificate(
    c: &Checked,
    c_src: &str,
    msize: u32,
    name: &str,
) -> Result<Certificate, CgenError> {
    build_dirs(c, c_src, msize, &[Dir::Forward, Dir::Backward], name, None)
}

#[doc = "Build a single-direction `QF_BV`/`QF_ABV` certificate proving `rc_main_f` or `rc_main_b` matches `c` in direction `dir`."]
pub fn certificate_dir(
    c: &Checked,
    c_src: &str,
    msize: u32,
    dir: Dir,
    name: &str,
) -> Result<Certificate, CgenError> {
    build_dirs(c, c_src, msize, &[dir], name, None)
}

#[doc = "Verify `c_src` against `c` (both forward and backward) using live Z3, soundly returning `Outcome::Unsupported` outside the modeled fragment."]
pub fn verify(
    z3: &Z3,
    c: &Checked,
    c_src: &str,
    msize: u32,
    name: &str,
) -> Result<Outcome, String> {
    match certificate(c, c_src, msize, name) {
        Ok(cert) => Ok(cert::prove(z3, &cert)?.outcome.into()),
        Err(CgenError::Unsupported(why)) => Ok(Outcome::Unsupported(why)),
        Err(e) => Err(e.to_string()),
    }
}

#[doc = "Emit C99 for `c` via `recant-cgen` and verify both forward and inverse functions in live Z3."]
pub fn verify_emitted(z3: &Z3, c: &Checked, msize: u32, name: &str) -> Result<Outcome, String> {
    let c_src = recant_cgen::emit(c.module(), msize).map_err(|e| e.to_string())?;
    verify(z3, c, &c_src, msize, name)
}

pub(crate) fn build_dirs(
    c: &Checked,
    c_src: &str,
    msize: u32,
    dirs: &[Dir],
    name: &str,
    product: Option<crate::ed2027_fixed::Fixed>,
) -> Result<Certificate, CgenError> {
    let m = c.module();
    let machine = uses_machine(m);
    if machine && park::check(c).is_err() {
        return Err(CgenError::Unsupported(
            "module fails park-flag check; recant-cgen assumes Law L2".into(),
        ));
    }
    let unit = parse_unit(c_src).map_err(CgenError::Unsupported)?;
    if unit.nvars != m.vars.len() {
        return Err(CgenError::Malformed(format!(
            "RC_NVARS is {}, module has {} variables",
            unit.nvars,
            m.vars.len()
        )));
    }
    if unit.memory != m.uses_memory() {
        return Err(CgenError::Malformed(format!(
            "RC_MEMORY is {}, module uses_memory is {}",
            u8::from(unit.memory),
            m.uses_memory()
        )));
    }
    if unit.msize != msize {
        return Err(CgenError::Malformed(format!(
            "RC_MSIZE is {}, expected {msize}",
            unit.msize
        )));
    }
    let has_mem = m.uses_memory();
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt cgen translation-validation certificate: {name}\n\
         claim: emitted C99 agrees bit-for-bit with source R-MIR (outputs, memory, stops) across all inputs"
    ));
    let mut claims = Vec::new();
    let mut facts = Vec::new();
    let mut ends = Vec::new();
    let mut inputs = Vec::new();
    let no_consts = vec![None; m.vars.len()];

    for &dir in dirs {
        let (tag, fname) = match dir {
            Dir::Forward => ("f", "rc_main_f"),
            Dir::Backward => ("b", "rc_main_b"),
        };
        let x: Vec<String> = (0..m.vars.len())
            .map(|i| s.declare(&format!("{tag}{i}"), Sort::Bv(32)))
            .collect();
        inputs.extend(x.iter().cloned());
        if let Some(f) = product {
            facts.extend(f.c_facts(&x).map_err(CgenError::Unsupported)?);
        }
        let (r_mem, c_mem) = if has_mem {
            let arr = s.declare(&format!("{tag}m"), Sort::Mem);
            let rm = Mem {
                array: arr.clone(),
                size: lit(32, u64::from(msize)),
            };
            let cm = Mem {
                array: arr,
                size: lit(32, u64::from(unit.msize)),
            };
            (Some(rm), Some(cm))
        } else {
            (None, None)
        };
        let r = encode_bounded(
            &mut s,
            c,
            BoundedOpts {
                target: Target::Main,
                dir,
                start_words: &x,
                start_consts: &no_consts,
                mem: r_mem,
                machine,
                max_trips: MAX_LOOP_TRIPS,
            },
        )?;
        let cr = run_func(&mut s, &unit, fname, &x, &no_consts, c_mem)?;
        let mut same = vec![
            eq(&r.ok, &cr.ok),
            app("=>", &[&not(&r.ok), &eq(&r.stop, &cr.stop)]),
        ];
        let mut on_end: Vec<String> = r
            .store
            .iter()
            .zip(&cr.store)
            .map(|(a, b)| eq(a, b))
            .collect();
        if let (Some(ma), Some(mb)) = (&r.mem, &cr.mem) {
            on_end.push(eq(ma, mb));
        }
        same.push(app("=>", &[&r.ok, &and(&on_end)]));
        same.extend(r.loop_checks);
        same.extend(cr.loop_checks);
        same.extend(cr.ub_checks);
        claims.push(and(&same));
        if r.must_stop {
            ends.push(not(&r.ok));
        } else {
            ends.push(r.ok);
        }
    }

    if inputs.is_empty() {
        inputs.push(s.declare("k0", Sort::Bv(1)));
    }
    let mut premises = s.clone();
    premises.assert_named("cgen_reachable", &and(&ends));
    for fact in facts {
        s.assert(&fact);
    }
    s.assert_named("cgen_differs", &not(&and(&claims)));
    Ok(Certificate {
        claim: Claim::Cgen,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs,
        lemmas: product.map(|f| f.c_lemmas()).unwrap_or_default(),
        refine: None,
    })
}

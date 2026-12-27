#![doc = "Edition 2027 round trips, L11 translation checks, signed fixed-point products and L8 SIMD trace certificates."]

use crate::cert::{self, Certificate, Claim, First, two_checks};
use crate::cert_cache::Cache;
use crate::cgen_cert;
pub use crate::cgen_cert::Outcome;
pub use crate::ed2027_fixed::{Fixed, qmul};
pub use crate::ed2027_netlist::{emit_netlist, netlist};
pub use crate::ed2027_report::Ed2027CertReport;
pub use crate::ed2027_trace::noninterference;
use crate::machine::{self, Mem};
use crate::rmir::{self, Start, Target};
use crate::smtlib::{Script, Sort, and, app, eq, lit, not};
use crate::solver::{ATTEMPT_RLIMIT, Z3};
use recant_ast::ast::Program;
use recant_ast::diag::Diagnostic;
use recant_mir::ir::Dir;
use recant_mir::wf::{self, Checked};

/// The explicit layout and optional claims erased by the front end.
#[derive(Clone, Debug, Default)]
pub struct Config<'a> {
    /// Number of words in data memory.
    pub msize: u32,
    /// Store indices of local scratch words initialized to zero for gate generation.
    pub zero: &'a [usize],
    /// Secret SIMD word indices for a two-copy L8 proof, if requested.
    pub secret_lanes: &'a [u32],
    /// Check the three-value XOR kernel described by [`qmul`].
    pub fixed: Option<Fixed>,
}

/// Pass `recant_syntax::parse` from the caller, which owns the parser
/// dependency. Lower and check the same program for all obligations.
pub fn verify(
    z3: &Z3,
    src: &str,
    parse: fn(&str) -> Result<Program, Vec<Diagnostic>>,
    name: &str,
    config: &Config<'_>,
) -> Result<Ed2027CertReport, String> {
    if src.trim_start().lines().next().map(str::trim) != Some("edition \"2027\"") {
        return Err("expected an Edition 2027 source file".into());
    }
    let p = parse(src).map_err(|d| format!("{d:?}"))?;
    let m = recant_mir::lower::lower(&p).map_err(|d| format!("{d:?}"))?;
    let c = wf::check(&m).map_err(|d| format!("{d:?}"))?;
    let size = config.msize;
    let mut checks = Vec::new();
    let mut check = |label: &str, built: Result<Certificate, String>| -> Result<(), String> {
        let out = match built {
            Ok(cert) => decide(z3, &cert)?,
            Err(why) => Outcome::Unsupported(why),
        };
        checks.push((label.to_string(), out));
        Ok(())
    };
    check("round_trip", round_trip(&c, size))?;
    check(
        "c99",
        recant_cgen::emit(&m, size)
            .map_err(|e| e.to_string())
            .and_then(|src| c99(&c, &src, config)),
    )?;
    check(
        "netlist",
        emit_netlist(&p, &c, size, config.zero)
            .and_then(|net| netlist(&c, &net, size, config.zero)),
    )?;
    if let Some(f) = config.fixed {
        check("qmul", qmul(&c, f))?;
    }
    if !config.secret_lanes.is_empty() {
        check("L8", noninterference(&c, size, config.secret_lanes))?;
    }
    Ok(Ed2027CertReport {
        name: name.into(),
        checks,
    })
}

/// Validate both entry points. For a fixed-point kernel the C optimizer
/// replaces the partial products with a single widening multiply.
pub fn c99(c: &Checked, src: &str, config: &Config<'_>) -> Result<Certificate, String> {
    cgen_cert::build_dirs(
        c,
        src,
        config.msize,
        &[Dir::Forward, Dir::Backward],
        "Edition 2027",
        config.fixed,
    )
    .map_err(|e| e.to_string())
}

/// Decide this query and all its arithmetic lemmas through the standard certificate cache.
pub fn decide(z3: &Z3, cert: &Certificate) -> Result<Outcome, String> {
    let first = if cert.claim == Claim::Spec {
        First::Exact
    } else {
        First::Abstract
    };
    Ok(
        cert::prove_first(z3, &Cache::standard(), cert, ATTEMPT_RLIMIT, first)?
            .outcome
            .into(),
    )
}

pub(crate) fn obligation(
    mut s: Script,
    claim: Claim,
    name: &str,
    inputs: Vec<String>,
    term: &str,
) -> Certificate {
    let premises = s.clone();
    s.assert(&not(term));
    Certificate {
        claim,
        name: name.into(),
        inputs,
        query: two_checks(&premises, &s),
        lemmas: Vec::new(),
        refine: None,
    }
}

pub(crate) fn start(s: &mut Script, c: &Checked, size: u32, prefix: &str) -> Start {
    let n = c.module().vars.len();
    Start {
        words: (0..n)
            .map(|i| s.declare(&format!("{prefix}{i}"), Sort::Bv(32)))
            .collect(),
        parks: vec![machine::live(); n],
        mem: Mem {
            array: s.declare(&format!("{prefix}m"), Sort::Mem),
            size: lit(32, u64::from(size)),
        },
    }
}

/// Both compositions must restore the complete starting state whenever
/// the first execution succeeds. Each direction must have a live input.
pub fn round_trip(c: &Checked, msize: u32) -> Result<Certificate, String> {
    if !c.module().uses_memory() {
        return cert::invert(c, Target::Main, "Edition 2027").map_err(|e| e.to_string());
    }
    let mut s = Script::new();
    let mut inputs = Vec::new();
    let mut ends = Vec::new();
    let mut claims = Vec::new();
    for (prefix, dir) in [("f", Dir::Forward), ("b", Dir::Backward)] {
        let x = start(&mut s, c, msize, prefix);
        inputs.extend(x.words.iter().cloned());
        let run = |s: &mut Script, d, st| {
            rmir::encode_machine(s, c, Target::Main, d, st).map_err(|e| e.to_string())
        };
        let first = run(&mut s, dir, &x)?;
        let mid = Start {
            words: first.store,
            parks: first.parks,
            mem: Mem {
                array: first.mem.ok_or("missing memory")?,
                size: x.mem.size.clone(),
            },
        };
        let back = run(&mut s, dir.flip(), &mid)?;
        let mut same = vec![
            back.ok,
            eq(&back.mem.ok_or("missing memory")?, &x.mem.array),
        ];
        same.extend(back.store.iter().zip(&x.words).map(|(a, b)| eq(a, b)));
        same.extend(back.parks.iter().zip(&x.parks).map(|(a, b)| eq(a, b)));
        claims.push(app("=>", &[&first.ok, &and(&same)]));
        ends.push(first.ok);
    }
    let mut premises = s.clone();
    premises.assert(&and(&ends));
    s.assert(&not(&and(&claims)));
    Ok(Certificate {
        claim: Claim::Invert,
        name: "Edition 2027".into(),
        inputs,
        query: two_checks(&premises, &s),
        lemmas: Vec::new(),
        refine: None,
    })
}

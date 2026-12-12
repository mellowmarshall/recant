//! The thermodynamic-loss gate (#52, #1015): `#[deny(thermodynamic_loss)]`
//! (`recant_syntax::attrs`) and `recant analyze --deny-thermodynamic-loss`.
//! It refuses a measured run in which a procedure it governs is Tier B,
//! with `R-NRG-004` thermodynamic-loss (spec/lang/DIAGNOSTICS.md).
//!
//! - **Governed.** With `--deny-thermodynamic-loss`, every procedure of the
//!   program, a lifted function's too (LLVM IR has no attributes); else the
//!   procedures the source puts under the attribute. A parameterized
//!   procedure runs as its specializations, `NAME__ARGS` (recant-syntax's
//!   `specialize`): the attribute governs each.
//! - **Judged at PISA-T**, the code the reference design runs: the tier is
//!   [`crate::analyze`]'s rule on the procedure's PISA-T figure, against the
//!   analysis's N_CMOS. Only Tier B is refused: its highest M over every
//!   eta, E_cell and D of the set is below 1, so it loses on the whole
//!   range, and the gate never refuses a procedure that pays anywhere in
//!   it. Tier A and `depends` pass, and so does a procedure with no figure
//!   (a run that stopped, or no forward operation): no measurement shows a
//!   loss.
//! - **The refusal** names the procedure, its M range, its breakeven eta*
//!   band, the set and its calibration, the erasure sites of its inclusive
//!   steps ([`crate::analyze::erasure_sites_of`]) and its [`NAMED`] most
//!   costly lines ([`crate::analyze::sites`]); a lifted line carries its
//!   Rust FILE:LINE.
//! - `recant check` ([`diagnostics`]) runs the gate on each `// run:` line of
//!   a program with the attribute (the all-zero store when it has none),
//!   and gives each refusal as a diagnostic at the procedure's name.
//!
//! The JSON (`recant analyze --json`'s `"deny"`):
//!
//! ```text
//! DENY = { "flag": BOOL, "attribute": [NAME, ...], "level": "pisa",
//!          "set": STRING, "calibration": STRING, "ok": BOOL,
//!          "governed": [{"procedure", "tier": "A" | "B" | "depends" | null,
//!                        "m_low": N | null, "m_high": N | null}, ...],
//!          "refusals": [REFUSAL, ...] }
//! REFUSAL = { "code": "R-NRG-004", "name": "thermodynamic-loss",
//!             "procedure", "m_low", "m_high", "eta_breakeven": BREAKEVEN | null,
//!             "message", "hint", "laws": [ID, ...],
//!             "erasure_sites": [ERASURE, ...], "sites": [SITE, ...] }
//! ```
//!
//! BREAKEVEN, ERASURE and SITE are [`crate::analyze_json`]'s.

use crate::analyze::{Analysis, ProcId, Tier, analyze_io, erasure_sites_of, tier};
use crate::analyze_json::{
    ProcFigure, breakeven_json, erasure_json, erasure_text, procs, site_json, site_text,
};
use crate::args::{EnergyOpts, Engine, RunOpts};
use crate::exit::Exit;
use crate::profile_energy::{params, word};
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::runs::{DEFAULT_BUDGET, DEFAULT_FUEL};
use recant_emu::step::DEFAULT_STEPS;
use recant_energy::{EtaBreakeven, Params, eta_breakeven_of};
use recant_syntax::laws::{laws_of, strings};
use recant_syntax::render::string;
use std::collections::HashMap;

/// How many cost sites a refusal names.
pub const NAMED: usize = 5;

/// Procedures under `#[deny(thermodynamic_loss)]` and the specializer's
/// generated-to-source procedure map.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Denied {
    /// The procedures under the attribute, in source order.
    pub names: Vec<Name>,
    /// Each specialized core procedure name mapped to its source procedure name.
    pub origins: HashMap<String, String>,
}

/// The procedures of a native program `src` under the attribute (empty
/// when it does not parse and check: its diagnostics say why).
pub fn denied(src: &str) -> Denied {
    recant_syntax::contracts::parse(src).map_or_else(
        |_| Denied::default(),
        |c| Denied {
            names: c.denied,
            origins: c.origins,
        },
    )
}

/// [`denied`] for source read from `file`, resolving relative `import`s.
pub fn denied_file(file: &str, src: &str) -> Denied {
    recant_syntax::contracts::parse_file(std::path::Path::new(file), src).map_or_else(
        |_| Denied::default(),
        |c| Denied {
            names: c.denied,
            origins: c.origins,
        },
    )
}

/// What the gate governs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Governed {
    /// `--deny-thermodynamic-loss`: every procedure.
    pub flag: bool,
    /// The procedures under the attribute.
    pub attribute: Vec<String>,
    /// Each specialized core procedure name mapped to its source procedure name.
    pub origins: HashMap<String, String>,
}

impl Governed {
    /// Whether the gate governs the module's procedure `name`.
    pub fn governs(&self, name: &str) -> bool {
        let src = source_proc(&self.origins, name);
        self.flag || self.attribute.iter().any(|a| a == src)
    }
}

/// The source procedure name for the core procedure `name`.
fn source_proc<'a>(origins: &'a HashMap<String, String>, name: &'a str) -> &'a str {
    origins.get(name).map_or(name, String::as_str)
}

/// One governed procedure and its PISA-T figure.
pub struct Judged {
    /// The procedure.
    pub proc: ProcId,
    /// Its figure and cost sites.
    pub figure: ProcFigure,
    /// Its tier and lowest and highest M; `None`: no figure.
    pub tier: Option<(Tier, f64, f64)>,
}

/// The gate's verdict on one analysis.
pub struct Verdict {
    /// What it governs.
    pub governed: Governed,
    /// The governed procedures, `main` first.
    pub judged: Vec<Judged>,
    /// The set's name and its calibration word.
    pub set: (String, &'static str),
    /// Each refused procedure's breakeven band, in [`Verdict::refused`]'s order.
    bands: Vec<Option<EtaBreakeven>>,
}

/// Judge the governed procedures of `a` (module doc).
pub fn judge(a: &Analysis, ps: &Params, e: &EnergyOpts, governed: Governed) -> Verdict {
    let figures = procs(a, &a.pisa, &a.profile.pisa, ps, e);
    let judged: Vec<Judged> = (a.names.iter().zip(figures))
        .filter(|((_, n), _)| governed.governs(n))
        .map(|((p, _), figure)| Judged {
            proc: *p,
            tier: figure.figure.as_ref().ok().and_then(tier),
            figure,
        })
        .collect();
    let bands = (judged.iter().filter(|j| refused(j)))
        .map(|j| (j.figure.figure.as_ref().ok()).and_then(|f| eta_breakeven_of(ps, f).ok()))
        .collect();
    Verdict {
        governed,
        judged,
        set: (ps.calibration.name.clone(), word(ps)),
        bands,
    }
}

/// The name of `j` in the outputs: a lifted program's `main` is its
/// function.
fn name<'a>(a: &'a Analysis, j: &'a Judged) -> &'a str {
    match (&a.profile.lift, j.proc) {
        (Some(f), None) => f,
        _ => &j.figure.name,
    }
}

/// Whether the gate refuses `j`: Tier B.
fn refused(j: &Judged) -> bool {
    j.tier.is_some_and(|t| t.0 == Tier::B)
}

impl Verdict {
    /// The refused procedures, each with its breakeven band.
    pub fn refused(&self) -> impl Iterator<Item = (&Judged, Option<EtaBreakeven>)> {
        (self.judged.iter().filter(|j| refused(j))).zip(self.bands.iter().copied())
    }

    /// Whether the gate passes: no governed procedure is Tier B.
    pub fn ok(&self) -> bool {
        self.refused().next().is_none()
    }

    /// What it governs, for people.
    fn source(&self) -> String {
        match (self.governed.flag, &self.governed.attribute[..]) {
            (true, _) => "--deny-thermodynamic-loss: every procedure".to_string(),
            (false, names) => format!("#[deny(thermodynamic_loss)] on {}", names.join(", ")),
        }
    }

    /// The refusal of `j` in one line: M, eta*, the set, the erasure
    /// sites and the costliest lines.
    pub fn message(&self, a: &Analysis, j: &Judged, band: Option<EtaBreakeven>) -> String {
        let (lo, hi) = j.tier.map_or((0.0, 0.0), |t| (t.1, t.2));
        let eta = band.map_or("-".to_string(), EtaBreakeven::range_text);
        let mut m = format!(
            "`{}` is Tier B at PISA-T under {} ({}): M {lo:.2}-{hi:.2}, below 1 at every eta, E_cell and D of the set, eta* {eta}",
            name(a, j),
            self.set.0,
            self.set.1
        );
        let erasures: Vec<String> = (erasure_sites_of(a, j.proc).iter())
            .map(|es| erasure_text(a, es))
            .collect();
        m += &match erasures.is_empty() {
            true => "; no erasure site (0 burn steps)".to_string(),
            false => format!("; erasure sites: {}", erasures.join("; ")),
        };
        if let Ok(f) = &j.figure.figure {
            let sites: Vec<String> = (j.figure.sites.iter().take(NAMED))
                .map(|s| site_text(a, s, f))
                .collect();
            m += &format!("; costliest lines: {}", sites.join("; "));
        }
        m
    }

    /// The verdict for people, after the analysis's table.
    pub fn human(&self, a: &Analysis) -> String {
        let n = self.refused().count();
        let mut o = format!(
            "thermodynamic loss ({}): PISA-T, {} ({}): {} governed, {n} refused\n",
            self.source(),
            self.set.0,
            self.set.1,
            self.judged.len()
        );
        for j in &self.judged {
            let what = match j.tier {
                Some((Tier::B, ..)) => "refused".to_string(),
                Some((Tier::Depends, ..)) => "passes (it pays for some eta of the set)".into(),
                Some((Tier::A, ..)) => "passes".into(),
                None => "not judged: no figure".into(),
            };
            let t = j.tier.map_or("-".to_string(), |(t, lo, hi)| {
                format!("Tier {} (M {lo:.2}-{hi:.2})", t.name())
            });
            o += &format!("  {}: {t}: {what}\n", name(a, j));
        }
        for (j, band) in self.refused() {
            let c = Code::ThermodynamicLoss;
            o += &format!(
                "{}: {} {}: {}\n  hint: {}\n",
                a.profile.file,
                c.id(),
                c.name(),
                self.message(a, j, band),
                c.hint()
            );
        }
        o
    }

    /// The verdict as JSON (DENY, module doc).
    pub fn json(&self, a: &Analysis) -> String {
        let num = |x: Option<f64>| x.map_or("null".to_string(), |x| x.to_string());
        let governed: Vec<String> = (self.judged.iter())
            .map(|j| {
                format!(
                    "{{\"procedure\":{},\"tier\":{},\"m_low\":{},\"m_high\":{}}}",
                    string(name(a, j)),
                    j.tier.map_or("null".to_string(), |t| string(t.0.name())),
                    num(j.tier.map(|t| t.1)),
                    num(j.tier.map(|t| t.2))
                )
            })
            .collect();
        let refusals: Vec<String> = (self.refused())
            .map(|(j, band)| self.refusal_json(a, j, band))
            .collect();
        let names: Vec<&str> = self.governed.attribute.iter().map(String::as_str).collect();
        format!(
            "{{\"flag\":{},\"attribute\":{},\"level\":\"pisa\",\"set\":{},\"calibration\":{},\"ok\":{},\"governed\":[{}],\"refusals\":[{}]}}",
            self.governed.flag,
            strings(&names),
            string(&self.set.0),
            string(self.set.1),
            self.ok(),
            governed.join(","),
            refusals.join(",")
        )
    }

    fn refusal_json(&self, a: &Analysis, j: &Judged, band: Option<EtaBreakeven>) -> String {
        let c = Code::ThermodynamicLoss;
        let (lo, hi) = j.tier.map_or((0.0, 0.0), |t| (t.1, t.2));
        let erasures: Vec<String> = (erasure_sites_of(a, j.proc).iter())
            .map(|es| erasure_json(a, es))
            .collect();
        let sites: Vec<String> = match &j.figure.figure {
            Ok(f) => (j.figure.sites.iter().take(NAMED))
                .map(|s| site_json(a, s, f))
                .collect(),
            Err(_) => Vec::new(),
        };
        format!(
            "{{\"code\":{},\"name\":{},\"procedure\":{},\"m_low\":{lo},\"m_high\":{hi},\"eta_breakeven\":{},\"message\":{},\"hint\":{},\"laws\":{},\"erasure_sites\":[{}],\"sites\":[{}]}}",
            string(&c.id()),
            string(c.name()),
            string(name(a, j)),
            band.map_or("null".to_string(), breakeven_json),
            string(&self.message(a, j, band)),
            string(c.hint()),
            strings(&laws_of(c)),
            erasures.join(","),
            sites.join(",")
        )
    }
}

/// `recant check`'s gate on the native program `file` (source `src`)
/// whose procedures `denied` are under the attribute, under the set
/// `params` (`None`: the default): one diagnostic per refusal, at the
/// procedure's name, on each `// run:` line (module doc).
pub fn diagnostics(
    file: &str,
    src: &str,
    denied: &Denied,
    set: Option<&str>,
) -> Result<Vec<Diagnostic>, Exit> {
    let e = EnergyOpts {
        params: set.map(String::from),
        cmos_ops: None,
        cmos_rv32: None,
    };
    let (ps, _) = params(&e)?;
    let lines = crate::named_runs::runs_with_io(file, src)
        .map_err(|e| crate::stages::fail(Exit::Usage, format!("{file}: {e}")))?;
    let starts = match lines.is_empty() {
        true => vec![(None, DEFAULT_FUEL, DEFAULT_BUDGET, Vec::new())],
        false => (lines.into_iter())
            .map(|v| (Some(v.run.start), v.run.fuel, v.run.budget, v.input))
            .collect(),
    };
    let governed = Governed {
        flag: false,
        attribute: denied.names.iter().map(|n| n.text.clone()).collect(),
        origins: denied.origins.clone(),
    };
    let mut out = Vec::new();
    for (store, fuel, budget, input) in starts {
        let o = RunOpts {
            store,
            backward: false,
            engine: Engine::Mir,
            fuel,
            budget,
            steps: DEFAULT_STEPS,
        };
        let (a, _) = analyze_io(file, None, false, &o, (&input, &[]))?;
        push_refusals(&mut out, &a, &ps, &e, &governed, denied, &o);
    }
    Ok(out)
}

pub(crate) fn diagnostics_checked(
    (file, src): (&str, &str),
    module: &recant_mir::ir::Module,
    map: &recant_mir::lower::SourceMap,
    arrays: &[recant_ast::contracts::Region],
    denied: &Denied,
    lines: &[recant_ast::runs::IoRun],
    set: Option<&str>,
) -> Result<(Vec<Diagnostic>, Params), Exit> {
    let e = EnergyOpts {
        params: set.map(String::from),
        cmos_ops: None,
        cmos_rv32: None,
    };
    let (ps, _) = params(&e)?;
    let starts: Vec<_> = match lines.is_empty() {
        true => vec![(None, DEFAULT_FUEL, DEFAULT_BUDGET, Vec::new())],
        false => lines
            .iter()
            .map(|v| {
                (
                    Some(v.run.start.clone()),
                    v.run.fuel,
                    v.run.budget,
                    v.input.clone(),
                )
            })
            .collect(),
    };
    let governed = Governed {
        flag: false,
        attribute: denied.names.iter().map(|n| n.text.clone()).collect(),
        origins: denied.origins.clone(),
    };
    let prepared = crate::profile_input::Prepared {
        module: module.clone(),
        copy: None,
        store_ancillas: None,
        lifted: None,
        opt: None,
    };
    let mut analyzer = crate::analyze::Analyzer::new(
        crate::analyze_sites::Lines::of(module.clone(), map, src),
        "",
    );
    let mut cache: crate::profile::CompiledCache = None;
    let debug = recant_lift::position::Debug::of("");
    let mut out = Vec::new();
    for (store, fuel, budget, input) in starts {
        let o = RunOpts {
            store,
            backward: false,
            engine: Engine::Mir,
            fuel,
            budget,
            steps: DEFAULT_STEPS,
        };
        let resolved = crate::named_store::resolve_prepared(
            file,
            src,
            module,
            &[],
            &o,
            arrays,
            None,
            &|_| Err(std::io::Error::other("unexpected layout read")),
        )?;
        let start = crate::stages::start(module, &resolved)?;
        analyzer.reset();
        let (profile, exit) = crate::profile::watched_input(
            file,
            None,
            &prepared,
            (&start, &input),
            &[],
            &resolved,
            &mut analyzer,
            &mut cache,
        )?;
        let (a, _) =
            crate::analyze::finish_analysis(file, None, &mut analyzer, &debug, profile, exit)?;
        push_refusals(&mut out, &a, &ps, &e, &governed, denied, &o);
    }
    Ok((out, ps))
}

fn push_refusals(
    out: &mut Vec<Diagnostic>,
    a: &Analysis,
    ps: &Params,
    e: &EnergyOpts,
    governed: &Governed,
    denied: &Denied,
    o: &RunOpts,
) {
    let v = judge(a, ps, e, governed.clone());
    let run = o
        .store
        .as_ref()
        .map_or("the all-zero store".to_string(), |s| {
            let w: Vec<String> = s.iter().map(|w| format!("{w:#x}")).collect();
            format!("the run from [{}]", w.join(", "))
        });
    for (j, band) in v.refused() {
        let src_name = source_proc(&denied.origins, &j.figure.name);
        let span = (denied.names.iter())
            .find(|n| n.text == src_name)
            .map_or_else(Default::default, |n| n.span);
        out.push(Diagnostic {
            code: Code::ThermodynamicLoss,
            span,
            message: format!("on {run}: {}", v.message(a, j, band)),
            expected: Vec::new(),
        });
    }
}

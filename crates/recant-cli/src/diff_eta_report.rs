//! The differential η report as data ([`crate::diff_eta`] states what it
//! measures, [`crate::diff_eta_price`] how it prices): one line per
//! algorithm, and the summary by language that `recant-diff-eta` prints
//! first ([`crate::diff_eta_md`]) and the tests pin.

use crate::diff_eta::{Entry, Lang, Suite, entries};
use crate::diff_eta_price::{Priced, nominal, price, spread, stage2_sets};
use crate::diff_eta_run::{Fate, Row, rows};
use crate::profile::Class;
use recant_energy::Params;

/// One algorithm's line: its row and, when it ran, its prices.
pub struct Line {
    /// The row.
    pub row: Row,
    /// The prices (`None` when it did not run).
    pub priced: Option<Result<Priced, String>>,
}

/// The report.
pub struct Report {
    /// The sets, 10 MHz (CALIBRATED) first.
    pub sets: [Params; 2],
    /// Every algorithm's line, in suite order.
    pub lines: Vec<Line>,
}

/// The low, median and high of a figure over a language's algorithms.
pub type Spread = Option<(f64, f64, f64)>;

/// One language's summary.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    /// The language.
    pub lang: Lang,
    /// Its algorithms.
    pub algorithms: usize,
    /// Of those, lifted, checked on every call and priced.
    pub priced: usize,
    /// Refused by the lifter.
    pub refused: usize,
    /// Failed a check or a price (a bug).
    pub failed: usize,
    /// The calls of the priced ones, by source (published, edge, golden).
    pub calls: [usize; 3],
    /// PISA-T steps per call (each algorithm's mean).
    pub steps: Spread,
    /// N_CMOS_min per call, 10 MHz set, nominal η, high end.
    pub n_min: Spread,
    /// The floor (η = 1), high end.
    pub floor: Spread,
    /// The control share of a call's energy (10 MHz, nominal η, high end).
    pub control: Spread,
    /// The adiabatic share likewise.
    pub adiabatic: Spread,
}

impl Line {
    /// The measured counts and prices, when both are there.
    pub fn ran(&self) -> Option<(&crate::diff_eta_run::Measured, &Priced)> {
        match (&self.row.outcome, &self.priced) {
            (Fate::Ran(m), Some(Ok(p))) => Some((&**m, p)),
            _ => None,
        }
    }

    /// Why the line has no figure: the lifter's refusal, or a failure.
    pub fn why_none(&self) -> Option<String> {
        match (&self.row.outcome, &self.priced) {
            (Fate::Refused(w), _) => Some(format!("refused: {w}")),
            (Fate::Failed(w), _) => Some(format!("FAILED: {w}")),
            (Fate::Ran(_), Some(Err(w))) => Some(format!("FAILED to price: {w}")),
            (Fate::Ran(_), _) => None,
        }
    }
}

/// N_CMOS_min of `p`'s first set at its nominal η, the high end.
pub fn nominal_n_min(p: &Priced, set: &Params) -> f64 {
    let eta = nominal(set);
    p.sets[0]
        .at
        .iter()
        .find(|(e, _)| *e == eta)
        .map_or(f64::NAN, |(_, r)| r.hi)
}

/// The report of the algorithms of `suites` (`only`: those whose name
/// holds one of its words; empty: all).
pub fn report(suites: &'static [Suite], only: &[String]) -> Result<Report, String> {
    let all: Vec<Entry> = entries(suites)?
        .into_iter()
        .filter(|e| only.is_empty() || only.iter().any(|w| e.name.contains(w.as_str())))
        .collect();
    let sets = stage2_sets();
    let lines = rows(&all)
        .into_iter()
        .map(|row| {
            let priced = match &row.outcome {
                Fate::Ran(m) => Some(price(&sets, m)),
                _ => None,
            };
            Line { row, priced }
        })
        .collect();
    Ok(Report { sets, lines })
}

impl Report {
    /// The summary of `lang`'s algorithms.
    pub fn summary(&self, lang: Lang) -> Summary {
        let mine: Vec<&Line> = self.lines.iter().filter(|l| l.row.lang == lang).collect();
        let ran: Vec<_> = mine.iter().filter_map(|l| l.ran()).collect();
        let refused = mine
            .iter()
            .filter(|l| matches!(l.row.outcome, Fate::Refused(_)))
            .count();
        let mut calls = [0; 3];
        for (m, _) in &ran {
            for (c, n) in calls.iter_mut().zip(m.by_source) {
                *c += n;
            }
        }
        let of = |f: &dyn Fn(&crate::diff_eta_run::Measured, &Priced) -> f64| {
            spread(&ran.iter().map(|(m, p)| f(m, p)).collect::<Vec<_>>())
        };
        let set = &self.sets[0];
        Summary {
            lang,
            algorithms: mine.len(),
            priced: ran.len(),
            refused,
            failed: mine.len() - ran.len() - refused,
            calls,
            steps: of(&|m, _| m.pisa.steps as f64 / m.calls() as f64),
            n_min: of(&|_, p| nominal_n_min(p, set)),
            floor: of(&|_, p| p.floor.hi),
            control: of(&|_, p| p.shares[Class::Control as usize]),
            adiabatic: of(&|_, p| p.adiabatic),
        }
    }

    /// The summary of each language, Rust first.
    pub fn summaries(&self) -> [Summary; 2] {
        [self.summary(Lang::Rust), self.summary(Lang::C99)]
    }
}

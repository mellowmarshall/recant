//! The report of issue #18's slice 3 ([`crate::bank_report`]) as markdown:
//! every number from the rows and the stated constants.

use crate::bank::{ORDER, Q};
use crate::bank_lock::{AMP_MARGIN, PHASE_MARGIN_DEG, SUSTAINER, WAVE_MARGIN};
use crate::bank_lock_account::Account;
use crate::bank_lock_ballast::Ballast;
use crate::bank_report::{Kind, Row, summary};

/// Percent of `x`, three decimals.
fn pct(x: f64) -> String {
    format!("{:.3}", 100.0 * x)
}

/// The ballast's label.
fn ballast_name(b: Option<Ballast>) -> String {
    b.map_or("none".into(), |b| format!("{}-stage step", b.step))
}

/// "n/a" unless every cycle of `r` held lock, else `f`'s value.
fn locked_or(r: &Row, f: impl Fn(&Account) -> f64) -> String {
    if r.all_locked() {
        format!("{:.4} / {:.4}", f(&r.account.0), f(&r.account.1))
    } else {
        "n/a (unlocked)".into()
    }
}

/// The common columns of a row.
fn head(r: &Row, traces: &[String]) -> String {
    format!(
        "| {} | {} | {} | {} |",
        traces[r.case.trace],
        r.case.pick.name,
        r.case.end.name(),
        ballast_name(r.case.ballast)
    )
}

/// What a row's case varies, in words.
fn variant(r: &Row) -> String {
    match r.case.kind {
        Kind::Main | Kind::Bracket => "main".into(),
        Kind::Drift => format!("drift {:.0} ppm, gain {}", r.case.drift_ppm, r.case.gain),
        Kind::QModels => r.case.qm.name().into(),
        Kind::Traces => "trace".into(),
    }
}

/// The lock columns of a row.
fn lock(r: &Row) -> String {
    format!(
        " {} of {} | {} | {} / {} / {} |",
        r.locked,
        r.account.0.cycles,
        r.first_unlock.map_or("none".into(), |c| c.to_string()),
        pct(r.open),
        pct(r.wave),
        pct(r.last)
    )
}

const LOCK_HEAD: &str = "| trace | pick | class costs | ballast | locked cycles | first unlocked \
     | worst wave: before the first update / overall / settled at the end (% swing) |";

/// The report: the traces' names, a description of them, and the rows.
pub fn markdown(traces: &[String], about: &str, rows: &[Row]) -> String {
    let ((lo, hi), (dlo, dhi), all) = summary(rows);
    let mut s = format!(
        "# Resonator bank: lock and energy over recorded load traces (#18, slice 3)\n\n\
         **Model-level result. With the ballast: η {lo:.4}–{hi:.4} (#142 basis, 1 − clock loss / \
         C_T·V²); clock loss {:.2}–{:.2}% of the energy delivered to the logic; lock {}.** \
         {about}\n\n\
         Lock margins: wave within {} % of the swing of the bank's own wave, every harmonic within \
         {} % amplitude and {PHASE_MARGIN_DEG}° phase. Sustainer: update every {} cycles from {} \
         samples spread over the interval, gain {}, driver efficiency {}–{} [I], controller \
         {:.1} pJ per update [I].\n\n",
        100.0 * dlo,
        100.0 * dhi,
        if all {
            "holds on every cycle"
        } else {
            "does NOT hold on every cycle"
        },
        pct(WAVE_MARGIN),
        pct(AMP_MARGIN),
        SUSTAINER.update_cycles,
        SUSTAINER.controller.samples,
        SUSTAINER.gain,
        SUSTAINER.drive_eff.0,
        SUSTAINER.drive_eff.1,
        1e12 * SUSTAINER.controller.per_update(ORDER.div_ceil(2)),
    );
    let of = |k: Kind| rows.iter().filter(move |r| r.case.kind == k);
    s.push_str(&format!(
        "## Lock\n\n{LOCK_HEAD} worst amplitude / phase per harmonic (% / °) | fundamental's \
         amplitude change vs load change (correlation) |\n|---|---|---|---|---|---|---|---|---|\n"
    ));
    for r in of(Kind::Main) {
        let per: Vec<String> = r
            .worst
            .iter()
            .map(|(k, a, p)| format!("{k}: {} / {p:.3}", pct(*a)))
            .collect();
        s.push_str(&format!(
            "{}{} {} | {} |\n",
            head(r, traces),
            lock(r),
            per.join("; "),
            r.follows
                .map_or("constant load".into(), |c| format!("{c:.3}")),
        ));
    }
    s.push_str(
        "\n## Energy per cycle\n\npJ per cycle (driver efficiency 0.5 / 0.8 where it matters). \
         Delivered / recovered: into and back out of the data load; cell: the logic's own \
         resistive loss. η = 1 − clock loss / (C_T V²), C_T = C₀ + mean data load (#142's basis); \
         loss / delivered: clock loss over the energy delivered to the logic. Unlocked rows: n/a.\n\n\
         | case | trace | pick | class costs | ballast | delivered | recovered | cell | C_T V² | resonators \
         | driver | controller | ballast | load switching | clock loss | η | loss / delivered | \
         balance residual (of loss) |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for r in rows.iter().filter(|r| r.case.kind != Kind::Bracket) {
        let (a, b) = (&r.account.0, &r.account.1);
        let pc = |x: f64| format!("{:.4}", 1e12 * x / a.cycles as f64);
        s.push_str(&format!(
            "| {} {} {} | {} | {} | {} | {} | {} / {} | {} | {} | {} | {} / {} | {} | {} | {:.1e} |\n",
            variant(r),
            head(r, traces),
            pc(a.delivered),
            pc(a.recovered),
            pc(a.cell),
            pc(a.ct_v2 * a.cycles as f64),
            pc(a.res),
            pc(a.drive_loss),
            pc(b.drive_loss),
            pc(a.controller),
            pc(a.ballast),
            pc(a.shared),
            pc(a.clock_loss()),
            pc(b.clock_loss()),
            locked_or(r, Account::eta),
            locked_or(r, Account::loss_per_delivered),
            a.residual(r.enable) / a.clock_loss(),
        ));
    }
    s.push_str(&format!(
        "\n## Ballast tolerance\n\nThe ballast's step (stages in its smallest group). One stage is \
         exact here only because the model's class loads are whole numbers of identical stages; \
         a real ballast depends on how well its dummy stages match the data stages.\n\n\
         {LOCK_HEAD} groups |\n|---|---|---|---|---|---|---|---|\n"
    ));
    for r in of(Kind::Bracket) {
        s.push_str(&format!("{}{} {} |\n", head(r, traces), lock(r), r.bits));
    }
    s.push_str(&format!(
        "\n## The controller under drift\n\nEvery resonance moved down by a fraction of the \
         resonators' bandwidth (1/Q = {:.0} ppm; LiNbO₃'s TCF is about −70 to −90 ppm/K [I], so \
         0.5 bandwidth is about 2 K); the controller keeps the trim's model. Gain 0 is the \
         feed-forward alone.\n\n| pick | drift (ppm) | gain | locked cycles | first unlocked | \
         worst wave: before the first update / overall / settled at the end (% swing) | η |\n\
         |---|---|---|---|---|---|---|\n",
        1e6 / Q
    ));
    for r in of(Kind::Drift) {
        s.push_str(&format!(
            "| {} | {:.0} | {} |{} {} |\n",
            r.case.pick.name,
            r.case.drift_ppm,
            r.case.gain,
            lock(r),
            locked_or(r, Account::eta)
        ));
    }
    s.push_str(
        "\n## Q per harmonic\n\nThe main cases use equal Q (equal k²·Q), a lower bound on the \
         loss: #142's own row says higher harmonics have lower k²·Q.\n\n| pick | Q model | locked \
         cycles | resonators (% of C_T V²) | η |\n|---|---|---|---|---|\n",
    );
    for r in rows.iter().filter(|r| {
        r.case.kind == Kind::QModels
            || (r.case.kind == Kind::Main
                && r.case.ballast.is_some()
                && r.case.end == crate::bank_trace::End::Hi)
    }) {
        let a = &r.account.0;
        s.push_str(&format!(
            "| {} | {} | {} of {} | {} | {} |\n",
            r.case.pick.name,
            r.case.qm.name(),
            r.locked,
            a.cycles,
            pct(a.res / (a.ct_v2 * a.cycles as f64)),
            locked_or(r, Account::eta)
        ));
    }
    s.push_str(&format!(
        "\n## More traces\n\nThe energy table above has their rows. Lock:\n\n{LOCK_HEAD} \
         ballast enable (% of C_T V²) |\n|---|---|---|---|---|---|---|---|\n"
    ));
    for r in rows.iter().filter(|r| {
        r.case.kind == Kind::Traces
            || (r.case.kind == Kind::Main
                && r.case.ballast.is_some()
                && r.case.end == crate::bank_trace::End::Hi)
    }) {
        let a = &r.account.0;
        s.push_str(&format!(
            "{}{} {} |\n",
            head(r, traces),
            lock(r),
            pct(r.enable / (a.ct_v2 * a.cycles as f64))
        ));
    }
    s
}

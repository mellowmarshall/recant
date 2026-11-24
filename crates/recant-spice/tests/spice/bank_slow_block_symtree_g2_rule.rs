//! Issue #754 Gate 2: the pre-registered decision rule (`verdict`) and
//! its Tier 1 cases. `bank_slow_block_symtree_g2::gate2_run` feeds it.
use recant_spice::bank_slow_block as sb;

/// The rails held by the end of `by` (the end cycle of each first hold).
pub(crate) fn held_by(held: &[Option<usize>], by: usize) -> usize {
    held.iter().filter(|h| h.is_some_and(|c| c <= by)).count()
}

/// What the pre-registered Gate 2 rule reads from a run.
#[derive(Clone)]
pub(crate) struct Outcome {
    /// The run's cycles.
    pub(crate) cycles: usize,
    /// Per rail, the end cycle of its first hold.
    pub(crate) held: Vec<Option<usize>>,
    /// Derived-margin departures ([`bad`]) over cycles 1024–1535,
    /// 1280–1535 and the extension 1536–(`cycles` - 1) (`0` at 1,536).
    pub(crate) exits: (usize, usize, usize),
    /// Every segment's logic functional with `used <= 1`.
    pub(crate) logic: bool,
    /// Net η of the high loop, `(slice, bank)`.
    pub(crate) eta: (f64, f64),
    /// The integrity checks all pass.
    pub(crate) integrity: bool,
}

/// A window's departures: its exits plus its cycles out of the margins,
/// so a rail that starts and stays out of the margins is not clean.
pub(crate) fn bad(x: &sb::Exits) -> usize {
    x.total() + x.total_out()
}

/// The pre-registered Gate 2 decision rule (issue #754).
///
/// - Every outcome other than STAGE CHECK needs logic, η and integrity
///   (`ok`). Contingency A needs them too, which is stricter than the
///   issue's short form ("8/8 held, 0 exits in 1,280–1,535").
/// - At 1,536 cycles: PASS, else Contingency A (extend to 2,048).
/// - After the extension (`cycles > 1536`): Contingency A also needs
///   0 departures over 1,536–(`cycles` - 1). It passes or it halts.
/// - Contingency B HALT is the fall-through: neither PASS nor
///   Contingency A holds.
pub(crate) fn verdict(o: &Outcome) -> &'static str {
    let eta = o.eta.0 >= 0.975 && o.eta.1 >= 0.986;
    let ok = o.logic && eta && o.integrity;
    let all = held_by(&o.held, o.cycles.saturating_sub(1)) == 8;
    let a = all && o.exits.1 == 0 && ok;
    if o.cycles < 1536 {
        "STAGE CHECK (no verdict before 1,536 cycles)"
    } else if o.cycles > 1536 && a && o.exits.2 == 0 {
        "CONTINGENCY A PASS (post-extension)"
    } else if o.cycles > 1536 {
        "CONTINGENCY B HALT"
    } else if held_by(&o.held, 1023) == 8 && o.exits.0 == 0 && ok {
        "CRITERION 3 PRIMARY PASS"
    } else if a {
        "CONTINGENCY A (extend to 2,048)"
    } else {
        "CONTINGENCY B HALT"
    }
}

/// The recorded Gate 2 run (README, issue #754): 4/8 rails held by
/// cycle 1,023 and the high-loop η under the bar give CONTINGENCY B HALT.
#[test]
fn gate2_recorded_outcome_is_contingency_b_halt() {
    let rec = Outcome {
        cycles: 1536,
        held: vec![
            Some(511),
            Some(1535),
            None,
            Some(735),
            None,
            None,
            Some(927),
            Some(511),
        ],
        exits: (0, 0, 0),
        logic: true,
        eta: (0.97150, 0.98504),
        integrity: true,
    };
    assert_eq!(held_by(&rec.held, 1023), 4);
    assert_eq!(held_by(&rec.held, 1535), 5);
    assert_eq!(verdict(&rec), "CONTINGENCY B HALT");
    // all held by 1,023 still halts on η alone
    let held = vec![Some(511); 8];
    let all = Outcome { held, ..rec };
    assert_eq!(verdict(&all), "CONTINGENCY B HALT");
    let pass = Outcome {
        eta: (0.975, 0.986),
        ..all
    };
    assert_eq!(verdict(&pass), "CRITERION 3 PRIMARY PASS");
    let mut h1055 = pass.held.clone();
    h1055[2] = Some(1055);
    let one = Outcome {
        held: h1055,
        ..pass.clone()
    };
    assert_ne!(verdict(&one), "CRITERION 3 PRIMARY PASS");
    let broken = Outcome {
        integrity: false,
        ..pass.clone()
    };
    assert_eq!(verdict(&broken), "CONTINGENCY B HALT");
    let spill = Outcome {
        exits: (2, 0, 0),
        ..pass.clone()
    };
    assert_eq!(verdict(&spill), "CONTINGENCY A (extend to 2,048)");
    let ext = Outcome {
        cycles: 2048,
        ..spill.clone()
    };
    assert_eq!(verdict(&ext), "CONTINGENCY A PASS (post-extension)");
    let again = Outcome {
        exits: (2, 0, 1),
        ..ext
    };
    assert_eq!(verdict(&again), "CONTINGENCY B HALT");
    let late = Outcome {
        held: vec![Some(1535); 8],
        exits: (3, 0, 0),
        ..pass
    };
    assert_eq!(verdict(&late), "CONTINGENCY A (extend to 2,048)");
    let short = Outcome {
        cycles: 1024,
        ..late
    };
    assert!(verdict(&short).starts_with("STAGE CHECK"));
    let bad = Outcome {
        cycles: 1536,
        logic: false,
        ..short
    };
    assert_eq!(verdict(&bad), "CONTINGENCY B HALT");
}

#![doc = "Checked R-MIR parity for both language editions."]

use recant_mir::{lower, print, wf};
use recant_syntax::contracts;

const LEGACY: &str = include_str!("../../recant-syntax/tests/fixtures/ed2027_legacy.rc");
const MODERN: &str = include_str!("../../../spec/lang/ed2027/pipeline.rc");

#[test]
fn equivalent_edition_sources_produce_the_same_checked_mir() {
    let lower = |source| {
        let parsed = contracts::parse(source).unwrap();
        let (module, _) = lower::lower_contracted(&parsed).unwrap();
        wf::check(&module).unwrap();
        module
    };
    let modern = lower(MODERN);
    let legacy = lower(LEGACY);
    assert_eq!(print::print(&modern), print::print(&legacy));
    assert_eq!(modern, legacy);
}

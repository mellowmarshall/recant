#![doc = "PISA-T assembly parity for both language editions."]

use recant_backend::compile;
use recant_mir::{lower, wf};

const LEGACY: &str = include_str!("../../recant-syntax/tests/fixtures/ed2027_legacy.rc");
const MODERN: &str = include_str!("../../../spec/lang/ed2027/pipeline.rc");

#[test]
fn equivalent_edition_sources_emit_identical_pisa_t_assembly() {
    let assemble = |source| {
        let parsed = recant_syntax::contracts::parse(source).unwrap();
        let (module, _) = lower::lower_contracted(&parsed).unwrap();
        compile(&wf::check(&module).unwrap()).unwrap().asm
    };
    assert_eq!(assemble(MODERN), assemble(LEGACY));
}

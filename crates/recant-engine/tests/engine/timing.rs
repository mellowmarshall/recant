//! The latencies are the level counts of the units (`assume
//! unit-levels`): the measured #20 prefix slice's highest level is the
//! composition's slice levels, and the adder pass spread over its
//! latency is the slice's stages per level, word-wide.

use recant_energy::WORD_BITS;
use recant_energy::calibrate::{SLICE_LEVELS, WORD_LEVELS};
use recant_energy::measured::Table;
use recant_engine::op::Class;
use recant_engine::timing::{CSA_LEVELS, latency};
use recant_spice::lal2_prefix::STAGES;
use recant_spice::tank_schema::ADDER_SE;

#[test]
fn the_slice_levels_are_the_measured_slice() {
    let top = STAGES.iter().map(|s| s.1).max().expect("stages");
    assert_eq!(top as f64, SLICE_LEVELS);
    assert_eq!(latency(Class::Adder) as f64, WORD_LEVELS);
}

#[test]
fn an_adder_pass_is_the_slice_stages_per_level() {
    let t = Table::parse(recant_energy::DATAPATH_TSV, "unit").expect("table");
    let rows = t.select(&[("unit", "prefix")]).expect("prefix rows");
    assert!(!rows.is_empty());
    for row in rows {
        let stages = row.num("stages").expect("stages");
        assert_eq!(stages, STAGES.len() as f64);
        let per_level = ADDER_SE as f64 / latency(Class::Adder) as f64;
        assert_eq!(per_level, WORD_BITS as f64 * stages / SLICE_LEVELS);
        assert_eq!(per_level, 72.0);
    }
}

#[test]
fn the_multipliers_are_the_tree_and_the_adder() {
    assert_eq!(latency(Class::Mul), 1 + 2 * CSA_LEVELS + 7);
    assert_eq!(latency(Class::Mul), 24);
    assert_eq!(latency(Class::MulHigh), latency(Class::Mul) + 1);
}

//! Baseline A's table-driven crc32 (#341) in its own table, written by
//! `recant-baseline energy-tsv` from the report of a run of two workloads
//! (`crc32_table` and the bitwise `crc32`, as a check). That run's design
//! is the main table's: the same flop count and clock, and its bitwise
//! crc32 repeats the main table's cycles and instructions exactly. Its
//! energy differs within [`IMAGE_SHIFT`], a difference attributed to the
//! change to the firmware image (`crc32_table`'s code and table move the
//! other workloads' addresses).

use recant_energy::measured::Table;
use recant_energy::{BASELINE_A_CRC32_TABLE_TSV, BASELINE_A_TSV};

/// The largest relative change of the bitwise crc32's energy per run
/// between the two runs (the firmware image changed between them): the
/// #341 run measured 61.299 nJ against the main table's 61.226 (0.12 %).
const IMAGE_SHIFT: f64 = 0.002;

#[test]
fn the_crc32_table_run_repeats_the_main_tables_bitwise_crc32() {
    let main = Table::parse(BASELINE_A_TSV, "workload").expect("baseline_a.tsv");
    let own = Table::parse(BASELINE_A_CRC32_TABLE_TSV, "workload").expect("its table");
    for key in ["flops", "clock_hz"] {
        assert_eq!(main.named_num(key), own.named_num(key), "{key}");
    }
    let (a, b) = (
        main.one(&[("workload", "crc32")]).expect("main crc32"),
        own.one(&[("workload", "crc32")]).expect("its crc32"),
    );
    for col in ["figure", "cycles", "retired"] {
        assert_eq!(a.cell(col), b.cell(col), "{col}");
    }
    let e = |r: &recant_energy::measured::Row<'_>| r.num("energy_nj").expect("energy");
    let shift = (e(&b) / e(&a) - 1.0).abs();
    println!("bitwise crc32: {} against {} nJ ({shift:e})", e(&a), e(&b));
    assert!(shift <= IMAGE_SHIFT, "{shift}");
    let t = own
        .one(&[("workload", "crc32_table")])
        .expect("crc32_table");
    assert_eq!(t.cell("figure"), Ok("measured"));
    // the same inputs as crc32 by table: far fewer instructions
    assert!(t.num("retired").unwrap() * 4.0 < a.num("retired").unwrap());
    assert_eq!(own.rows.len(), 2);
}

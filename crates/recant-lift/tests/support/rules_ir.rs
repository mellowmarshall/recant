//! The older rules behind the gate that #516 keeps (#509 left them with no
//! test that reaches them), each with a near miss that the gate takes:
//! rustc's kernels IR with one line changed, read with the slice capacity
//! given. Shared by the lifter's `tests/grammar.rs` and recant-smt's
//! `tests/certs/grammar.rs`. The rules #516 deletes (a table's linkage,
//! initializer form and byte order; an aggregate field's width) are named
//! in their readers' module docs with the production or text rule that
//! refuses first.

use super::edit::edited;
use super::grammar_ir::module_edited;

/// `crc32::checksum`: a read-only `&[u8]` slice `%data.0, %data.1`.
pub const CHECKSUM: &str = "5crc328checksum";
/// `crc32::update_block`: reads the table `crc32::TABLE`.
pub const BLOCK: &str = "5crc3212update_block";

/// A near miss: what, the mark of the function read, its IR, the slice
/// capacities, and the part of each reader's refusal that names the rule
/// (`None`: both readers read it).
pub struct RuleMiss {
    pub what: &'static str,
    pub at: &'static str,
    pub ir: String,
    pub caps: Vec<(&'static str, u32)>,
    pub want: Option<&'static str>,
}

/// The near misses, each with its rule.
pub fn near_misses(ir: &str) -> Vec<RuleMiss> {
    let len = "i64 noundef range(i64 0, -9223372036854775808) %data.1";
    let table_line = ir
        .lines()
        .find(|l| l.starts_with("@") && l.contains("5crc325TABLE ="))
        .expect("crc32::TABLE");
    let table = &table_line[..table_line.find(" = ").expect("=") + 3];
    vec![
        RuleMiss {
            what: "the slice element-type rule: `%data.1`'s range of 8-byte elements",
            at: CHECKSUM,
            ir: edited(
                ir,
                CHECKSUM,
                len,
                &len.replace("-9223372036854775808", "1152921504606846976"),
            ),
            caps: vec![("data.0", 8)],
            want: Some("whose element size is not 1, 2 or 4 bytes"),
        },
        RuleMiss {
            what: "not a slice: `%data.0` with no `noalias` (as `forms::raw_by_value`)",
            at: CHECKSUM,
            ir: edited(ir, CHECKSUM, "ptr noalias nofree", "ptr nofree"),
            caps: vec![("data.0", 8)],
            want: Some("not `noalias`"),
        },
        RuleMiss {
            what: "a table whose string holds `, align` (both readers cut at the last one)",
            at: BLOCK,
            ir: module_edited(ir, table, |l| {
                l.replacen("c\"\\00\\00\\00\\00\\960\\07w", "c\", align ", 1)
            }),
            caps: Vec::new(),
            want: None,
        },
    ]
}

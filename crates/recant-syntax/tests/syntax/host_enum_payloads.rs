#![doc = "Per-variant payload word layouts on host enum metadata."]

use recant_syntax::host_enums::{EnumInfo, PayloadSlot};
use recant_syntax::host_layout::{Kind, Layout, read_file_tagged};

const MAIN: &str = "edition \"2027\"
enum Unit { A, B, C }
struct Sub { x: u16, y: i64 }
enum Scalars { U, B(bool), N(u8, i8, u16, i16), R(u32, i32), W(u64, i64), Rec { a: u8, w: u64 }, T(u8, Sub) }
enum Mode { A, B }
struct Top { mode: Mode, ok: bool, b: u8, s: i8, w: u64, sub: Sub }
enum Tri { Off, Wrap(Top) }
struct Flag { f: bool, md: Mode }
enum Inner { Zero, Val(Flag) }
struct Holder { inner: Inner, n: u8 }
enum Outer { Idle, Hold(Holder) }
struct Cfg { tri: Tri }
u: Unit
sc: Scalars
t: Tri
ou: Outer
ts: [Tri; 2]
cfg: Cfg
cfgs: [Cfg; 2]
out: u32
fn main() { out += 1 }
";

const LIB: &str = "edition \"2027\"
enum Mode { A, B }
struct Top { mode: Mode, ok: bool }
enum Tri { Off, Wrap(Top) }
";

const IMPORTER: &str = "edition \"2027\"
import \"lib.rc\" as lib
t: lib::Tri
out: u32
fn main() { out += 1 }
";

fn layout() -> Layout {
    read(&[("main.rc", MAIN)])
}

fn read(files: &[(&str, &str)]) -> Layout {
    let dir = std::env::temp_dir().join(format!(
        "recant-host-enum-payloads-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, src) in files {
        std::fs::write(dir.join(name), src).unwrap();
    }
    let (name, src) = files.last().unwrap();
    let layout = read_file_tagged(&dir.join(name), src, false).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    layout
}

fn info<'a>(layout: &'a Layout, source: &str) -> &'a EnumInfo {
    let found: Vec<_> = layout.enums.iter().filter(|e| e.source == source).collect();
    assert_eq!(found.len(), 1, "{source} in {:?}", layout.enums);
    found[0]
}

use PayloadSlot::{Bool, Raw, Unused, WideHigh};

fn small(bits: u32, signed: bool) -> PayloadSlot {
    PayloadSlot::Small { bits, signed }
}

fn low(signed: bool) -> PayloadSlot {
    PayloadSlot::WideLow { signed }
}

fn tag(record: &str, count: u32, payload_words: usize) -> PayloadSlot {
    PayloadSlot::EnumTag {
        record: record.into(),
        count,
        payload_words,
    }
}

#[test]
fn unit_enums_have_one_empty_payload_per_variant() {
    let layout = layout();
    let unit = info(&layout, "Unit");
    assert!(unit.unit_only);
    assert_eq!(unit.variant_payloads, vec![Vec::<PayloadSlot>::new(); 3]);
}

#[test]
fn scalar_record_and_tuple_payloads_map_every_word_in_offset_order() {
    let layout = layout();
    let sc = info(&layout, "Scalars");
    assert_eq!(
        sc.variant_payloads,
        vec![
            vec![Unused; 4],
            vec![Bool, Unused, Unused, Unused],
            vec![
                small(8, false),
                small(8, true),
                small(16, false),
                small(16, true)
            ],
            vec![Raw, Raw, Unused, Unused],
            vec![low(false), WideHigh, low(true), WideHigh],
            vec![small(8, false), low(false), WideHigh, Unused],
            vec![small(8, false), small(16, false), low(true), WideHigh],
        ]
    );
}

#[test]
fn struct_payloads_flatten_unit_enums_scalars_and_sub_structs() {
    let layout = layout();
    let tri = info(&layout, "Tri");
    let wrap = vec![
        tag("Mode", 2, 0),
        Bool,
        small(8, false),
        small(8, true),
        low(false),
        WideHigh,
        small(16, false),
        low(true),
        WideHigh,
    ];
    assert_eq!(tri.variant_payloads, vec![vec![Unused; 9], wrap]);
}

#[test]
fn nested_tagged_enums_record_their_tag_and_payload_span() {
    let layout = layout();
    let outer = info(&layout, "Outer");
    assert_eq!(
        outer.variant_payloads,
        vec![
            vec![Unused; 4],
            vec![tag("Inner", 2, 2), Raw, Raw, small(8, false)]
        ]
    );
    let inner = info(&layout, "Inner");
    assert_eq!(
        inner.variant_payloads,
        vec![vec![Unused, Unused], vec![Bool, tag("Mode", 2, 0)]]
    );
}

#[test]
fn enums_reached_only_through_payloads_are_listed_without_host_records() {
    let layout = read(&[("lib.rc", LIB), ("main.rc", IMPORTER)]);
    let mode = info(&layout, "lib::Mode");
    assert_eq!(mode.record, "lib__Mode");
    assert_eq!(mode.variants, ["A", "B"]);
    assert!(mode.unit_only);
    assert!(layout.records.iter().all(|r| r.name != "lib__Mode"));
    assert!(layout.records.iter().any(|r| r.name == "lib__Tri"));
    assert_eq!(
        info(&layout, "lib::Tri").variant_payloads,
        vec![vec![Unused, Unused], vec![tag("lib__Mode", 2, 0), Bool]]
    );
}

#[test]
fn enum_arrays_and_struct_fields_name_the_payload_enum_record() {
    let layout = layout();
    let kind = |name: &str| {
        let g = layout.globals.iter().find(|g| g.name == name).unwrap();
        g.kind.clone()
    };
    assert!(matches!(kind("ts"), Kind::RecordArray(2, r) if r == "Tri"));
    assert!(matches!(kind("cfgs"), Kind::RecordArray(2, r) if r == "Cfg"));
    let cfg = layout.records.iter().find(|r| r.name == "Cfg").unwrap();
    assert!(matches!(&cfg.fields[0].kind, Kind::Record(r) if r == "Tri"));
    assert_eq!(info(&layout, "Tri").variant_payloads[1].len(), 9);
}

const DIRECT: &str = "edition \"2027\"
enum Mode { A, B }
enum Inner { Zero, Val(u32), Big(u64) }
enum Outer { Idle, Wrap(Mode), Hold(Inner) }
type P = (u32, Mode)
enum U { Off, Pair(P) }
enum Top { Off, Nest(Outer) }
o: Outer
u: U
top: Top
out: u32
fn main() { out += 1 }
";

const DIRECT_LIB: &str = "edition \"2027\"
enum Mode { A, B }
enum Inner { Zero, Val(u32) }
";

const DIRECT_IMPORTER: &str = "edition \"2027\"
import \"lib.rc\" as lib
type LP = (u32, lib::Mode)
enum Outer { Idle, Wrap(lib::Mode), Hold(lib::Inner), Pair(LP) }
o: Outer
out: u32
fn main() { out += 1 }
";

#[test]
fn direct_enum_payloads_record_the_inner_tag_and_payload_span() {
    let layout = read(&[("main.rc", DIRECT)]);
    let outer = info(&layout, "Outer");
    assert!(!outer.unit_only);
    assert_eq!(outer.variants, ["Idle", "Wrap", "Hold"]);
    assert_eq!(
        outer.variant_payloads,
        vec![
            vec![Unused; 3],
            vec![tag("Mode", 2, 0), Unused, Unused],
            vec![tag("Inner", 3, 2), Raw, Raw],
        ]
    );
    assert_eq!(
        info(&layout, "Inner").variant_payloads,
        vec![
            vec![Unused, Unused],
            vec![Raw, Unused],
            vec![low(false), WideHigh]
        ]
    );
    assert!(info(&layout, "Mode").unit_only);
}

#[test]
fn tuple_alias_payloads_flatten_the_scalar_and_the_enum_tag() {
    let layout = read(&[("main.rc", DIRECT)]);
    assert_eq!(
        info(&layout, "U").variant_payloads,
        vec![vec![Unused, Unused], vec![Raw, tag("Mode", 2, 0)]]
    );
}

#[test]
fn doubly_nested_direct_enum_payloads_keep_variant_dependent_words_raw() {
    let layout = read(&[("main.rc", DIRECT)]);
    assert_eq!(
        info(&layout, "Top").variant_payloads,
        vec![vec![Unused; 4], vec![tag("Outer", 3, 3), Raw, Raw, Raw],]
    );
}

#[test]
fn imported_direct_enum_payloads_name_the_imported_records() {
    let layout = read(&[("lib.rc", DIRECT_LIB), ("main.rc", DIRECT_IMPORTER)]);
    assert_eq!(
        info(&layout, "Outer").variant_payloads,
        vec![
            vec![Unused, Unused],
            vec![tag("lib__Mode", 2, 0), Unused],
            vec![tag("lib__Inner", 2, 1), Raw],
            vec![Raw, tag("lib__Mode", 2, 0)],
        ]
    );
    let mode = info(&layout, "lib::Mode");
    assert_eq!(mode.record, "lib__Mode");
    assert!(mode.unit_only);
    let inner = info(&layout, "lib::Inner");
    assert_eq!(inner.record, "lib__Inner");
    assert_eq!(inner.variant_payloads, vec![vec![Unused], vec![Raw]]);
}

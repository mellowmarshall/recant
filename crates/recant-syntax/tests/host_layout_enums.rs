#![doc = "Nominal enum metadata on host layouts."]

use recant_syntax::host_enums::{EnumInfo, PayloadSlot};
use recant_syntax::host_layout::{Kind, Layout, read_file_tagged};
use std::path::PathBuf;

const LIB: &str = "edition \"2027\"\nenum Mode { X, Y, Z }\nenum Tagged { Off, On(u32) }\n";

const MAIN: &str = "edition \"2027\"
import \"lib.rc\" as lib
enum Mode { A, B, C }
enum Tagged { Off, On(u32) }
struct Inner { mode: Mode }
struct Cfg { mode: Mode, inner: Inner, tagged: Tagged }
mv: Mode
lib_mv: lib::Mode
lib_t: lib::Tagged
t: Tagged
modes: [Mode; 4]
tagged: [Tagged; 4]
cfgs: [Cfg; 2]
out: u32
fn main() { out += 1 }
";

fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "recant-host-enums-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn read(tag: &str, files: &[(&str, &str)], cpp: bool) -> Layout {
    let dir = dir(tag);
    for (name, src) in files {
        std::fs::write(dir.join(name), src).unwrap();
    }
    let path = dir.join(files.last().unwrap().0);
    let src = std::fs::read_to_string(&path).unwrap();
    let layout = read_file_tagged(&path, &src, cpp).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    layout
}

fn info(layout: &Layout, source: &str) -> EnumInfo {
    let found: Vec<_> = layout.enums.iter().filter(|e| e.source == source).collect();
    assert_eq!(found.len(), 1, "{source} in {:?}", layout.enums);
    found[0].clone()
}

fn expect(record: &str, source: &str, variants: &[&str], unit_only: bool) -> EnumInfo {
    EnumInfo {
        record: record.into(),
        source: source.into(),
        variants: variants.iter().map(|v| (*v).into()).collect(),
        unit_only,
        variant_payloads: match unit_only {
            true => vec![Vec::new(); variants.len()],
            false => vec![vec![PayloadSlot::Unused], vec![PayloadSlot::Raw]],
        },
    }
}

fn global_record(layout: &Layout, name: &str) -> String {
    match &layout.globals.iter().find(|g| g.name == name).unwrap().kind {
        Kind::Record(r) | Kind::RecordArray(_, r) => r.clone(),
        other => panic!("{name} is {other:?}"),
    }
}

#[test]
fn local_and_imported_enums_stay_distinct_in_c_and_cpp_layouts() {
    for (cpp, sep) in [(false, "__"), (true, "_")] {
        let layout = read(
            &format!("q{cpp}"),
            &[("lib.rc", LIB), ("main.rc", MAIN)],
            cpp,
        );
        let lib_record = format!("lib{sep}Mode");
        let lib_tagged = format!("lib{sep}Tagged");
        assert_eq!(
            info(&layout, "Mode"),
            expect("Mode", "Mode", &["A", "B", "C"], true)
        );
        assert_eq!(
            info(&layout, "lib::Mode"),
            expect(&lib_record, "lib::Mode", &["X", "Y", "Z"], true)
        );
        assert_eq!(
            info(&layout, "Tagged"),
            expect("Tagged", "Tagged", &["Off", "On"], false)
        );
        assert_eq!(
            info(&layout, "lib::Tagged"),
            expect(&lib_tagged, "lib::Tagged", &["Off", "On"], false)
        );
        assert_eq!(layout.enums.len(), 4);
        assert_eq!(global_record(&layout, "mv"), "Mode");
        assert_eq!(global_record(&layout, "lib_mv"), lib_record);
        assert_eq!(global_record(&layout, "lib_t"), lib_tagged);
        assert_eq!(global_record(&layout, "modes"), "Mode");
        assert_eq!(global_record(&layout, "tagged"), "Tagged");
        for e in &layout.enums {
            assert!(layout.records.iter().any(|r| r.name == e.record), "{e:?}");
        }
        assert!(
            layout
                .enums
                .iter()
                .all(|e| e.record != "Cfg" && e.record != "Inner")
        );
    }
}

#[test]
fn nested_struct_fields_name_their_enum_records() {
    let layout = read("nested", &[("lib.rc", LIB), ("main.rc", MAIN)], false);
    let cfg = layout.records.iter().find(|r| r.name == "Cfg").unwrap();
    let kinds: Vec<_> = cfg
        .fields
        .iter()
        .map(|f| match &f.kind {
            Kind::Record(r) => r.as_str(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(kinds, ["Mode", "Inner", "Tagged"]);
    assert!(
        layout
            .enums
            .iter()
            .any(|e| e.record == "Mode" && e.unit_only)
    );
    assert!(
        layout
            .enums
            .iter()
            .any(|e| e.record == "Tagged" && !e.unit_only)
    );
}

#[test]
fn unaliased_import_uses_the_bare_enum_name() {
    let main = "edition \"2027\"\nimport \"lib.rc\"\nmv: Mode\nout: u32\nfn main() { out += 1 }\n";
    let layout = read("bare", &[("lib.rc", LIB), ("main.rc", main)], false);
    assert_eq!(
        layout.enums,
        [expect("Mode", "Mode", &["X", "Y", "Z"], true)]
    );
    assert_eq!(global_record(&layout, "mv"), "Mode");
}

#[test]
fn layouts_without_enums_have_no_enum_metadata() {
    let main = "edition \"2027\"\nstruct P { x: u32 }\np: P\nout: u32\nfn main() { out += 1 }\n";
    let layout = read("none", &[("main.rc", main)], false);
    assert!(layout.enums.is_empty());
}

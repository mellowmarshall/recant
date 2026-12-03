#![doc = "Type alias and qualified import regression coverage."]

use recant_fmt::format_str;

#[test]
fn aliases_and_qualified_paths_format_idempotently() {
    let source = "edition \"2027\"\nimport \"lib.rc\" as lib\ntype Word=u32\ntype Block=[Word;lib::N]\nx:lib::Word\nfn main(){cant lib::step(&mut x)}";
    let formatted = format_str(source).unwrap();
    assert!(
        formatted.contains("type Block = [Word; lib::N]"),
        "{formatted}"
    );
    assert!(formatted.contains("import \"lib.rc\" as lib"));
    assert!(formatted.contains("cant lib::step(&mut x)"));
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    let legacy = "type as\nprocedure main\n  type += as\n";
    assert_eq!(format_str(legacy).unwrap(), legacy);
}

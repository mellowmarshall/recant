#![doc = "Type alias and qualified import regression coverage."]

use recant_syntax::diag::Code;
use recant_syntax::{parse_checked, parse_file_checked};
use std::path::Path;

#[test]
fn qualified_modules_and_aliases_check_from_real_files() {
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/qualified_aliases.rc");
    let source = std::fs::read_to_string(&file).unwrap();
    parse_file_checked(&file, &source).unwrap();
}

#[test]
fn alias_secrecy_and_scalar_payloads_share_existing_types() {
    let source = r#"edition "2027"
type Word = u32
type Next = Word
type Key = secret Word
type Block = [Next; 2]
enum Mode { Idle, Add(Word), Pair { a: Next, b: Word } }
type M = Mode
struct Frame { hdr: Block, mode: M }
secret key: Key
f: Frame
out: Word
fn take(k: &Key, w: &mut Word, blk: &mut Block, mode: &M) { w += declassify(k) }
fn main() {
  cant take(&key, &mut out, &mut f.hdr, &f.mode)
  local as: Word = 0 {} delocal as = 0
  with { let as: Word = 1 } { out += as }
}
"#;
    parse_checked(source).unwrap();
    for source in [
        "type as\nprocedure main type += as",
        "edition \"2026\"\ntype as\nprocedure main type += as",
        "edition \"2027\"\nas: u32\nfn main() { as += 1 }",
    ] {
        parse_checked(source).unwrap();
    }
}

#[test]
fn alias_errors_have_original_source_spans() {
    for (source, code, token) in [
        (
            "type A = Missing\nfn main() {}",
            Code::UnknownStruct,
            "Missing",
        ),
        (
            "type A = u32\ntype A = i32\nfn main() {}",
            Code::Duplicate,
            "A",
        ),
        (
            "type A = u32\nconst A = 1\nfn main() {}",
            Code::Duplicate,
            "A",
        ),
        (
            "type A = u32\nfn A() {}\nfn main() {}",
            Code::Duplicate,
            "A",
        ),
        (
            "type A = B\ntype B = A\nfn main() {}",
            Code::UnknownStruct,
            "B",
        ),
        (
            "type A = [u32; 2]\nfn main() { local x: A = 0 {} delocal x = 0 }",
            Code::TypeMismatch,
            "A",
        ),
        (
            "type A = [u32; 2]\nfn main() { with { let x: A = 0 } {} }",
            Code::TypeMismatch,
            "A",
        ),
    ] {
        let source = format!("edition \"2027\"\n{source}");
        let diagnostics = parse_checked(&source).unwrap_err();
        let d = diagnostics.iter().find(|d| d.code == code).unwrap();
        assert_eq!(&source[d.span.start..d.span.end], token, "{diagnostics:?}");
    }
    assert!(parse_checked("edition \"2027\"\nsecret x: secret u32\nfn main() {}").is_err());
}

#[test]
fn qualified_names_do_not_leak_and_diagnostics_keep_original_spans() {
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/qualified_aliases.rc");
    for (tail, code, spelling) in [
        (
            "import \"modules/alias_b.rc\" as a\nfn main() {}",
            Code::Duplicate,
            "a",
        ),
        ("type a = u32\nfn main() {}", Code::Duplicate, "a"),
        ("fn a() {}\nfn main() {}", Code::Duplicate, "a"),
        ("fn main() { cant step() }", Code::UnknownProcedure, "step"),
        (
            "fn main() { cant a::missing() }",
            Code::UnknownProcedure,
            "a::missing",
        ),
        ("x: u32\nfn main() { x += N }", Code::Undeclared, "N"),
        (
            "type A = Missing\nfn main() {}",
            Code::UnknownStruct,
            "Missing",
        ),
    ] {
        let src = format!("edition \"2027\"\nimport \"modules/alias_a.rc\" as a\n{tail}");
        let errors = parse_file_checked(&file, &src).unwrap_err();
        let error = errors
            .iter()
            .find(|e| e.code == code)
            .unwrap_or_else(|| panic!("{errors:?}"));
        assert_eq!(
            &src[error.span.start..error.span.end],
            spelling,
            "{errors:?}"
        );
    }
}

#[test]
fn scalar_alias_secrecy_reaches_arrays_and_enum_payloads() {
    let source = include_str!("../../../spec/lang/ed2027/secret_aliases.rc");
    parse_checked(source).unwrap();
    for (from, to) in [
        ("local scratch: Key", "local scratch: u32"),
        ("out += declassify(value)", "out += value"),
        ("declassify(tmp)", "tmp"),
        ("dst += declassify(value)", "dst += value"),
    ] {
        let errors = parse_checked(&source.replace(from, to)).unwrap_err();
        assert!(
            errors.iter().any(|d| d.code == Code::SecretFlow),
            "{errors:?}"
        );
    }
}

#[test]
fn private_nested_aliases_isolate_and_do_not_collide_or_leak() {
    let dir = std::env::temp_dir().join(format!(
        "recant-nested-alias-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("leaf1.rc"),
        "edition \"2027\"\nconst N = 3\nstruct State { v: u32 }\nenum Mode { Idle, On(u32) }\nfn bump(x: &mut u32) { x += N }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("leaf2.rc"),
        "edition \"2027\"\nconst N = 5\nstruct State { v: u32 }\nenum Mode { Idle, On(u32) }\nfn bump(x: &mut u32) { x += N }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("a.rc"),
        "edition \"2027\"\nimport \"leaf1.rc\" as leaf\nstruct WrapA { s: leaf::State }\nfn from_a(x: &mut u32) { cant leaf::bump(x) }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b.rc"),
        "edition \"2027\"\nimport \"leaf2.rc\" as leaf\nstruct WrapB { s: leaf::State }\nfn from_b(x: &mut u32) { cant leaf::bump(x) }\n",
    )
    .unwrap();
    let main = dir.join("main.rc");
    let ok_src = "edition \"2027\"\nimport \"a.rc\"\nimport \"b.rc\"\nx: u32\nwa: WrapA\nwb: WrapB\nfn main() {\n  cant from_a(&mut x)\n  cant from_b(&mut x)\n  wa.s.v += 1\n  wb.s.v += 2\n}\n";
    parse_file_checked(&main, ok_src).unwrap();

    for (src, code) in [
        (
            "edition \"2027\"\nimport \"a.rc\"\nx: u32\nfn main() { x += leaf::N }\n",
            Code::UnknownField,
        ),
        (
            "edition \"2027\"\nimport \"a.rc\"\ns: leaf::State\nfn main() {}\n",
            Code::UnknownStruct,
        ),
        (
            "edition \"2027\"\nimport \"a.rc\"\nmd: leaf::Mode\nfn main() {}\n",
            Code::UnknownStruct,
        ),
        (
            "edition \"2027\"\nimport \"a.rc\"\nx: u32\nfn main() { cant leaf::bump(&mut x) }\n",
            Code::UnknownProcedure,
        ),
        (
            "edition \"2027\"\nimport \"a.rc\" as mid\nx: u32\nfn main() { x += mid::leaf::N }\n",
            Code::UnknownField,
        ),
        (
            "edition \"2027\"\nimport \"a.rc\" as mid\ns: mid::leaf::State\nfn main() {}\n",
            Code::UnknownStruct,
        ),
        (
            "edition \"2027\"\nimport \"a.rc\" as mid\nmd: mid::leaf::Mode\nfn main() {}\n",
            Code::UnknownStruct,
        ),
        (
            "edition \"2027\"\nimport \"a.rc\" as mid\nx: u32\nfn main() { cant mid::leaf::bump(&mut x) }\n",
            Code::UnknownProcedure,
        ),
    ] {
        let errs = parse_file_checked(&main, src).unwrap_err();
        assert!(
            errs.iter().any(|d| d.code == code),
            "{src}\nexpected {code:?}, got {errs:?}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn qualified_struct_array_param_enforces_raw_memory_mix() {
    let dir = std::env::temp_dir().join(format!(
        "recant-arrbox-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("arr_mod.rc"),
        "edition \"2027\"\nstruct ArrBox { buf: [u32; 4] }\n",
    )
    .unwrap();
    let main = dir.join("main.rc");
    let src = "edition \"2027\"\nimport \"arr_mod.rc\" as a\nx: u32\nfn use_arr_box(b: &mut a::ArrBox) { b.buf[0] += 1 }\nfn main() { x <=> m[0] }\n";
    let errs = parse_file_checked(&main, src).unwrap_err();
    assert!(
        errs.iter().any(|d| d.code == Code::RawMemoryMix),
        "{errs:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn alias_collisions_and_record_kind_checks_reject_mismatches() {
    for (body, code) in [
        ("type X = u32\nX: u32\nfn main() {}", Code::Duplicate),
        ("X: u32\ntype X = u32\nfn main() {}", Code::Duplicate),
        ("type X = u32\nX: [u32; 2]\nfn main() {}", Code::Duplicate),
        (
            "struct S { v: u32 }\ntype X = u32\nX: S\nfn main() {}",
            Code::Duplicate,
        ),
        ("type X = u32\nfn f(X: u32) {}\nfn main() {}", Code::Shadow),
        (
            "type X = u32\nfn main() { local X = 0 {} delocal X = 0 }",
            Code::Shadow,
        ),
        (
            "type X = u32\nfn main() { with { let X = 0 } {} }",
            Code::Shadow,
        ),
        ("type X = u32\nfn main() { for X in 0..1 {} }", Code::Shadow),
        (
            "enum Mode { Idle }\ntype Bad = struct Mode\nx: Bad\nfn main() {}",
            Code::UnknownStruct,
        ),
        (
            "struct Pair { a: u32 }\ntype Bad = enum Pair\nfn main() {}",
            Code::UnknownStruct,
        ),
        (
            "type W = u32\nstruct W x\nfn main() {}",
            Code::UnknownStruct,
        ),
        ("type W = u32\nenum W x\nfn main() {}", Code::UnknownStruct),
        (
            "enum Mode { Idle }\ntype M = Mode\nstruct M x\nfn main() {}",
            Code::UnknownStruct,
        ),
        (
            "struct Pair { a: u32 }\ntype P = Pair\nenum P x\nfn main() {}",
            Code::UnknownStruct,
        ),
    ] {
        let src = format!("edition \"2027\"\n{body}");
        let errs = parse_checked(&src).unwrap_err();
        assert!(
            errs.iter().any(|d| d.code == code),
            "{body}\nexpected {code:?}, got {errs:?}"
        );
    }
    for ok in [
        "enum Mode { Idle }\ntype M = Mode\nenum M x\nfn main() {}",
        "struct Pair { a: u32 }\ntype P = Pair\nstruct P x\nfn main() {}",
        "enum Mode { Idle }\ntype M = enum Mode\nx: M\nfn main() {}",
        "struct Pair { a: u32 }\ntype P = struct Pair\nx: P\nfn main() {}",
    ] {
        parse_checked(&format!("edition \"2027\"\n{ok}")).unwrap();
    }
}

#[test]
fn private_nested_alias_constants_work_in_expressions_consts_and_contracts() {
    let dir = std::env::temp_dir().join(format!(
        "recant-nested-const-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("leaf.rc"),
        concat!(
            "edition \"2027\"\n",
            "const N = 4\n",
            "const WIDE = 0x100000001\n",
            "const BYTES = b\"AB\"\n",
            "struct LeafState { v: u32 }\n",
            "enum LeafMode { Idle, On(u32) }\n",
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("mid.rc"),
        concat!(
            "edition \"2027\"\n",
            "import \"leaf.rc\" as leaf\n",
            "const M = leaf::N + 1\n",
            "const B = leaf::BYTES[0] + len(leaf::BYTES)\n",
            "type ExportMode = leaf::LeafMode\n",
            "fn use_consts(x: &mut u32, w: &mut u64, md: &mut ExportMode)\n",
            "  requires x < leaf::N\n",
            "{\n",
            "  x += leaf::N\n",
            "  x -= M - 1\n",
            "  with { let t: u32 = leaf::N } { x += t }\n",
            "  local t: u32 = leaf::N { x -= t } delocal t = leaf::N\n",
            "  if x == leaf::N { skip } else { skip }\n",
            "  w += leaf::WIDE\n",
            "  x += leaf::BYTES[0] + len(leaf::BYTES)\n",
            "  x -= B\n",
            "  match md {\n",
            "    leaf::LeafMode::Idle => {},\n",
            "    leaf::LeafMode::On(v) => { x += v }\n",
            "  }\n",
            "}\n",
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("bad_kind.rc"),
        "edition \"2027\"\nimport \"leaf.rc\" as leaf\nfn bad(x: &mut u32) { cant leaf::N(x) }\n",
    )
    .unwrap();
    let main = dir.join("main.rc");
    for (import_line, mode_ty, call_line, const_line) in [
        (
            "import \"mid.rc\"",
            "ExportMode",
            "cant use_consts(&mut x, &mut w, &mut md)",
            "x += M",
        ),
        (
            "import \"mid.rc\" as mid",
            "mid::ExportMode",
            "cant mid::use_consts(&mut x, &mut w, &mut md)",
            "x += mid::M",
        ),
    ] {
        let src = format!(
            "edition \"2027\"\n{import_line}\nx: u32\nw: u64\nmd: {mode_ty}\nfn main() {{\n  {call_line}\n  {const_line}\n}}\n"
        );
        parse_file_checked(&main, &src).unwrap();
    }
    let bad_src = "edition \"2027\"\nimport \"bad_kind.rc\" as b\nx: u32\nfn main() { cant b::bad(&mut x) }\n";
    let errs = parse_file_checked(&main, bad_src).unwrap_err();
    assert!(
        errs.iter()
            .any(|d| d.code == Code::UnknownProcedure && !d.message.contains("$0::")),
        "{errs:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

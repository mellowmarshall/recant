//! Apply the edits from the stdio server and check its next diagnostics publication.

use crate::json::{Json, object, string};
use crate::protocol::{TempDir, apply, doc, field, put};
use crate::queries::{diag_codes, quickfix_edits, started, take_quickfix};

const URI: &str = "file:///edition-2027-actions.rc";
const HEADER: &str = "edition \"2027\"\n";

fn repaired(uri: &str, text: &str, code: &str) -> String {
    let mut client = started();
    client.open(uri, text);
    let diagnostics = client.published(uri, Some(1));
    assert_eq!(diagnostics.len(), 1, "{text}: {diagnostics:?}");
    let diagnostic = &diagnostics[0];
    assert_eq!(
        field(diagnostic, "code").str(),
        Some(code),
        "{diagnostic:?}"
    );
    let mut params = doc(uri);
    put(&mut params, "range", field(diagnostic, "range").clone());
    put(
        &mut params,
        "context",
        object([
            ("only", Json::Array(vec![string("quickfix")])),
            ("diagnostics", Json::Array(diagnostics.clone())),
        ]),
    );
    let response = client.request("textDocument/codeAction", params);
    assert_eq!(field(&response, "jsonrpc").str(), Some("2.0"));
    let actions: Vec<_> = field(&response, "result")
        .array()
        .unwrap()
        .iter()
        .filter(|action| action.get("edit").is_some())
        .collect();
    assert_eq!(actions.len(), 1, "{text}: {response:?}");
    let action = actions[0];
    assert_eq!(field(action, "kind").str(), Some("quickfix"));
    assert_eq!(field(action, "diagnostics"), &Json::Array(diagnostics));
    let changes = field(field(action, "edit"), "changes");
    assert!(matches!(changes, Json::Object(files) if files.len() == 1));
    let fixed = apply(text, field(changes, uri));
    client.did_change(uri, 2, &fixed);
    let remaining = client.published(uri, Some(2));
    assert!(remaining.is_empty(), "{fixed}: {remaining:?}");
    client.close();
    fixed
}

fn check(shape: &str, code: &str, before: &str, after: &str) {
    let src = format!("{HEADER}/// Café 🧭\n{shape}\n");
    assert_eq!(
        repaired(URI, &src.replace('@', before), code),
        src.replace('@', after)
    );
}

#[test]
fn insert_needs_before_fails_and_contracts() {
    check(
        "fn read() needs [Memory] { skip }\nproof undo for read()@ fails [] requires 1 { skip }\nfn main() {}",
        "R-EFF-001",
        "",
        " needs [Memory]",
    );
}

#[test]
fn insert_fails_after_needs_before_contracts() {
    check(
        "fn read() fails [Bounds] { skip }\nproof undo for read() needs []@\n  ensures 1 { skip }\nfn main() {}",
        "R-EFF-002",
        "",
        " fails [Bounds]",
    );
}

#[test]
fn append_capability_to_the_callers_list() {
    check(
        "x: u32\nfn step() { park x; wake x }\nfn main() needs [Memory@,] { cant step() }",
        "R-EFF-001",
        "",
        ", Park",
    );
    check(
        "x: u32\nfn main() needs [@] { burn x }",
        "R-EFF-001",
        "",
        "Burn",
    );
}

#[test]
fn append_trap_to_the_right_clause() {
    for (before, after) in [("", "Assert"), ("Bounds", "Bounds, Assert")] {
        check(
            "fn main() needs [] fails [@] { assert 1 }",
            "R-EFF-002",
            before,
            after,
        );
    }
}

#[test]
fn replace_close_effect_spellings() {
    for (before, after) in [
        ("needs [Brun]", "needs [Burn]"),
        ("needs [memory]", "needs [Memory]"),
        ("fails [div_zero]", "fails [DivZero]"),
        ("fails [DivZer]", "fails [DivZero]"),
    ] {
        check("fn main() @ { skip }", "R-EFF-003", before, after);
    }
    check("fn main() needs [@] { skip }", "R-SYN-001", "burn", "Burn");
    check(
        "fn main() requires 1 needs [@] { skip }",
        "R-SYN-001",
        "burn",
        "Burn",
    );
    check(
        "fn main() fails [@] { skip }",
        "R-SYN-001",
        "assert",
        "Assert",
    );
    check(
        "trait Read { fn read(&mut self) needs [@]; }\nfn main() {}",
        "R-EFF-003",
        "Memroy",
        "Memory",
    );
}

#[test]
fn remove_duplicate_preserving_comments_and_commas() {
    check(
        "fn main() needs [Burn@, Park] { skip }",
        "R-EFF-003",
        ", Burn",
        "",
    );
    check(
        "fn main() fails [Bounds, Assert@] { skip }",
        "R-EFF-003",
        ", Bounds",
        "",
    );
    check(
        "fn main() needs [Park@] { skip }",
        "R-EFF-003",
        ", // 🧭\n  Park",
        " // 🧭\n  ",
    );
}

#[test]
fn generate_all_required_items_without_copying_defaults_or_existing_items() {
    check(
        concat!(
            "trait Step {\n",
            "  const ENABLED: bool;\n",
            "  const V: u32;\n",
            "  const K: u32 = 4;\n",
            "  fn step(&mut self, x: &u32) needs [Memory] fails [Bounds];\n",
            "  fn noop(&mut self) { skip }\n",
            "  const fn zero() -> u32;\n",
            "  const fn one() -> u32 { 1 }\n",
            "}\nstruct X { v: u32 }\n",
            "impl Step for X {\n    const V: u32 = 7;\n    // keep 🧭\n@}\nfn main() {}"
        ),
        "R-TRT-002",
        "",
        concat!(
            "    const ENABLED: bool = false;\n",
            "    fn step(&mut self, x: &u32) needs [Memory] fails [Bounds] { skip }\n",
            "    const fn zero() -> u32 { 0 }\n"
        ),
    );
}

#[test]
fn generate_constants_and_substitute_trait_arguments() {
    check(
        "trait Values<T> { const ITEMS: [T; 2]; const fn enabled() -> bool; }\nstruct S { v: u32 }\nimpl Values<u32> for S {@}\nfn main() {}",
        "R-TRT-002",
        "",
        "\n  const ITEMS: [u32; 2] = [0; 2];\n  const fn enabled() -> bool { false }\n",
    );
    check(
        "trait Mix<T, const N: usize> { fn mix(&mut self, x: &[T; N]); }\nstruct S { v: u32 }\nimpl Mix<u32, 3> for S {@}\nfn main() {}",
        "R-TRT-002",
        "",
        "\n  fn mix(&mut self, x: &[u32; 3]) { skip }\n",
    );
    check(
        "trait Value { const fn size() -> u32; }\nstruct S { v: u32 }\nimpl Value for S {@}\nfn main() {}",
        "R-TRT-002",
        "",
        "\n  const fn size() -> u32 { 0 }\n",
    );
}

#[test]
fn method_generics_shadow_only_their_own_trait_bindings() {
    check(
        concat!(
            "trait Foo<T> { fn bar<T>(&mut self, x: &T); fn next(&mut self, y: &T); }\n",
            "struct S { v: u32 }\nimpl Foo<u32> for S {@}\nfn main() {}"
        ),
        "R-TRT-002",
        "",
        "\n  fn bar<T>(&mut self, x: &T) { skip }\n  fn next(&mut self, y: &u32) { skip }\n",
    );
    check(
        concat!(
            "trait Step {}\ntrait Foo<T> { fn bar<T: Step>(&mut self, x: &T); }\n",
            "struct S { v: u32 }\nimpl Foo<u32> for S {@}\nfn main() {}"
        ),
        "R-TRT-002",
        "",
        "\n  fn bar<T: Step>(&mut self, x: &T) { skip }\n",
    );
    check(
        concat!(
            "trait Scale<const N: usize> { const fn zeros<const N: usize>() -> [u32; N]; }\n",
            "struct S { v: u32 }\nimpl Scale<4> for S {@}\nfn main() {}"
        ),
        "R-TRT-002",
        "",
        "\n  const fn zeros<const N: usize>() -> [u32; N] { [0; N] }\n",
    );
}

#[test]
fn compound_const_arguments_preserve_precedence() {
    check(
        concat!(
            "trait Scale<const N: usize> { fn scale(&mut self, x: &[u32; N]) requires N * 2; }\n",
            "struct S { v: u32 }\nimpl Scale<1 + 2> for S {@}\nfn main() {}"
        ),
        "R-TRT-002",
        "",
        "\n  fn scale(&mut self, x: &[u32; (1 + 2)]) requires (1 + 2) * 2 { skip }\n",
    );
}

#[test]
fn imported_trait_uses_defining_module_for_types_and_defaults() {
    let tmp = TempDir::new("pair", "ed2027");
    let lib = format!(
        "{HEADER}pub struct Pair {{ a: u32, b: u32 }}\npub trait HasPair {{ const P: Pair; fn take(&mut self, p: &Pair); }}\n"
    );
    let (path, _) = tmp.write("traits.rc", &lib);
    let src = format!(
        "{HEADER}import \"traits.rc\" as api\nstruct S {{ v: u32 }}\nimpl api::HasPair for S {{}}\nfn main() {{}}\n"
    );
    let fixed = repaired(&tmp.uri("main.rc"), &src, "R-TRT-002");
    assert_eq!(
        fixed,
        src.replace(
            "S {}",
            concat!(
                "S {\n  const P: api::Pair = api::Pair { a: 0, b: 0 };\n",
                "  fn take(&mut self, p: &api::Pair) { skip }\n}"
            )
        )
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), lib);
}

#[test]
fn imported_trait_can_combine_its_types_with_impl_arguments() {
    let tmp = TempDir::new("mixed", "ed2027");
    let lib = format!(
        "{HEADER}pub struct Pair {{ a: u32, b: u32 }}\npub trait HasPair<T> {{ const P: (Pair, T); }}\n"
    );
    tmp.write("traits.rc", &lib);
    let src = format!(
        "{HEADER}import \"traits.rc\" as api\nstruct S {{ v: u32 }}\nimpl api::HasPair<S> for S {{}}\nfn main() {{}}\n"
    );
    assert_eq!(
        repaired(&tmp.uri("main.rc"), &src, "R-TRT-002"),
        src.replace(
            "S {}",
            "S {\n  const P: (api::Pair, S) = (api::Pair { a: 0, b: 0 }, S { v: 0 });\n}"
        )
    );
}

#[test]
fn replace_only_the_trait_name_in_an_impl_or_generic_bound() {
    check(
        "trait Step {}\nstruct X { v: u32 }\nimpl @ for X {}\nfn main() {}",
        "R-TRT-001",
        "STEP",
        "Step",
    );
    check(
        "trait Step<T> {}\nfn run<T: @<u32>>() {}\nfn main() {}",
        "R-TRT-001",
        "Stpe",
        "Step",
    );
}

#[test]
fn resolve_imported_traits_for_stubs_and_spelling() {
    let tmp = TempDir::new("traits", "ed2027");
    let lib = format!("{HEADER}pub trait Reset {{ fn reset(&mut self); }}\n");
    let (path, _) = tmp.write("traits.rc", &lib);
    let uri = tmp.uri("main.rc");
    for (alias, qualifier) in [("", ""), (" as api", "api::")] {
        let src = format!(
            "{HEADER}import \"traits.rc\"{alias}\nstruct S {{ v: u32 }}\nimpl {qualifier}Reset for S {{}}\nfn main() {{}}\n"
        );
        let fixed = repaired(&uri, &src, "R-TRT-002");
        assert_eq!(
            fixed,
            src.replace("S {}", "S {\n  fn reset(&mut self) { skip }\n}")
        );
        assert_eq!(
            repaired(&uri, &fixed.replace("Reset", "Rset"), "R-TRT-001"),
            fixed
        );
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), lib);
}

#[test]
fn edition_upgrades_for_vector_fixed_point_law_and_effects() {
    for body in [
        "v: simd<u32, 4>\nfn main() { rotl_lanes(v, 1) }\n",
        "a: q16\nb: q32\nfn main() {}\n",
        "law check() { skip }\nfn main() { cant check() }\n",
        "fn main() needs [Memory] fails [Bounds] { skip }\n",
    ] {
        for prefix in ["", "edition \"2026\"\n"] {
            let text = format!("{prefix}{body}");
            assert_eq!(repaired(URI, &text, "R-SYN-001"), format!("{HEADER}{body}"));
        }
    }
}

#[test]
fn law_alone_triggers_the_header_fix_before_main_is_written() {
    let mut client = started();
    let text = "law check() { skip }\n";
    let added = take_quickfix(&mut client, URI, text, "Add edition \"2027\" header");
    assert_eq!(added, format!("{HEADER}{text}"));
    assert_eq!(diag_codes(&mut client, URI, &added), ["R-WF-002"]);
    client.close();
}

#[test]
fn withhold_unrelated_or_invalid_repairs() {
    let mut client = started();
    for body in [
        "fn main() needs [Bounds] {}",
        "fn main() needs [Burn, burn] {}",
        "fn main() fails [DivZero, DivZer] {}",
        "fn main() needs [Burn] needs [Park] {}",
        "fn noop() {}\nproof check for noop() needs [Burn] {}\nfn main() {}",
        "trait Step {}\nstruct S { v: u32 }\nimpl Step for S { fn foo() {} }\nfn main() {}",
        "trait Step {}\nstruct S { v: u32 }\nimpl Different for S {}\nfn main() {}",
    ] {
        let text = format!("{HEADER}{body}\n");
        assert!(quickfix_edits(&mut client, URI, &text).is_empty(), "{text}");
    }
    client.close();
}

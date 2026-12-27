use super::renames::renamed;
use super::{URI, check_sites, occurrences};
use crate::json::{Json, object, string};
use crate::protocol::{Client, TempDir, at, field, invalid, put, rename};
use crate::queries::{assert_clean, range_between, started};

const FLOW: &str = r#"edition "2028"
region Emitter { a: u32; fn emit() { send ingress, a } }
region Mixer { v: u32; fn step() { recv ingress, v } }
channel ingress: Stream<u32, 1> from Emitter to Mixer
fn main() { cant Emitter::emit(); cant Mixer::step() }
"#;

fn check_region_rename(text: &str, qualifier: &str) {
    let mut client = started();
    assert_clean(&mut client, URI, text);
    check_sites(
        &mut client,
        text,
        "Emitter",
        "region Emitter",
        &occurrences(text, "Emitter"),
    );
    let offset = text.find(qualifier).unwrap();
    let output = renamed(&mut client, text, offset, "Producer");
    assert_eq!(output, text.replace("Emitter", "Producer"));
    client.did_change(URI, 2, &output);
    let diagnostics = client.published(URI, Some(2));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    check_sites(
        &mut client,
        &output,
        "Producer",
        "region Producer",
        &occurrences(&output, "Producer"),
    );
    client.close();
}

#[test]
fn region_rename_includes_proof_targets() {
    let text = FLOW.replace("fn main", "proof p for Emitter::emit() { skip }\nfn main");
    check_region_rename(&text, "Emitter::emit()");
}

#[test]
fn region_rename_includes_generic_proof_targets() {
    let text = FLOW
        .replace("fn emit() {", "fn emit<const N: u32>() { a += N;")
        .replace("Emitter::emit()", "Emitter::emit::<1>()")
        .replace(
            "fn main",
            "proof p for Emitter::emit<const N: u32>() { skip }\nfn main",
        );
    check_region_rename(&text, "Emitter::emit<");
}

#[test]
fn region_rename_includes_qualified_state_updates() {
    let text = FLOW.replace("send ingress", "Emitter::a += 1; send ingress");
    check_region_rename(&text, "Emitter::a");
}

fn check_shared_name(client: &mut Client, uri: &str, text: &str, name: &str) {
    let decl = text.find(&format!("region {name}")).unwrap() + "region ".len();
    let endpoint = text.find(&format!("from {name}")).unwrap() + "from ".len();
    let call = text.find(&format!("{name}::emit()")).unwrap();
    let location = |start| {
        object([
            ("uri", string(uri)),
            ("range", range_between(text, start, start + name.len())),
        ])
    };
    let def = client.result("textDocument/definition", at(uri, text, call));
    assert_eq!(def, location(decl));
    let member = text.find("emit()").unwrap();
    let usage = call + name.len() + 2;
    let def = client.result("textDocument/definition", at(uri, text, usage));
    assert_eq!(field(&def, "uri").str(), Some(uri));
    assert_eq!(
        field(&def, "range"),
        &range_between(text, member, member + 4)
    );
    let mut params = at(uri, text, decl);
    put(
        &mut params,
        "context",
        object([("includeDeclaration", Json::Bool(false))]),
    );
    let refs = client.result("textDocument/references", params);
    assert_eq!(refs.array().unwrap(), [location(endpoint), location(call)]);
    for offset in [decl, endpoint, call] {
        assert_eq!(
            client.result("textDocument/prepareRename", at(uri, text, offset)),
            Json::Null
        );
        invalid(&client.request("textDocument/rename", rename(uri, text, offset, "Producer")));
    }
}

#[test]
fn imported_calls_are_excluded_from_region_references_and_edits() {
    let dir = TempDir::new("spatial", "alias");
    let (_, lib) = dir.write("lib.rc", "edition \"2028\"\npub fn helper() {}\n");
    let text = FLOW
        .replace("Emitter", "Left")
        .replace("region Left", "import \"lib.rc\" as Left\nregion Left")
        .replace("cant Left::emit", "cant Left::helper(); cant Left::emit");
    let (_, uri) = dir.write("main.rc", &text);
    let mut client = started();
    assert_clean(&mut client, &uri, &text);
    let alias = text.find("Left::helper").unwrap();
    let def = client.result("textDocument/definition", at(&uri, &text, alias));
    assert_eq!(def, Json::Null);
    let helper = text.find("helper").unwrap();
    let def = client.result("textDocument/definition", at(&uri, &text, helper));
    assert_eq!(field(&def, "uri").str(), Some(lib.as_str()));
    check_shared_name(&mut client, &uri, &text, "Left");
    client.close();
}

#[test]
fn region_members_take_precedence_over_same_named_types() {
    for ty in ["struct Left { x: u32 }", "enum Left { A, B }"] {
        let text = FLOW
            .replace("Emitter", "Left")
            .replace("region Left", &format!("{ty}\nregion Left"));
        let mut client = started();
        assert_clean(&mut client, URI, &text);
        check_shared_name(&mut client, URI, &text, "Left");
        client.close();
    }
}

fn shared_flow(declaration: &str, local: &str) -> String {
    FLOW.replace("Emitter", "Left")
        .replace("region Left", &format!("{declaration}\nregion Left"))
        .replace(
            "cant Left::emit()",
            &format!("{local}\n    cant Left::emit()"),
        )
}

fn check_type_rename(client: &mut Client, text: &str, name: &str, expected: &str) {
    let output = renamed(client, text, text.find("Left").unwrap(), name);
    assert_eq!(output, expected);
    client.did_change(URI, 2, &output);
    let diagnostics = client.published(URI, Some(2));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn impl_method_qualifier_belongs_to_the_struct() {
    let declaration = "struct Left { x: u32 }\nimpl Left { fn bump(&mut self) { self.x += 1 } }";
    let local =
        "local s: Left = Left { x: 0 } { cant Left::bump(&mut s) } delocal s = Left { x: 1 }";
    let text = shared_flow(declaration, local);
    let mut client = started();
    assert_clean(&mut client, URI, &text);
    let call = text.find("Left::bump").unwrap();
    let decl = text.find("Left").unwrap();
    let def = client.result("textDocument/definition", at(URI, &text, call));
    assert_eq!(field(&def, "uri").str(), Some(URI));
    assert_eq!(field(&def, "range"), &range_between(&text, decl, decl + 4));
    check_shared_name(&mut client, URI, &text, "Left");
    let expected = shared_flow(
        &declaration.replace("Left", "Boxed"),
        &local.replace("Left", "Boxed"),
    );
    check_type_rename(&mut client, &text, "Boxed", &expected);
    client.close();
}

const ENUM: &str = "enum Left { emit, B }";
const VARIANTS: &str = "local e: Left = Left::emit { skip } delocal e = Left::emit";

fn check_variants(client: &mut Client, uri: &str, text: &str, target: &str, source: &str) {
    let decl = source.find("Left { emit").unwrap();
    let variant = source.find("emit, B").unwrap();
    let local = text.find(VARIANTS).unwrap();
    for offset in occurrences(VARIANTS, "Left::emit") {
        let site = local + offset;
        for (usage, definition) in [(site, decl), (site + "Left::".len(), variant)] {
            let def = client.result("textDocument/definition", at(uri, text, usage));
            assert_eq!(field(&def, "uri").str(), Some(target));
            assert_eq!(
                field(&def, "range"),
                &range_between(source, definition, definition + 4)
            );
        }
    }
}

#[test]
fn unaliased_enum_import_blocks_region_rename() {
    let dir = TempDir::new("spatial", "enum");
    let source = format!("edition \"2028\"\npub {ENUM}\n");
    let (_, lib) = dir.write("lib.rc", &source);
    let text = shared_flow("import \"lib.rc\"", VARIANTS);
    let (_, uri) = dir.write("main.rc", &text);
    let mut client = started();
    assert_clean(&mut client, &uri, &text);
    check_shared_name(&mut client, &uri, &text, "Left");
    check_variants(&mut client, &uri, &text, &lib, &source);
    client.close();
}

#[test]
fn enum_rename_includes_bare_variants_and_preserves_region_calls() {
    let text = shared_flow(ENUM, VARIANTS);
    let mut client = started();
    assert_clean(&mut client, URI, &text);
    check_variants(&mut client, URI, &text, URI, &text);
    check_shared_name(&mut client, URI, &text, "Left");
    let expected = shared_flow(
        &ENUM.replace("Left", "Kind"),
        &VARIANTS.replace("Left", "Kind"),
    );
    check_type_rename(&mut client, &text, "Kind", &expected);
    client.close();
}

fn generic_run() -> String {
    FLOW.replace(
        "fn main() { cant Emitter::emit(); cant Mixer::step() }",
        r#"fn run<T>(x: &mut T) { cant Emitter::emit() }
fn main() {
    local z: u32 = 0 { cant run::<u32>(&mut z); cant Mixer::step() } delocal z = 0
}"#,
    )
}

#[test]
fn region_members_take_precedence_over_type_parameters() {
    let text = generic_run().replace("Emitter", "T");
    let mut client = started();
    assert_clean(&mut client, URI, &text);
    check_shared_name(&mut client, URI, &text, "T");
    client.close();
}

#[test]
fn region_rename_rejects_type_parameter_names() {
    let text = generic_run();
    let mut client = started();
    assert_clean(&mut client, URI, &text);
    let decl = text.find("Emitter").unwrap();
    invalid(&client.request("textDocument/rename", rename(URI, &text, decl, "T")));
    client.close();
}

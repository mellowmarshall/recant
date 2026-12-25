#![doc = "Watched-file symlink/stdlib refresh and organize-imports safety tests."]

use crate::json::{Json, object, string};
use crate::protocol::{Client, TempDir, apply, doc, field, position, put};
use crate::queries::published_codes;
use crate::watched_files_sync::{send_watched, watched_event};
use std::fs;

const ORG_URI: &str = "file:///organize-safety/main.rc";

fn start_organize() -> Client {
    let mut c = Client::start();
    c.initialize();
    c.open(
        "file:///organize-safety/a.rc",
        "edition \"2027\"\nconst A = 1\n",
    );
    c.open(
        "file:///organize-safety/b.rc",
        "edition \"2027\"\nconst B = 2\n",
    );
    c.open(
        "file:///organize-safety/z.rc",
        "edition \"2027\"\nconst Z = 3\n",
    );
    c
}

fn organize(c: &mut Client, text: &str) -> Json {
    c.open(ORG_URI, text);
    let mut p = doc(ORG_URI);
    let range = object([("start", position(text, 0)), ("end", position(text, 0))]);
    put(&mut p, "range", range);
    let context = object([
        ("diagnostics", Json::Array(vec![])),
        ("only", Json::Array(vec![string("source.organizeImports")])),
    ]);
    put(&mut p, "context", context);
    let response = c.request("textDocument/codeAction", p);
    assert!(response.get("error").is_none(), "{response:?}");
    field(&response, "result").clone()
}

fn alive(c: &mut Client) {
    let response = c.request("textDocument/documentSymbol", doc(ORG_URI));
    assert!(response.get("result").is_some(), "{response:?}");
}

fn organized(c: &mut Client, text: &str) -> String {
    let got = organize(c, text);
    let action = got
        .array()
        .unwrap()
        .iter()
        .find(|a| field(a, "title").str() == Some("Organize imports"))
        .unwrap_or_else(|| panic!("{got:?}"));
    let next = apply(
        text,
        field(field(field(action, "edit"), "changes"), ORG_URI),
    );
    c.open(ORG_URI, &next);
    c.result("textDocument/documentSymbol", doc(ORG_URI));
    assert_eq!(
        c.diagnostics.get(ORG_URI),
        Some(&Json::Array(vec![])),
        "{next:?} {:?}",
        c.diagnostics
    );
    assert!(organize(c, &next).array().unwrap().is_empty(), "{next:?}");
    next
}

#[cfg(unix)]
#[test]
fn symlinked_directory_create_and_delete_preserve_canonical_keys() {
    use crate::watched_files_sync::pull_diag;

    let dir = TempDir::new("watched", "symlink");
    let real = dir.path().join("real");
    let link = dir.path().join("link");
    fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();

    let main_src = "edition \"2027\"\nimport \"sub/lib.rc\" as lib\nx: u32\nfn main() {\n  cant lib::bump(&mut x)\n}\n";
    fs::write(real.join("main.rc"), main_src).unwrap();
    let main_uri = crate::protocol::file_uri(&link.join("main.rc"));
    let lib_link_uri = crate::protocol::file_uri(&link.join("sub/lib.rc"));

    let mut client = Client::start();
    client.initialize();
    client.open(&main_uri, main_src);
    assert!(
        published_codes(&pull_diag(&mut client, &main_uri))
            .iter()
            .any(|c| c == "R-WF-025")
    );

    let (lib_real_path, _) = dir.write(
        "real/sub/lib.rc",
        "edition \"2027\"\nfn bump(v: &mut u32) {\n  v += 7\n}\n",
    );
    send_watched(&mut client, vec![watched_event(&lib_link_uri, 1)]);
    assert!(
        pull_diag(&mut client, &main_uri).is_empty(),
        "symlinked missing-then-created import must match canonical key"
    );

    fs::remove_file(&lib_real_path).unwrap();
    send_watched(&mut client, vec![watched_event(&lib_link_uri, 3)]);
    let deleted = pull_diag(&mut client, &main_uri);
    assert!(
        published_codes(&deleted).iter().any(|c| c == "R-WF-025"),
        "symlinked deleted import must report R-WF-025: {deleted:?}"
    );
    client.did_close(&main_uri);

    let dotdot = TempDir::new("watched", "symlink-dotdot");
    let sub = dotdot.path().join("real/sub");
    fs::create_dir_all(&sub).unwrap();
    let link_sub = dotdot.path().join("link");
    std::os::unix::fs::symlink(&sub, &link_sub).unwrap();
    let dd_main = "edition \"2027\"\nimport \"link/../lib.rc\" as lib\nx: u32\nfn main() {\n  cant lib::bump(&mut x)\n}\n";
    let (_, dd_main_uri) = dotdot.write("main.rc", dd_main);
    client.open(&dd_main_uri, dd_main);
    assert!(
        published_codes(&pull_diag(&mut client, &dd_main_uri))
            .iter()
            .any(|c| c == "R-WF-025")
    );
    let (_, dd_lib_uri) = dotdot.write(
        "real/lib.rc",
        "edition \"2027\"\nfn bump(v: &mut u32) {\n  v += 5\n}\n",
    );
    send_watched(&mut client, vec![watched_event(&dd_lib_uri, 1)]);
    assert!(
        pull_diag(&mut client, &dd_main_uri).is_empty(),
        "link/../lib.rc must resolve link before collapsing `..`"
    );
    client.did_close(&dd_main_uri);

    let leaf_sym = TempDir::new("watched", "symlink-leaf");
    let (target_path, _) = leaf_sym.write(
        "target/real.rc",
        "edition \"2027\"\nfn bump(v: &mut u32) {\n  v += 9\n}\n",
    );
    let sym_lib = leaf_sym.path().join("lib.rc");
    std::os::unix::fs::symlink(&target_path, &sym_lib).unwrap();
    let sym_main = "edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\nfn main() {\n  cant lib::bump(&mut x)\n}\n";
    let (_, sym_main_uri) = leaf_sym.write("main.rc", sym_main);
    client.open(&sym_main_uri, sym_main);
    assert!(pull_diag(&mut client, &sym_main_uri).is_empty());
    fs::remove_file(&sym_lib).unwrap();
    send_watched(
        &mut client,
        vec![watched_event(&crate::protocol::file_uri(&sym_lib), 3)],
    );
    let sym_deleted = pull_diag(&mut client, &sym_main_uri);
    assert!(
        published_codes(&sym_deleted)
            .iter()
            .any(|c| c == "R-WF-025"),
        "deleting a symlinked lib.rc must refresh and report R-WF-025: {sym_deleted:?}"
    );
    client.did_close(&sym_main_uri);

    let manifest_sym = TempDir::new("watched", "symlink-manifest");
    let _ = manifest_sym.write(
        "pkg/util.rc",
        "edition \"2027\"\nconst fn k() -> u32 { 6 }\n",
    );
    let (cfg_path, _) = manifest_sym.write(
        "config/settings.toml",
        "[package]\nname = 'app'\nversion = '1'\n[dependencies]\npkg = '../pkg'\n",
    );
    let m_main =
        "edition \"2027\"\nimport \"pkg/util.rc\" as u\nx: u32\nfn main() {\n  x += u::k()\n}\n";
    let (_, m_main_uri) = manifest_sym.write("app/src/main.rc", m_main);
    client.open(&m_main_uri, m_main);
    assert!(!pull_diag(&mut client, &m_main_uri).is_empty());
    let sym_toml = manifest_sym.path().join("app/recant.toml");
    std::os::unix::fs::symlink(&cfg_path, &sym_toml).unwrap();
    send_watched(
        &mut client,
        vec![watched_event(&crate::protocol::file_uri(&sym_toml), 1)],
    );
    assert!(
        pull_diag(&mut client, &m_main_uri).is_empty(),
        "creating symlinked app/recant.toml -> config/settings.toml must refresh app/src/main.rc"
    );
    client.close();
}

#[test]
fn stdlib_missing_module_create_modify_and_delete_refresh_open_document() {
    let dir = TempDir::new("watched", "stdlib");
    let std_dir = dir.path().join("custom_std");
    fs::create_dir_all(&std_dir).unwrap();
    let main_src = "edition \"2027\"\nimport \"std/leaf.rc\" as leaf\nx: u32\nfn main() {\n  cant leaf::bump(&mut x)\n}\n";
    let (_, main_uri) = dir.write("main.rc", main_src);

    let mut client = Client::start_with_env(&[("RECANT_STDLIB", &std_dir)]);
    let _ = client.drain_until_response("initialize", object([]));
    client.open(&main_uri, main_src);
    let (init_notices, init_diag) =
        client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert_eq!(init_notices.len(), 1);
    let init_items = field(field(&init_diag, "result"), "items")
        .array()
        .unwrap()
        .to_vec();
    assert!(
        published_codes(&init_items).iter().any(|c| c == "R-WF-025"),
        "missing std/leaf.rc should report R-WF-025: {init_items:?}"
    );

    let (leaf_path, leaf_uri) = dir.write(
        "custom_std/leaf.rc",
        "edition \"2027\"\nfn bump(v: &mut u32) {\n  v += 3\n}\n",
    );
    send_watched(&mut client, vec![watched_event(&leaf_uri, 1)]);
    let (create_notices, create_diag) =
        client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert_eq!(
        create_notices.len(),
        1,
        "creating std/leaf.rc must publish one diagnostic notice: {create_notices:?}"
    );
    assert_eq!(
        field(field(&create_notices[0], "params"), "uri").str(),
        Some(main_uri.as_str())
    );
    assert!(
        field(field(&create_notices[0], "params"), "diagnostics")
            .array()
            .unwrap()
            .is_empty()
    );
    assert!(
        field(field(&create_diag, "result"), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    let _ = dir.write(
        "custom_std/leaf.rc",
        "edition \"2027\"\nfn wrong(v: &mut u32) {\n  v += 3\n}\n",
    );
    send_watched(&mut client, vec![watched_event(&leaf_uri, 2)]);
    let (mod_notices, mod_diag) =
        client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert_eq!(mod_notices.len(), 1);
    assert!(
        !field(field(&mod_diag, "result"), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    fs::remove_file(&leaf_path).unwrap();
    send_watched(&mut client, vec![watched_event(&leaf_uri, 3)]);
    let (del_notices, del_diag) =
        client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert_eq!(del_notices.len(), 1);
    let del_items = field(field(&del_diag, "result"), "items")
        .array()
        .unwrap()
        .to_vec();
    assert!(
        published_codes(&del_items).iter().any(|c| c == "R-WF-025"),
        "deleting std/leaf.rc should restore R-WF-025: {del_items:?}"
    );
    client.close();
}

#[cfg(unix)]
#[test]
fn symlink_created_to_open_buffer_refreshes_importer_using_open_text() {
    let dir = TempDir::new("watched", "symlink-open");
    let real_disk_bad = "edition \"2027\"\nfn wrong(v: &mut u32) {\n  v += 1\n}\n";
    let real_open_ok = "edition \"2027\"\nfn bump(v: &mut u32) {\n  v += 4\n}\n";
    let main_src = "edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\nfn main() {\n  cant lib::bump(&mut x)\n}\n";
    let direct_src = "edition \"2027\"\nimport \"real.rc\" as r\ny: u32\nfn main() {\n  cant r::bump(&mut y)\n}\n";

    let (real_path, real_uri) = dir.write("real.rc", real_disk_bad);
    let (_, main_uri) = dir.write("main.rc", main_src);
    let (_, direct_uri) = dir.write("direct.rc", direct_src);

    let mut client = Client::start();
    let _ = client.drain_until_response("initialize", object([]));
    client.open(&real_uri, real_open_ok);
    client.open(&main_uri, main_src);
    client.open(&direct_uri, direct_src);
    let (init_notices, init_main) =
        client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert_eq!(init_notices.len(), 3);
    let init_items = field(field(&init_main, "result"), "items")
        .array()
        .unwrap()
        .to_vec();
    assert!(
        published_codes(&init_items).iter().any(|c| c == "R-WF-025"),
        "missing lib.rc should report R-WF-025: {init_items:?}"
    );

    let sym_lib = dir.path().join("lib.rc");
    let lib_uri = crate::protocol::file_uri(&sym_lib);
    std::os::unix::fs::symlink(&real_path, &sym_lib).unwrap();
    send_watched(&mut client, vec![watched_event(&lib_uri, 1)]);
    let (create_notices, create_diag) =
        client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert_eq!(
        create_notices.len(),
        1,
        "creating lib.rc -> open real.rc must notify only main.rc: {create_notices:?}"
    );
    assert_eq!(
        field(field(&create_notices[0], "params"), "uri").str(),
        Some(main_uri.as_str())
    );
    assert!(
        field(field(&create_notices[0], "params"), "diagnostics")
            .array()
            .unwrap()
            .is_empty(),
        "main.rc must resolve lib.rc through open real.rc buffer"
    );
    assert!(
        field(field(&create_diag, "result"), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    send_watched(&mut client, vec![watched_event(&lib_uri, 2)]);
    let (change_notices, change_diag) =
        client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert!(
        change_notices.is_empty(),
        "disk change via symlink to open buffer must not emit notifications: {change_notices:?}"
    );
    assert!(
        field(field(&change_diag, "result"), "items")
            .array()
            .unwrap()
            .is_empty()
    );

    fs::remove_file(&sym_lib).unwrap();
    send_watched(&mut client, vec![watched_event(&lib_uri, 3)]);
    let (del_notices, del_diag) =
        client.drain_until_response("textDocument/diagnostic", doc(&main_uri));
    assert_eq!(
        del_notices.len(),
        1,
        "deleting lib.rc symlink must notify only main.rc: {del_notices:?}"
    );
    assert_eq!(
        field(field(&del_notices[0], "params"), "uri").str(),
        Some(main_uri.as_str())
    );
    let del_items = field(field(&del_diag, "result"), "items")
        .array()
        .unwrap()
        .to_vec();
    assert!(
        published_codes(&del_items).iter().any(|c| c == "R-WF-025"),
        "deleting lib.rc symlink must restore R-WF-025: {del_items:?}"
    );
    client.close();
}

#[test]
fn incomplete_or_malformed_imports_never_crash_the_server() {
    let mut c = start_organize();
    for text in [
        "edition \"2027\"\nimport \"b.rc\"\nimport \"a.rc\" as",
        "edition \"2027\"\nimport \"b.rc\"\nimport \"a.rc\" as ",
        "edition \"2027\"\nimport \"b.rc\"\nimport \"a.rc\" as ;",
        "edition \"2027\"\nimport \"b.rc\"\nimport \"a.rc\" as fn main() {}\n",
        "edition \"2027\"\nimport \"b.rc\"\nimport \"",
        "edition \"2027\"\nimport \"b.rc\"\nimport \"a.rc\" as\n",
        "import \"b.rc\"\nimport \"a.rc\" as",
    ] {
        let got = organize(&mut c, text);
        assert!(
            !got.encode().contains("Organize imports"),
            "{text:?} {got:?}"
        );
        alive(&mut c);
    }
    c.close();
}

#[test]
fn equivalent_imports_collapse_and_distinct_aliases_survive() {
    let mut c = start_organize();
    let cases = [
        (
            "edition \"2027\"\nimport \"b.rc\";\nimport \"a.rc\"\nimport \"a.rc\";\nfn main() {}\n",
            "edition \"2027\"\nimport \"a.rc\"\nimport \"b.rc\";\nfn main() {}\n",
        ),
        (
            "edition \"2027\"\nimport  \"a.rc\"  as  a;\nimport \"a.rc\" as a\nfn main() {}\n",
            "edition \"2027\"\nimport  \"a.rc\"  as  a;\nfn main() {}\n",
        ),
        (
            "edition \"2027\"\nimport \"a.rc\" as z;\nimport \"a.rc\" as a;\nimport \"a.rc\";\nfn main() {}\n",
            "edition \"2027\"\nimport \"a.rc\";\nimport \"a.rc\" as a;\nimport \"a.rc\" as z;\nfn main() {}\n",
        ),
        (
            "edition \"2027\"\nimport \"z.rc\" as z;\nimport \"std/bits.rc\" as bits\nimport \"a.rc\" as a;\nimport \"std/bits.rc\" as bits;\nfn main() {}\n",
            "edition \"2027\"\nimport \"std/bits.rc\" as bits\nimport \"a.rc\" as a;\nimport \"z.rc\" as z;\nfn main() {}\n",
        ),
    ];
    for (text, expected) in cases {
        assert_eq!(organized(&mut c, text), expected);
    }
    c.close();
}

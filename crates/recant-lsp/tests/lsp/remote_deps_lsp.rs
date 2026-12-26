#![doc = "LSP remote dependency offline resolution, `recant.lock` watch refresh, and relative-import rename collision guarding."]

use crate::protocol::{Client, TempDir, field};
use crate::queries::published_codes;
use crate::rename_files_will::{edit_new_texts, move_item, rename_params};
use crate::watched_files_sync::{pull_diag, send_watched, watched_event};
use recant_syntax::manifest::Manifest;
use recant_syntax::pkg::{LockMode, default_cache_dir, file_sha256, resolve_all};
use recant_syntax::pkg_lock::LOCK_FILE;
use std::fs;

fn file_url(path: &std::path::Path) -> String {
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    format!("file://{}", abs.display())
}

#[test]
fn lsp_guards_remote_dep_prefix_on_rename_and_watches_recant_lock_offline() {
    let upstream = TempDir::new("remote-deps", "up");
    let (up_file, _) = upstream.write("mod.rc", "edition \"2027\"\nconst VAL: u32 = 7\n");
    let sha = file_sha256(&up_file).unwrap();

    let proj = TempDir::new("remote-deps", "proj");
    proj.write(
        "recant.toml",
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\
             [dependencies]\nrmod = {{ url = \"{}\", sha256 = \"{sha}\" }}\n",
            file_url(&up_file),
        ),
    );
    let (_, helper_uri) = proj.write("src/helper.rc", "edition \"2027\"\nconst H: u32 = 1\n");
    let main_src = "edition \"2027\"\nimport \"rmod/mod.rc\" as r\nimport \"helper.rc\" as h\n\
                    x: u32\nfn main() { x += r::VAL + h::H }\n";
    let (_, main_uri) = proj.write("src/main.rc", main_src);

    let manifest = Manifest::discover(proj.path()).unwrap().unwrap();
    resolve_all(
        &manifest,
        &default_cache_dir(manifest.root()),
        LockMode::Ensure,
    )
    .expect("lock and cache remote dep");
    fs::remove_file(&up_file).unwrap();

    let mut client = Client::start();
    client.initialize();
    let moved_helper_uri = proj.uri("src/rmod/helper.rc");
    let moved_main_uri = proj.uri("src/nested/main.rc");

    client.open(&main_uri, main_src);
    let open_diags = pull_diag(&mut client, &main_uri);
    assert!(
        published_codes(&open_diags).is_empty(),
        "cached remote dep should load cleanly offline: {open_diags:?}"
    );

    let resp = client.request(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(&helper_uri, &moved_helper_uri)]),
    );
    assert!(resp.get("error").is_none(), "{resp:?}");
    let edits = edit_new_texts(field(&resp, "result"), &main_uri);
    assert_eq!(
        edits,
        vec!["\"./rmod/helper.rc\"".to_string()],
        "relative path colliding with remote dep must be prefixed with ./"
    );

    let move_imp = client.request(
        "workspace/willRenameFiles",
        rename_params(vec![move_item(&main_uri, &moved_main_uri)]),
    );
    assert!(move_imp.get("error").is_none(), "{move_imp:?}");
    let imp_edits = edit_new_texts(field(&move_imp, "result"), &main_uri);
    assert_eq!(
        imp_edits,
        vec!["\"../helper.rc\"".to_string()],
        "moving importer must preserve remote dep import and only rewrite relative import"
    );

    let lock_path = proj.path().join(LOCK_FILE);
    let lock_uri = proj.uri(LOCK_FILE);
    fs::remove_file(&lock_path).unwrap();
    send_watched(&mut client, vec![watched_event(&lock_uri, 3)]);
    let after_del = pull_diag(&mut client, &main_uri);
    let codes = published_codes(&after_del);
    assert!(
        !codes.is_empty(),
        "deleting watched recant.lock should trigger diagnostic refresh: {after_del:?}"
    );
    assert!(
        !lock_path.exists(),
        "offline LSP diagnostics must not recreate deleted recant.lock"
    );
    client.close();
}

#[test]
fn lsp_never_fetches_or_writes_recant_lock_when_upstream_is_reachable() {
    let upstream = TempDir::new("remote-deps-offline", "up");
    let (up_file, _) = upstream.write("mod.rc", "edition \"2027\"\nconst VAL: u32 = 9\n");
    let sha = file_sha256(&up_file).unwrap();

    let proj = TempDir::new("remote-deps-offline", "proj");
    proj.write(
        "recant.toml",
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\
             [dependencies]\nrmod = {{ url = \"{}\", sha256 = \"{sha}\" }}\n",
            file_url(&up_file),
        ),
    );
    let main_src =
        "edition \"2027\"\nimport \"rmod/mod.rc\" as r\nx: u32\nfn main() { x += r::VAL }\n";
    let (_, main_uri) = proj.write("src/main.rc", main_src);

    let lock_path = proj.path().join(LOCK_FILE);
    let cache_dir = default_cache_dir(proj.path());
    assert!(!lock_path.exists());
    assert!(!cache_dir.exists());

    let mut client = Client::start();
    client.initialize();
    client.open(&main_uri, main_src);
    let diags = pull_diag(&mut client, &main_uri);
    assert!(
        !published_codes(&diags).is_empty(),
        "uncached remote dep must emit diagnostic offline even when upstream is reachable: {diags:?}"
    );
    assert!(
        !lock_path.exists(),
        "LSP diagnostics must not write recant.lock when upstream is reachable"
    );
    assert!(
        !cache_dir.exists(),
        "LSP diagnostics must not populate .recant/cache when upstream is reachable"
    );
    client.close();
}

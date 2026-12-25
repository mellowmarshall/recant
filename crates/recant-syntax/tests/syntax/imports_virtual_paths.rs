//! Import key normalization, virtual directory paths, overlay readers, and package/stdlib markers.

use crate::check_harness::{TempDir, parse_temp};
use recant_ast::diag::Code;
use recant_syntax::contracts::{ParseFileOptions, parse_file_configured};
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn import_keys_preserve_untraversable_hops_and_virtual_dir_markers() {
    let dir = TempDir::new("import_key_collisions");
    let lib_path = dir.write("vendor/lib.rc", "edition \"2027\"\nconst STEP: u32 = 1\n");
    let lib_canon = std::fs::canonicalize(&lib_path).expect("canonicalize lib");
    dir.write("regular.txt", "not a dir\n");
    dir.write(
        "recant.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\npkg = \"vendor\"\n",
    );
    std::fs::create_dir_all(dir.path.join("src")).expect("create src");
    std::fs::create_dir_all(dir.path.join("sub")).expect("create sub");

    let bad_spellings = [
        "./missing/../../vendor/lib.rc",
        "../vendor/lib.rc/.",
        "../vendor/lib.rc/",
        "../vendor/lib.rc/../lib.rc",
        "../regular.txt/../vendor/lib.rc",
    ];
    for bad in bad_spellings {
        let valid_first = dir.write(
            "src/valid_first.rc",
            &format!(
                "edition \"2027\"\nimport \"../vendor/lib.rc\" as B\nimport \"{bad}\" as A\nx: u32\nfn main() {{ x += A::STEP + B::STEP }}\n"
            ),
        );
        let ds = parse_temp(&valid_first)
            .err()
            .unwrap_or_else(|| panic!("valid-first must reject {bad}"));
        assert!(
            ds.iter().any(|d| d.code == Code::Import),
            "valid-first {bad}: {ds:?}"
        );

        let invalid_first = dir.write(
            "src/invalid_first.rc",
            &format!(
                "edition \"2027\"\nimport \"{bad}\" as A\nimport \"../vendor/lib.rc\" as B\nx: u32\nfn main() {{ x += B::STEP }}\n"
            ),
        );
        let read_fs = |p: &std::path::Path| std::fs::read_to_string(p);
        let opts = ParseFileOptions {
            read: &read_fs,
            has_virtual: None,
            manifest: None,
            known_manifests: &[],
            capture_layout: false,
            capture_doc: false,
            library_stub: None,
            keep_orig_err: false,
        };
        let src = std::fs::read_to_string(&invalid_first).expect("read invalid_first");
        let err = parse_file_configured(&invalid_first, &src, &opts)
            .err()
            .unwrap_or_else(|| panic!("invalid-first must reject {bad}"));
        let import_errs: Vec<_> = err
            .diagnostics
            .iter()
            .filter(|d| d.code == Code::Import)
            .collect();
        assert_eq!(
            import_errs.len(),
            1,
            "invalid-first {bad} must not poison valid import: {:?}",
            err.diagnostics
        );
        assert!(
            !err.imports.read_errors().contains_key(&lib_canon),
            "read_errors must not contain valid lib for {bad}: {:?}",
            err.imports.read_errors()
        );
        assert!(
            err.imports.by_key().contains_key(&lib_canon),
            "valid lib must load cleanly alongside {bad}"
        );
        assert!(
            err.imports.read(&dir.path.join("src").join(bad)).is_err(),
            "ImportSnapshot::read must reject {bad}"
        );
    }

    let absent_opens = AtomicUsize::new(0);
    let counting_read = |p: &std::path::Path| {
        if p.file_name().and_then(|n| n.to_str()) == Some("absent.rc") {
            absent_opens.fetch_add(1, Ordering::Relaxed);
        }
        std::fs::read_to_string(p)
    };
    let absent_src = "edition \"2027\"\nimport \"../vendor/absent.rc\" as A\nimport \"../sub/../vendor/absent.rc\" as B\nx: u32\nfn main() { x += 1 }\n";
    let absent_file = dir.write("src/absent_user.rc", absent_src);
    let opts = ParseFileOptions {
        read: &counting_read,
        has_virtual: None,
        manifest: None,
        known_manifests: &[],
        capture_layout: false,
        capture_doc: false,
        library_stub: None,
        keep_orig_err: false,
    };
    let err = parse_file_configured(&absent_file, absent_src, &opts)
        .err()
        .expect("missing import must fail");
    assert_eq!(
        absent_opens.load(Ordering::Relaxed),
        1,
        "repeated traversable missing import must open once"
    );
    assert!(
        err.imports
            .read_errors()
            .contains_key(&dir.path.canonicalize().unwrap().join("vendor/absent.rc")),
        "missing import key: {:?}",
        err.imports.read_errors()
    );

    let virtual_path = dir.path.join("dir/new/virtual.rc");
    let read_fs = |p: &std::path::Path| std::fs::read_to_string(p);
    let virt_opts = ParseFileOptions {
        read: &read_fs,
        has_virtual: None,
        manifest: None,
        known_manifests: &[],
        capture_layout: false,
        capture_doc: false,
        library_stub: None,
        keep_orig_err: false,
    };
    let virt_ok_src = "edition \"2027\"\nimport \"../../vendor/lib.rc\" as L\nx: u32\nfn main() { x += L::STEP }\n";
    parse_file_configured(&virtual_path, virt_ok_src, &virt_opts)
        .map_err(|e| e.diagnostics)
        .expect("valid relative import from absent virtual directory must pass");
    for bad in [
        "../../missing/../vendor/lib.rc",
        "../../regular.txt/../vendor/lib.rc",
        "../../vendor/lib.rc/.",
        "../../vendor/lib.rc/",
    ] {
        let valid_first = format!(
            "edition \"2027\"\nimport \"../../vendor/lib.rc\" as B\nimport \"{bad}\" as A\nx: u32\nfn main() {{ x += A::STEP + B::STEP }}\n"
        );
        let err = parse_file_configured(&virtual_path, &valid_first, &virt_opts)
            .err()
            .unwrap_or_else(|| panic!("absent virtual dir valid-first must reject {bad}"));
        assert!(
            err.diagnostics.iter().any(|d| d.code == Code::Import),
            "absent virtual dir valid-first {bad}: {:?}",
            err.diagnostics
        );

        let invalid_first = format!(
            "edition \"2027\"\nimport \"{bad}\" as A\nimport \"../../vendor/lib.rc\" as B\nx: u32\nfn main() {{ x += B::STEP }}\n"
        );
        let err = parse_file_configured(&virtual_path, &invalid_first, &virt_opts)
            .err()
            .unwrap_or_else(|| panic!("absent virtual dir invalid-first must reject {bad}"));
        let import_errs: Vec<_> = err
            .diagnostics
            .iter()
            .filter(|d| d.code == Code::Import)
            .collect();
        assert_eq!(
            import_errs.len(),
            1,
            "absent virtual dir invalid-first {bad} must not poison valid import: {:?}",
            err.diagnostics
        );
        assert!(
            err.imports.by_key().contains_key(&lib_canon),
            "absent virtual dir invalid-first {bad} must still load valid lib"
        );
        assert!(
            !err.imports.read_errors().contains_key(&lib_canon),
            "absent virtual dir invalid-first {bad} must not poison read_errors"
        );
    }
    let self_cycle_src =
        "edition \"2027\"\nimport \"../new/virtual.rc\" as S\nx: u32\nfn main() { x += 1 }\n";
    let cycle_err = parse_file_configured(&virtual_path, self_cycle_src, &virt_opts)
        .err()
        .expect("self-cycle in absent virtual dir must fail");
    assert!(
        cycle_err
            .diagnostics
            .iter()
            .any(|d| d.code == Code::Import && d.message.contains("import cycle")),
        "self-cycle diagnostics: {:?}",
        cycle_err.diagnostics
    );

    let overlay_reads = AtomicUsize::new(0);
    let open_rel = dir.path.join("./vendor/open.rc");
    let open_abs = dir.path.join("vendor/open.rc");
    let overlay_reader = |p: &std::path::Path| {
        overlay_reads.fetch_add(1, Ordering::Relaxed);
        if p == open_rel || p == open_abs {
            Ok("edition \"2027\"\nconst STEP: u32 = 4\n".to_owned())
        } else {
            std::fs::read_to_string(p)
        }
    };
    let overlay_caller = dir.path.join("overlay_caller.rc");
    for (has_main, stub, keep_orig) in [
        (true, None, false),
        (false, Some("\nfn main() {}\n"), false),
    ] {
        for bad_rel in ["./vendor/open.rc/.", "./vendor/open.rc/", ".", ".."] {
            let src = if has_main {
                format!(
                    "edition \"2027\"\nimport \"{bad_rel}\" as M\nx: u32\nfn main() {{ x += M::STEP }}\n"
                )
            } else {
                format!("edition \"2027\"\nimport \"{bad_rel}\" as M\nconst GOT: u32 = M::STEP\n")
            };
            let opts = ParseFileOptions {
                read: &overlay_reader,
                has_virtual: None,
                manifest: None,
                known_manifests: &[],
                capture_layout: false,
                capture_doc: false,
                library_stub: stub,
                keep_orig_err: keep_orig,
            };
            let err = parse_file_configured(&overlay_caller, &src, &opts)
                .err()
                .unwrap_or_else(|| panic!("overlay reader must reject {bad_rel}"));
            assert!(
                err.diagnostics.iter().any(|d| d.code == Code::Import),
                "overlay {bad_rel}: {:?}",
                err.diagnostics
            );
            assert!(
                err.imports.by_path().is_empty() && err.imports.by_key().is_empty(),
                "overlay {bad_rel} must not populate snapshot"
            );
        }
    }
    assert_eq!(
        overlay_reads.load(Ordering::Relaxed),
        0,
        "directory-marked relative imports must fail before calling overlay reader"
    );
}

#[test]
fn import_keys_preserve_package_and_stdlib_dir_markers() {
    let dir = TempDir::new("import_pkg_std_markers");
    let lib_path = dir.write("vendor/lib.rc", "edition \"2027\"\nconst STEP: u32 = 1\n");
    let lib_canon = std::fs::canonicalize(&lib_path).expect("canonicalize lib");
    dir.write(
        "recant.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\npkg = \"vendor\"\n",
    );
    std::fs::create_dir_all(dir.path.join("src")).expect("create src");

    dir.write(
        "spec/lang/examples/scoped/mod.rc",
        "edition \"2027\"\nconst STEP: u32 = 3\n",
    );
    let virt_pkg_file = dir.path.canonicalize().unwrap().join("vendor/unsaved.rc");
    let has_virt = |p: &std::path::Path| p == virt_pkg_file;
    let read_virt = |p: &std::path::Path| {
        if p == virt_pkg_file {
            Ok("edition \"2027\"\nconst STEP: u32 = 5\n".to_owned())
        } else {
            std::fs::read_to_string(p)
        }
    };
    let pkg_opts = ParseFileOptions {
        read: &read_virt,
        has_virtual: Some(&has_virt),
        manifest: None,
        known_manifests: &[],
        capture_layout: false,
        capture_doc: false,
        library_stub: None,
        keep_orig_err: false,
    };
    let pkg_caller = dir.path.join("src/pkg_caller.rc");
    let std_root = recant_syntax::stdlib_roots(&pkg_caller)
        .into_iter()
        .find(|p| p.is_dir())
        .expect("active stdlib root");
    fn find_nested_rc(
        root: &std::path::Path,
        cur: &std::path::Path,
    ) -> Option<(String, std::path::PathBuf)> {
        let mut entries: Vec<_> = std::fs::read_dir(cur)
            .ok()?
            .filter_map(Result::ok)
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let p = entry.path();
            if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("rc") {
                let rel = p
                    .strip_prefix(root)
                    .ok()?
                    .to_string_lossy()
                    .replace('\\', "/");
                return Some((rel, p));
            }
            if p.is_dir()
                && let Some(found) = find_nested_rc(root, &p)
            {
                return Some(found);
            }
        }
        None
    }
    let std_file = ["mod.rc", "bits.rc"]
        .into_iter()
        .map(|name| (name.to_owned(), std_root.join(name)))
        .find(|(_, p)| p.is_file())
        .or_else(|| find_nested_rc(&std_root, &std_root))
        .expect("at least one .rc file in active stdlib root");
    let std_name = format!("std/{}", std_file.0);
    let std_bad_dot = format!("{std_name}/.");
    let std_bad_slash = format!("{std_name}/");
    let std_canon = std::fs::canonicalize(&std_file.1).expect("canonicalize active stdlib mod");
    let pkg_ok =
        "edition \"2027\"\nimport \"pkg/unsaved.rc\" as P\nx: u32\nfn main() { x += P::STEP }\n";
    parse_file_configured(&pkg_caller, pkg_ok, &pkg_opts)
        .map_err(|e| e.diagnostics)
        .expect("valid virtual package import must pass");
    for (good_named, good_key, bad_named) in [
        ("pkg/unsaved.rc", &virt_pkg_file, "pkg/unsaved.rc/."),
        ("pkg/unsaved.rc", &virt_pkg_file, "pkg/unsaved.rc/"),
        ("pkg/lib.rc", &lib_canon, "pkg/lib.rc/."),
        ("pkg/lib.rc", &lib_canon, "pkg/lib.rc/"),
        (std_name.as_str(), &std_canon, std_bad_dot.as_str()),
        (std_name.as_str(), &std_canon, std_bad_slash.as_str()),
    ] {
        let valid_first = format!(
            "edition \"2027\"\nimport \"{good_named}\" as B\nimport \"{bad_named}\" as A\nx: u32\nfn main() {{ x += 1 }}\n"
        );
        let err = parse_file_configured(&pkg_caller, &valid_first, &pkg_opts)
            .err()
            .unwrap_or_else(|| panic!("named valid-first must reject {bad_named}"));
        assert!(
            err.diagnostics.iter().any(|d| d.code == Code::Import),
            "named valid-first {bad_named}: {:?}",
            err.diagnostics
        );

        let invalid_first = format!(
            "edition \"2027\"\nimport \"{bad_named}\" as A\nimport \"{good_named}\" as B\nx: u32\nfn main() {{ x += 1 }}\n"
        );
        let err = parse_file_configured(&pkg_caller, &invalid_first, &pkg_opts)
            .err()
            .unwrap_or_else(|| panic!("named invalid-first must reject {bad_named}"));
        let import_errs: Vec<_> = err
            .diagnostics
            .iter()
            .filter(|d| d.code == Code::Import)
            .collect();
        assert_eq!(
            import_errs.len(),
            1,
            "named invalid-first {bad_named} must not poison {good_named}: {:?}",
            err.diagnostics
        );
        assert!(
            err.imports.by_key().contains_key(good_key),
            "named invalid-first {bad_named} must still load {good_named}"
        );
    }
}

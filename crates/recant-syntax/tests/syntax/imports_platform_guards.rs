//! Unix symlink, permission, ELOOP, and invalid UTF-8 import snapshot guards.

#[test]
fn import_keys_handle_unix_symlinks_permissions_and_eloop() {
    #[cfg(unix)]
    {
        use crate::check_harness::TempDir;
        use recant_ast::diag::Code;
        use recant_syntax::contracts::{ParseFileOptions, parse_file_configured};

        let dir = TempDir::new("import_unix_guards");
        let lib_path = dir.write("vendor/lib.rc", "edition \"2027\"\nconst STEP: u32 = 1\n");
        let lib_canon = std::fs::canonicalize(&lib_path).expect("canonicalize lib");
        dir.write(
            "recant.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\npkg = \"vendor\"\n",
        );
        std::fs::create_dir_all(dir.path.join("src")).expect("create src");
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

        dir.write(
            "real/vendor/lib.rc",
            "edition \"2027\"\nconst STEP: u32 = 9\n",
        );
        std::os::unix::fs::symlink(
            dir.path.join("real/missing-dest"),
            dir.path.join("dangling"),
        )
        .expect("create dangling symlink");
        let dangling_virtual = dir.path.join("dangling/new/virtual.rc");
        let dangling_src = "edition \"2027\"\nimport \"../../vendor/lib.rc\" as L\nconst GOT: u32 = L::STEP\nx: u32\nfn main() { x += GOT }\n";
        let err = parse_file_configured(&dangling_virtual, dangling_src, &virt_opts)
            .err()
            .expect("dangling symlink virtual source must reject ../../vendor/lib.rc");
        assert!(
            err.diagnostics.iter().any(|d| d.code == Code::Import),
            "dangling symlink diagnostics: {:?}",
            err.diagnostics
        );

        std::fs::create_dir_all(dir.path.join("real/missing-dest"))
            .expect("create symlink target dir");
        let doc_opts = ParseFileOptions {
            read: &read_fs,
            has_virtual: None,
            manifest: None,
            known_manifests: &[],
            capture_layout: false,
            capture_doc: true,
            library_stub: None,
            keep_orig_err: false,
        };
        let parsed = parse_file_configured(&dangling_virtual, dangling_src, &doc_opts)
            .map_err(|e| e.diagnostics)
            .expect("creating symlink target dir must resolve real/vendor/lib.rc");
        let surface = parsed.doc_surface.expect("doc surface captured");
        assert_eq!(
            surface.const_values.get("GOT").map(String::as_str),
            Some("9"),
            "must resolve real/vendor/lib.rc (STEP=9), got {:?}",
            surface.const_values
        );

        std::os::unix::fs::symlink(dir.path.join("absent-target"), dir.path.join("broken"))
            .expect("create broken symlink");
        let broken_root = dir.path.join("broken/../vendor/lib.rc");
        let broken_root_src =
            "edition \"2027\"\nimport \"pkg/lib.rc\" as P\nx: u32\nfn main() { x += P::STEP }\n";
        let broken_root_opts = ParseFileOptions {
            read: &read_fs,
            has_virtual: None,
            manifest: Some(
                recant_syntax::manifest::Manifest::discover(&dir.path)
                    .expect("discover root manifest"),
            ),
            known_manifests: &[],
            capture_layout: false,
            capture_doc: false,
            library_stub: None,
            keep_orig_err: false,
        };
        parse_file_configured(&broken_root, broken_root_src, &broken_root_opts)
            .map_err(|e| e.diagnostics)
            .expect("dangling-symlink virtual root must not false-cycle with pkg/lib.rc");

        use std::os::unix::fs::PermissionsExt;
        struct RestoreMode(std::path::PathBuf);
        impl Drop for RestoreMode {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            }
        }
        let unsearchable = dir.path.join("unsearchable");
        std::fs::create_dir_all(&unsearchable).expect("create unsearchable dir");
        std::fs::set_permissions(&unsearchable, std::fs::Permissions::from_mode(0o000))
            .expect("chmod 000 unsearchable");
        let _restore = RestoreMode(unsearchable.clone());
        if std::fs::read_to_string(dir.path.join("unsearchable/../vendor/lib.rc")).is_err() {
            let valid_first = dir.write(
                "src/unsearchable_valid_first.rc",
                "edition \"2027\"\nimport \"../vendor/lib.rc\" as B\nimport \"../unsearchable/../vendor/lib.rc\" as A\nx: u32\nfn main() { x += A::STEP + B::STEP }\n",
            );
            let src = std::fs::read_to_string(&valid_first).expect("read valid_first");
            let err = parse_file_configured(&valid_first, &src, &virt_opts)
                .err()
                .expect("valid-first must reject unsearchable/../vendor/lib.rc");
            assert!(
                err.diagnostics.iter().any(|d| d.code == Code::Import),
                "unsearchable valid-first: {:?}",
                err.diagnostics
            );
            assert!(
                err.imports
                    .read(&dir.path.join("src/../unsearchable/../vendor/lib.rc"))
                    .is_err(),
                "ImportSnapshot::read must reject unsearchable/../vendor/lib.rc"
            );

            let invalid_first = dir.write(
                "src/unsearchable_invalid_first.rc",
                "edition \"2027\"\nimport \"../unsearchable/../vendor/lib.rc\" as A\nimport \"../vendor/lib.rc\" as B\nx: u32\nfn main() { x += B::STEP }\n",
            );
            let src = std::fs::read_to_string(&invalid_first).expect("read invalid_first");
            let err = parse_file_configured(&invalid_first, &src, &virt_opts)
                .err()
                .expect("invalid-first must reject unsearchable/../vendor/lib.rc");
            let import_errs: Vec<_> = err
                .diagnostics
                .iter()
                .filter(|d| d.code == Code::Import)
                .collect();
            assert_eq!(
                import_errs.len(),
                1,
                "unsearchable invalid-first must not poison valid import: {:?}",
                err.diagnostics
            );
            assert!(err.imports.by_key().contains_key(&lib_canon));
            assert!(!err.imports.read_errors().contains_key(&lib_canon));

            let virt_unsearchable = "edition \"2027\"\nimport \"../../unsearchable/../vendor/lib.rc\" as A\nx: u32\nfn main() { x += A::STEP }\n";
            let err = parse_file_configured(&virtual_path, virt_unsearchable, &virt_opts)
                .err()
                .expect("absent virtual source must reject ../../unsearchable/../vendor/lib.rc");
            assert!(
                err.diagnostics.iter().any(|d| d.code == Code::Import),
                "virtual unsearchable: {:?}",
                err.diagnostics
            );

            let pkg_unsearchable_link = dir.path.join("vendor/unsearchable_link.rc");
            std::os::unix::fs::symlink("../unsearchable/../vendor/lib.rc", &pkg_unsearchable_link)
                .expect("symlink vendor/unsearchable_link.rc");
            let pkg_unsearchable_src = "edition \"2027\"\nimport \"pkg/unsearchable_link.rc\" as P\nx: u32\nfn main() { x += P::STEP }\n";
            let pkg_check_caller = dir.path.join("src/pkg_unsearchable.rc");
            for mode in [0o000, 0o444] {
                std::fs::set_permissions(&unsearchable, std::fs::Permissions::from_mode(mode))
                    .expect("chmod unsearchable");
                let err =
                    parse_file_configured(&pkg_check_caller, pkg_unsearchable_src, &virt_opts)
                        .err()
                        .unwrap_or_else(|| {
                            panic!("pkg/unsearchable_link.rc must fail at mode {mode:o}")
                        });
                assert!(
                    err.diagnostics.iter().any(|d| d.code == Code::Import),
                    "pkg unsearchable mode {mode:o}: {:?}",
                    err.diagnostics
                );
            }
            std::fs::set_permissions(&unsearchable, std::fs::Permissions::from_mode(0o755))
                .expect("restore unsearchable");
        }

        let hops_dir = dir.path.join("hops");
        std::fs::create_dir_all(&hops_dir).expect("create hops dir");
        std::os::unix::fs::symlink("../vendor", hops_dir.join("d0")).expect("symlink d0");
        for i in 1..40 {
            std::os::unix::fs::symlink(format!("d{}", i - 1), hops_dir.join(format!("d{i}")))
                .expect("symlink chain");
        }
        std::os::unix::fs::symlink("d39/lib.rc", hops_dir.join("f41.rc")).expect("symlink f41");
        if std::fs::read_to_string(hops_dir.join("d39/lib.rc")).is_ok()
            && std::fs::read_to_string(hops_dir.join("f41.rc")).is_err()
        {
            let ctrl = dir.write(
                "src/eloop_ctrl.rc",
                "edition \"2027\"\nimport \"../hops/d39/lib.rc\" as C\nx: u32\nfn main() { x += C::STEP }\n",
            );
            let ctrl_src = std::fs::read_to_string(&ctrl).expect("read eloop_ctrl");
            parse_file_configured(&ctrl, &ctrl_src, &virt_opts)
                .map_err(|e| e.diagnostics)
                .expect("40-hop control must pass");

            let eloop_valid_first = dir.write(
                "src/eloop_valid_first.rc",
                "edition \"2027\"\nimport \"../vendor/lib.rc\" as B\nimport \"../hops/f41.rc\" as A\nx: u32\nfn main() { x += A::STEP + B::STEP }\n",
            );
            let src = std::fs::read_to_string(&eloop_valid_first).expect("read eloop_valid_first");
            let err = parse_file_configured(&eloop_valid_first, &src, &virt_opts)
                .err()
                .expect("41-hop ELOOP valid-first must fail");
            assert!(
                err.diagnostics.iter().any(|d| d.code == Code::Import),
                "41-hop valid-first: {:?}",
                err.diagnostics
            );
            assert!(
                err.imports.read(&dir.path.join("hops/f41.rc")).is_err(),
                "ImportSnapshot::read must reject 41-hop ELOOP path"
            );

            let eloop_invalid_first = dir.write(
                "src/eloop_invalid_first.rc",
                "edition \"2027\"\nimport \"../hops/f41.rc\" as A\nimport \"../vendor/lib.rc\" as B\nx: u32\nfn main() { x += B::STEP }\n",
            );
            let src =
                std::fs::read_to_string(&eloop_invalid_first).expect("read eloop_invalid_first");
            let err = parse_file_configured(&eloop_invalid_first, &src, &virt_opts)
                .err()
                .expect("41-hop ELOOP invalid-first must fail");
            let import_errs: Vec<_> = err
                .diagnostics
                .iter()
                .filter(|d| d.code == Code::Import)
                .collect();
            assert_eq!(
                import_errs.len(),
                1,
                "41-hop invalid-first must not poison valid import: {:?}",
                err.diagnostics
            );
            assert!(err.imports.by_key().contains_key(&lib_canon));
            assert!(!err.imports.read_errors().contains_key(&lib_canon));
        }
    }
}

#[test]
fn import_keys_handle_unix_manifest_perm_and_utf8_errors() {
    #[cfg(unix)]
    {
        use crate::check_harness::TempDir;
        use recant_syntax::contracts::{ParseFileOptions, parse_file_configured};
        use std::io::ErrorKind;
        use std::os::unix::fs::PermissionsExt;
        use std::path::{Path, PathBuf};

        struct RestoreMode(PathBuf);
        impl Drop for RestoreMode {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            }
        }

        let mdir = TempDir::new("manifest-perm-guard");
        mdir.write(
            "recant.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n",
        );
        let locked = mdir.path.join("locked");
        std::fs::create_dir_all(&locked).expect("locked dir");
        let _restore = RestoreMode(locked.clone());
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000))
            .expect("chmod 000");

        if std::fs::read_to_string(mdir.path.join("locked/../recant.toml"))
            .is_err_and(|e| e.kind() == ErrorKind::PermissionDenied)
        {
            let res = recant_syntax::manifest::Manifest::discover(&mdir.path.join("locked/.."));
            assert!(
                res.is_err(),
                "Manifest::discover bypassed mode 000 dir: {res:?}"
            );
        }

        let bad_utf8 = mdir.path.join("bad_utf8.rc");
        let caller = mdir.write(
            "caller.rc",
            "edition \"2027\"\nimport \"bad_utf8.rc\" as B\nx: u32\nfn main() { x += B::K }\n",
        );
        std::fs::write(&bad_utf8, [0xffu8, 0xfe, b'\n']).expect("write invalid utf8");
        let bad_canon = std::fs::canonicalize(&bad_utf8).expect("canonicalize bad_utf8");
        let read_fs = |p: &Path| std::fs::read_to_string(p);
        let opts = ParseFileOptions {
            read: &read_fs,
            has_virtual: None,
            manifest: Some(None),
            known_manifests: &[],
            capture_layout: false,
            capture_doc: false,
            library_stub: None,
            keep_orig_err: false,
        };
        let src = std::fs::read_to_string(&caller).expect("read caller");
        let err = parse_file_configured(&caller, &src, &opts)
            .err()
            .expect("invalid utf8 import fails");
        assert!(err.imports.existing_read_errors().contains_key(&bad_canon));
        assert!(err.imports.missing_read_errors().is_empty());
        std::fs::remove_file(&bad_utf8).expect("remove bad_utf8");
        let read_err = err
            .imports
            .read(&bad_utf8)
            .expect_err("vanished bad_utf8 fails");
        assert_eq!(
            read_err.kind(),
            ErrorKind::NotFound,
            "ImportSnapshot::read reused UTF-8 error after removal: {read_err}"
        );
    }
}

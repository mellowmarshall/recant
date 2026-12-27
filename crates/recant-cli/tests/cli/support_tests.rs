use crate::support::{Temp, TempDir};

#[test]
fn temps_with_one_tag_do_not_share_a_path() {
    let (a, b) = (Temp::with("same.ll", "a"), Temp::with("same.ll", "b"));
    assert_ne!(a.path(), b.path());
    assert_eq!(std::fs::read_to_string(a.path()).expect("a"), "a");
    drop(b);
    assert_eq!(std::fs::read_to_string(a.path()).expect("a stays"), "a");
}

#[test]
fn temp_dir_cleans_up_readonly_entries_on_drop() {
    let dir = TempDir::new("readonly-drop");
    let nested = dir.write("sub/file.txt", "data");
    let root = dir.path().to_path_buf();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&nested, std::fs::Permissions::from_mode(0o444))
            .expect("readonly file");
        std::fs::set_permissions(
            nested.parent().expect("parent"),
            std::fs::Permissions::from_mode(0o555),
        )
        .expect("readonly dir");
    }
    #[cfg(not(unix))]
    let _ = nested;
    drop(dir);
    assert!(!root.exists(), "TempDir drop removed {}", root.display());
}

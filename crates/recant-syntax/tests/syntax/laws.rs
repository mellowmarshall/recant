//! The law table L1 to L12 and the fix hints: every code has a hint, every
//! code a law lists is in the code table, every pass a law names is a module
//! of the workspace, and spec/lang/laws.json is written from the table.

use crate::json::{Value, parse};
use recant_syntax::diag::CODES;
use recant_syntax::laws::{LAWS, Status, laws_json, laws_of};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn every_code_has_a_hint() {
    let mut seen = BTreeSet::new();
    for row in CODES {
        let h = row.code.hint();
        assert!(!h.trim().is_empty(), "{}: no hint", row.code.id());
        // a hint is one line and one Markdown table cell
        assert!(
            !h.contains('\n') && !h.contains('|'),
            "{}: {h}",
            row.code.id()
        );
        assert!(
            seen.insert(h),
            "{}: the hint of another code",
            row.code.id()
        );
    }
}

#[test]
fn the_laws_are_l1_to_l12_and_list_only_codes_of_the_table() {
    let ids: Vec<&str> = LAWS.iter().map(|l| l.id).collect();
    let want: Vec<String> = (1..=12).map(|n| format!("L{n}")).collect();
    assert_eq!(ids, want);
    let names: BTreeSet<&str> = LAWS.iter().map(|l| l.name).collect();
    assert_eq!(names.len(), LAWS.len());
    for l in LAWS {
        assert!(!l.summary.is_empty(), "{}", l.id);
        let codes: BTreeSet<_> = l.codes.iter().collect();
        assert_eq!(codes.len(), l.codes.len(), "{}: a code twice", l.id);
        for c in l.codes {
            assert!(CODES.iter().any(|r| r.code == *c), "{}: {c:?}", l.id);
            assert!(laws_of(*c).contains(&l.id), "{}: {c:?}", l.id);
        }
        match l.status {
            Status::Planned => {
                assert!(l.codes.is_empty() && l.enforced_by.is_empty(), "{}", l.id);
                assert!(l.summary.starts_with("not implemented"), "{}", l.id);
            }
            Status::Enforced | Status::Partial => {
                assert!(!l.enforced_by.is_empty(), "{}: enforced by nothing", l.id)
            }
        }
    }
    let planned: Vec<&str> = (LAWS.iter())
        .filter(|l| l.status == Status::Planned)
        .map(|l| l.id)
        .collect();
    assert_eq!(planned, ["L6", "L8", "L12"]);
}

/// A pass `recant_x::m` is the module `m` of the crate `recant-x`; a pass
/// `recant_x` (or `recant_x (...)`) is the crate.
#[test]
fn every_pass_a_law_names_is_in_the_workspace() {
    for l in LAWS {
        for by in l.enforced_by {
            let path = by.split(' ').next().unwrap_or_default();
            let Some(krate) = path.split("::").next().filter(|k| k.starts_with("recant_")) else {
                assert_eq!(*by, "core.bend exec", "{}", l.id);
                assert!(root().join("spec/core/core.bend").is_file());
                continue;
            };
            let dir = root().join("crates").join(krate.replace('_', "-"));
            assert!(dir.join("Cargo.toml").is_file(), "{}: {by}", l.id);
            if let Some(m) = path.split("::").nth(1) {
                let file = dir.join("src").join(format!("{m}.rs"));
                assert!(file.is_file(), "{}: {by}: {file:?}", l.id);
            }
        }
    }
}

#[test]
fn laws_json_is_written_from_the_table() {
    let text = laws_json();
    assert_eq!(text, laws_json());
    let path = root().join("spec/lang/laws.json");
    let file = std::fs::read_to_string(&path).expect("spec/lang/laws.json");
    assert_eq!(file, text, "stale: run scripts/generate/all.sh");
    let Ok(Value::Obj(top)) = parse(&text) else {
        panic!("not a JSON object: {text}");
    };
    let from = Value::Str("crates/recant-syntax/src/laws.rs".into());
    assert_eq!(top.get("generated_from"), Some(&from));
    let Some(Value::Arr(laws)) = top.get("laws") else {
        panic!("no laws array");
    };
    assert_eq!(laws.len(), LAWS.len());
    for (v, l) in laws.iter().zip(LAWS) {
        let Value::Obj(o) = v else {
            panic!("{}: not an object", l.id);
        };
        assert_eq!(o.get("id"), Some(&Value::Str(l.id.into())));
        assert_eq!(o.get("status"), Some(&Value::Str(l.status.as_str().into())));
        let codes: Vec<Value> = l.codes.iter().map(|c| Value::Str(c.id())).collect();
        assert_eq!(o.get("codes"), Some(&Value::Arr(codes)), "{}", l.id);
    }
}

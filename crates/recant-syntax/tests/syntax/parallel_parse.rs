use crate::check_harness::TempDir;
use recant_ast::ast::Program;
use recant_ast::diag::{Code, Diagnostic};
use recant_meter::{Unit, measure};
use recant_syntax::contracts::ImportSnapshot;
use recant_syntax::{
    ParseParallelConfig, parse_batch_parallel, parse_file, parse_file_checked_with_config,
    parse_file_snapshot_with_config, parse_file_with_config,
};
use std::path::Path;

type Parsed = Result<Program, Vec<Diagnostic>>;

fn read(path: &Path, src: &str, threads: usize) -> (Parsed, ImportSnapshot, u64) {
    let (result, work) =
        measure(|| parse_file_snapshot_with_config(path, src, ParseParallelConfig { threads }));
    let (program, snapshot) = match result {
        Ok((program, imports)) => (Ok(program), imports),
        Err(e) => (Err(e.diagnostics), e.imports),
    };
    let bytes = src.len() + snapshot.by_key().values().map(String::len).sum::<usize>();
    assert_eq!(work.get(Unit::Parse), bytes as u64);
    (program, snapshot, work.get(Unit::Parse))
}

fn parity(path: &Path, src: &str) -> (Parsed, ImportSnapshot) {
    let (expected, a, bytes) = read(path, src, 1);
    for threads in [4, 8] {
        let (actual, b, spent) = read(path, src, threads);
        assert_eq!(actual, expected);
        assert_eq!(spent, bytes);
        assert_eq!(a.by_path(), b.by_path());
        assert_eq!(a.by_key(), b.by_key());
        assert_eq!(a.read_errors(), b.read_errors());
        assert_eq!(a.existing_read_errors(), b.existing_read_errors());
        assert_eq!(a.missing_read_errors(), b.missing_read_errors());
        assert_eq!(a.probed_absent(), b.probed_absent());
        assert_eq!(a.probed_links(), b.probed_links());
        assert_eq!(
            a.has_untracked_import_error(),
            b.has_untracked_import_error()
        );
        assert_eq!(a.manifests(), b.manifests());
        assert_eq!(a.bad_manifests().len(), b.bad_manifests().len());
        for (path, err) in a.bad_manifests() {
            assert_eq!(err.to_string(), b.bad_manifests()[path].to_string());
        }
    }
    (expected, a)
}

#[test]
fn real_multi_module_programs_preserve_imports_and_spans() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for rel in [
        "spec/lang/ed2027/qualified_aliases.rc",
        "spec/lang/ed2027/stdlib_showcase.rc",
        "spec/lang/ed2027/stdlib_v2_showcase.rc",
        "spec/lang/ed2027/qualified_cross_edition.rc",
    ] {
        let path = root.join(rel);
        let src = std::fs::read_to_string(&path).unwrap();
        let (result, snapshot) = parity(&path, &src);
        assert!(snapshot.by_path().len() >= 2);
        let program = result.unwrap();
        recant_ast::check::check(&program).unwrap();
        assert_eq!(program, parse_file(&path, &src).unwrap());
    }
}

#[test]
fn siblings_keep_names_spans_and_source_order() {
    let dir = TempDir::new("siblings");
    let mut src = String::new();
    let mut calls = Vec::new();
    for i in 0..24 {
        let name = format!("mod{i}.rc");
        dir.write(&name, &format!("procedure bump{i}(y) y += {i}"));
        src.push_str(&format!("import \"{name}\"\n"));
        calls.push(format!("call bump{i}(x)"));
    }
    src.push_str(&format!("x\nprocedure main {}", calls.join("; ")));
    let path = dir.write("app.rc", &src);
    let (program, snap) = parity(&path, &src);
    let program = program.unwrap();
    assert_eq!(snap.by_key().len(), 24);
    assert_eq!(program.procs.len(), 25);
    for threads in [0, 1, 4, usize::MAX] {
        let config = ParseParallelConfig { threads };
        assert_eq!(
            parse_file_checked_with_config(&path, &src, config).unwrap(),
            program
        );
    }
}

#[test]
fn diamond_reuses_a_staged_sibling_through_an_alias() {
    let dir = TempDir::new("staged");
    dir.write("base.rc", "const K = 7");
    dir.write("left.rc", "import \"./base.rc\" as B\nconst L = B::K");
    dir.write("right.rc", "import \"base.rc\" as C\nconst R = C::K");
    let src = "import \"left.rc\"\nimport \"right.rc\"\nimport \"base.rc\" as A\nx\nprocedure main x += L + R + A::K";
    let path = dir.write("app.rc", src);
    let (program, snap) = parity(&path, src);
    program.unwrap();
    assert_eq!(snap.by_key().len(), 3);
}

#[test]
fn cached_errors_cycles_and_unreadable_files() {
    let dir = TempDir::new("failure");
    dir.write("a.rc", "import \"app.rc\"\nconst A = 2");
    dir.write("bad.rc", "procedure broken(x) x +=");
    std::fs::write(dir.path.join("bytes.rc"), [0xff]).unwrap();
    dir.write("bad_project/recant.toml", "[broken");
    dir.write("bad_project/lib.rc", "const X = 2");
    let src = r#"import "a.rc"
import "bad.rc" as A
import "missing.rc"
import "bytes.rc"
import "./bad.rc" as B
import "bad_project/lib.rc"
import "/absolute.rc"
procedure main skip"#;
    let path = dir.write("app.rc", src);
    let (result, snap) = parity(&path, src);
    let errors = result.unwrap_err();
    assert!(errors.iter().any(|d| d.message.contains("cycle")));
    assert_eq!(errors.iter().filter(|d| d.code == Code::Syntax).count(), 2);
    assert_eq!(snap.existing_read_errors().len(), 1);
    assert_eq!(snap.missing_read_errors().len(), 1);
    assert_eq!(snap.bad_manifests().len(), 1);
    assert!(snap.has_untracked_import_error());
}

#[cfg(unix)]
#[test]
fn symlink_probes_interleave_with_descendant_probes() {
    let dir = TempDir::new("probes");
    dir.write(
        "recant.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n[dependencies]\npkg = \"vendor\"\n",
    );
    for (name, src) in [
        ("a", "import \"pkg/b.rc\"\nconst A = 1"),
        ("b", "const B = 2"),
        ("c", "const C = 3"),
    ] {
        let file = dir.write(&format!("vendor/src/{name}_src.rc"), src);
        std::os::unix::fs::symlink(file, dir.path.join(format!("vendor/src/{name}.rc"))).unwrap();
    }
    let src = "import \"pkg/a.rc\"\nimport \"pkg/c.rc\"\nimport \"pkg/d.rc\"\nprocedure main skip";
    let path = dir.write("app.rc", src);
    let (result, snap) = parity(&path, src);
    assert!(result.is_err());
    let paths: Vec<_> = snap
        .probed_links()
        .iter()
        .map(|(p, _)| p.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(paths, ["a.rc", "b.rc", "c.rc"]);
    assert_eq!(snap.probed_absent().len(), 5);
    assert!(!snap.has_untracked_import_error());
}

#[test]
fn descendants_can_exhaust_the_limit_before_a_prepared_sibling() {
    let dir = TempDir::new("limit");
    let mut imports = String::new();
    for i in 0..255 {
        dir.write(&format!("{i}.rc"), &format!("const V{i} = {i}"));
        imports.push_str(&format!("import \"{i}.rc\"\n"));
    }
    dir.write("first.rc", &imports);
    let last = dir.write("last.rc", "procedure broken(x) x +=");
    let src = "import \"first.rc\"\nimport \"last.rc\"\nprocedure main skip";
    let path = dir.write("app.rc", src);
    let (result, snap) = parity(&path, src);
    let errors = result.unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].message.contains("more than 256"));
    assert_eq!(snap.by_key().len(), 256);
    assert!(!snap.by_key().contains_key(&last));
}

#[test]
fn batch_results_keep_input_indices_and_meter() {
    let dir = TempDir::new("batch");
    let path = dir.write("app.rc", "");
    dir.write("a.rc", "const V = 8");
    dir.write("b.rc", "const W = 2");
    let units: Vec<_> = [
        "x\nprocedure main x += 1",
        "import \"a.rc\"\nimport \"b.rc\"\nx\nprocedure main x += V + W",
        "procedure main x +=",
        "procedure main skip",
        "import \"missing.rc\"\nprocedure main skip",
        "x\nprocedure main x ^= 42",
    ]
    .into_iter()
    .map(|s| (path.as_path(), s))
    .collect();
    let (expected, work) = measure(|| {
        units
            .iter()
            .map(|(p, s)| parse_file_with_config(p, s, ParseParallelConfig { threads: 1 }))
            .collect::<Vec<_>>()
    });
    assert!(expected[1].is_ok() && expected[2].is_err() && expected[4].is_err());
    assert!((1..=8).contains(&ParseParallelConfig::default().threads));
    for threads in [0, 1, 4, 8, usize::MAX] {
        let config = ParseParallelConfig { threads };
        let ((actual, phases), spent) =
            measure(|| recant_syntax::phases::measure(|| parse_batch_parallel(&units, config)));
        assert_eq!(actual, expected);
        assert_eq!(spent, work);
        assert!(phases.parse_us > 0);
        assert!(parse_batch_parallel(&[], config).is_empty());
        assert_eq!(parse_batch_parallel(&units[..1], config), expected[..1]);
    }
}

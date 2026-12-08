use crate::support::{Ran, Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;
use std::process::Command;

fn json(result: &Ran, assertions: &str) {
    let file = Temp::with("lint-doc.json", &result.out);
    let code = format!("import json,sys\ns=json.load(sys.stdin)\n{assertions}");
    let parsed = Command::new("python3")
        .args(["-I", "-c", &code])
        .stdin(fs::File::open(file.path()).unwrap())
        .output()
        .unwrap();
    assert!(
        parsed.status.success(),
        "{result:?}\n{}",
        String::from_utf8_lossy(&parsed.stderr)
    );
}

fn command(command: &str, file: &Path, flags: &[&str]) -> Ran {
    let mut args = vec![command, file.to_str().unwrap()];
    args.extend_from_slice(flags);
    recant(&args)
}

fn fix(source: &str, expected_rules: &[&str], before: &[u32], after: &[u32]) -> String {
    let file = Temp::with("modern-lint.rc", source);
    let program = recant_syntax::parse_file_checked(file.path(), source).unwrap();
    let mut before = before.to_vec();
    let mut after = after.to_vec();
    before.resize(program.vars.len(), 0);
    after.resize(program.vars.len(), 0);
    let source =
        format!("{source}\n// run: {before:?} -> {after:?} with fuel 1024 with budget 1024\n");
    fs::write(file.path(), &source).unwrap();
    let original = command("mir", file.path(), &[]);
    assert_eq!(original.code, Exit::Ok, "{original:?}");
    let run_before = command("test", file.path(), &["--engine", "both"]);
    assert_eq!(run_before.code, Exit::Ok, "{run_before:?}");
    let lint = command("lint", file.path(), &["--json"]);
    assert_eq!(lint.code, Exit::Diagnostics, "{lint:?}");
    json(
        &lint,
        "assert all(i['fixable'] and not i['fixed'] for i in s['lints'])",
    );
    for rule in expected_rules {
        assert!(lint.out.contains(rule), "{lint:?}");
    }
    let human = command("lint", file.path(), &[]);
    for rule in expected_rules {
        assert!(human.out.contains(rule), "{human:?}");
    }
    let fixed = command("lint", file.path(), &["--fix", "--json"]);
    assert_eq!(fixed.code, Exit::Ok, "{fixed:?}");
    json(
        &fixed,
        "assert s['ok'] and s['fixed_count'] > 0\nassert all(i['fixed'] for i in s['lints'])",
    );
    assert_eq!(command("mir", file.path(), &[]), original);
    assert_eq!(
        command("test", file.path(), &["--engine", "both"]),
        run_before
    );
    let text = fs::read_to_string(file.path()).unwrap();
    let again = command("lint", file.path(), &["--fix", "--json"]);
    assert_eq!(again.code, Exit::Ok, "{again:?}");
    json(&again, "assert s['lints'] == [] and s['fixed_count'] == 0");
    assert_eq!(fs::read_to_string(file.path()).unwrap(), text);
    text
}

#[test]
fn lint_modern_manual_preserves_secret_types_and_comments() {
    let source = r#"edition "2027"
secret x: u32
secret out: u32
fn main() {
  local // open
    secret temp: u32 = 0 // initial
  {
    temp ^= x
    out += temp // body
    temp ^= x
  } delocal // close
    temp = 0 // done
}
"#;
    let fixed = fix(source, &["manual-uncompute"], &[7, 0], &[7, 7]);
    assert!(fixed.contains("secret temp: u32 = x"), "{fixed}");
    assert!(fixed.contains("with { let"), "{fixed}");
    assert!(!fixed.contains("delocal"), "{fixed}");
    for comment in ["// open", "// initial", "// body", "// close", "// done"] {
        assert_eq!(fixed.matches(comment).count(), 1, "{fixed}");
    }
}

#[test]
fn lint_modern_skips_at_all_block_positions_keep_comments() {
    let source = r#"edition "2027"
x: u32
fn idle() { skip }
fn main() {
  skip; // first
  x += 1; skip; // middle
  cant idle()
  skip // last
}
"#;
    let fixed = fix(source, &["redundant-skip"], &[3], &[4]);
    assert!(!fixed.contains("skip"), "{fixed}");
    for comment in ["// first", "// middle", "// last"] {
        assert_eq!(fixed.matches(comment).count(), 1, "{fixed}");
    }
}

#[test]
fn lint_modern_identity_casts_are_typed_chained_and_comment_safe() {
    let source = r#"edition "2027"
type Word = u32
type Alias = Word
x: Alias
y: i32
wide: u64
signed_wide: i64
out: u32
signed_out: i32
wide_out: u64
signed_wide_out: i64
fn add(value: &Alias, dest: &mut u32) { dest += value as Word }
fn main() {
  out += (x as u32) as Alias
  out += (x + 1) as Word
  out += x as // cast comment
    u32
  signed_out += y as i32
  wide_out += wide as u64
  signed_wide_out += signed_wide as i64
  cant add(&x, &mut out)
}
"#;
    let fixed = fix(
        source,
        &["identity-cast"],
        &[3, 4, 5, 1, 6, 2, 0, 0, 0, 0, 0, 0],
        &[3, 4, 5, 1, 6, 2, 13, 4, 5, 1, 6, 2],
    );
    assert!(!fixed.contains(" as "), "{fixed}");
    assert_eq!(fixed.matches("// cast comment").count(), 1, "{fixed}");
}

#[test]
fn lint_modern_keeps_literal_narrow_bool_and_cross_type_casts() {
    let source = r#"edition "2027"
a: u8
b: i8
c: u16
d: i16
f: bool
x: u32
y: i32
wide: u64
a_out: u8
b_out: i8
c_out: u16
d_out: i16
f_out: bool
fn main() {
  a_out ^= a as u8
  b_out ^= b as i8
  c_out ^= c as u16
  d_out ^= d as i16
  f_out ^= f as bool
  x += 1 as u32
  y += -1 as i32
  wide += 0 as u64
  x += y as u32
  y += x as i32
}
"#;
    let file = Temp::with("kept-casts.rc", source);
    let result = command(
        "lint",
        file.path(),
        &["--fix", "--json", "--rule", "identity-cast"],
    );
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    json(&result, "assert s['lints'] == [] and s['fixed_count'] == 0");
    assert_eq!(fs::read_to_string(file.path()).unwrap(), source);
}

#[test]
fn lint_keeps_legacy_skip_and_zero_initialized_composite_locals() {
    for source in [
        "procedure main\n skip\n",
        "edition \"2027\"\nx: u32\nout: u32\nfn main() { local temp: u32 = x { out += temp } delocal temp = x }\n",
        "edition \"2027\"\nstruct Point { x: u32 }\nfn main() {\n local buf: [u32; 4] {} delocal buf\n local p: Point {} delocal p\n}\n",
    ] {
        let file = Temp::with("kept-locals.rc", source);
        let result = command(
            "lint",
            file.path(),
            &["--fix", "--json", "--exclude", "unused-local"],
        );
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        json(&result, "assert s['lints'] == [] and s['fixed_count'] == 0");
        assert_eq!(fs::read_to_string(file.path()).unwrap(), source);
    }
}

#[test]
fn doc_modern_tuples_preserve_signatures_in_all_formats() {
    let path = examples_dir().join("../ed2027/tuples.rc");
    for flags in [&["--format", "md"][..], &["--format", "html"], &["--json"]] {
        let result = command("doc", &path, flags);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        for text in [
            "(u32, u32)",
            "((u32, u32), u64)",
            "[(u32, u32); 4]",
            "([u32; N], u32)",
        ] {
            assert!(result.out.contains(text), "missing {text}: {result:?}");
        }
        assert!(!result.out.contains("$tuple"), "{result:?}");
        if flags == ["--json"] {
            json(
                &result,
                r#"
m=s['modules'][0]
g={i['name']:i['type'] for i in m['globals']}
assert g['q']=='(u32, u32)' and g['nested']=='((u32, u32), u64)'
a={i['name']:i for i in m['arrays']}
assert a['other_pairs']['type']=='[(u32, u32); 4]'
p={i['name']:i for i in m['procedures']}
assert p['add']['signature']=='fn add(value: &(u32, u32), dest: &mut Pair)'
assert p['add']['params'][0]['type']=='(u32, u32)'
assert p['step']['params'][0]['type']=='([u32; N], u32)'
"#,
            );
        }
    }
}

#[test]
fn doc_modern_composite_fields_globals_parameters_and_aliases() {
    let source = r#"edition "2027"
type Pair = (u32, u64)
type Grid = [[u32; 4]; 3]
struct Shape { pair: (u32, u64), nested: ((u32, u32), u64), pairs: [(u32, u32); 4], grid: [[u32; 4]; 3] }
pair: (u32, u64)
grid: [[u32; 4]; 3]
fn view(value: &(u32, u64), pairs: &[(u32, u32); 4], matrix: &[[u32; 4]; 3]) {}
fn generic<const N: u32>(value: &([u32; N], u32)) {}
fn main() {}
"#;
    let file = Temp::with("doc-composites.rc", source);
    for flags in [&["--format", "md"][..], &["--format", "html"], &["--json"]] {
        let result = command("doc", file.path(), flags);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        for text in [
            "(u32, u64)",
            "((u32, u32), u64)",
            "[(u32, u32); 4]",
            "[[u32; 4]; 3]",
            "([u32; N], u32)",
        ] {
            assert!(result.out.contains(text), "missing {text}: {result:?}");
        }
        assert!(!result.out.contains("$tuple"), "{result:?}");
        if flags == ["--json"] {
            json(
                &result,
                r#"
m=s['modules'][0]
f={i['name']:i['type'] for i in m['structs'][0]['fields']}
assert f=={'pair':'(u32, u64)','nested':'((u32, u32), u64)','pairs':'[(u32, u32); 4]','grid':'[[u32; 4]; 3]'}
a=m['arrays'][0]
assert a['type']=='[[u32; 4]; 3]' and a['elem_type']=='[u32; 4]' and a['len']=='3'
p={i['name']:i for i in m['procedures']}
assert [i['type'] for i in p['view']['params']]==['(u32, u64)','[(u32, u32); 4]','[[u32; 4]; 3]']
assert {i['name']:i['expr'] for i in m['type_aliases']}=={'Pair':'(u32, u64)','Grid':'[[u32; 4]; 3]'}
"#,
            );
        }
    }
}

#[test]
fn doc_modern_full_stdlib_and_language_catalog() {
    let paths = [
        "bits", "signed", "fixed", "vec", "ring", "slice", "crypto", "dsp", "hash", "search",
        "matrix", "codec", "bignum",
    ]
    .map(|name| examples_dir().join(format!("scoped/{name}.rc")));
    let examples = ["tuples", "retag_fsm", "scalar_casts", "scalar_match"]
        .map(|name| examples_dir().join(format!("../ed2027/{name}.rc")));
    for path in paths.into_iter().chain(examples) {
        for flags in [&["--format", "md"][..], &["--format", "html"], &["--json"]] {
            let result = command("doc", &path, flags);
            assert_eq!(result.code, Exit::Ok, "{}: {result:?}", path.display());
            assert!(!result.out.contains("$tuple"), "{result:?}");
            assert!(!result.out.contains("\"type\":\"\""), "{result:?}");
            if flags == ["--json"] {
                let expected = if path.file_name().unwrap() == "signed.rc" {
                    "None"
                } else {
                    "'2027'"
                };
                json(
                    &result,
                    &format!(
                        "assert len(s['modules'])==1\nassert s['modules'][0]['edition']=={expected}"
                    ),
                );
            }
        }
    }
}

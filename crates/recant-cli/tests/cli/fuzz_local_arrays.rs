//! `recant fuzz` keeps hidden local-array backing words zero (#1501): random
//! inputs, shrinking, `--replay`, `--corpus`, `--set` and `--named`, while
//! declared, legacy and raw-memory arrays are still fuzzed.

use crate::support::{Ran, Temp, csv, recant};
use recant_cli::exit::Exit;

fn fuzz(source: &str, extra: &[&str]) -> Ran {
    let file = Temp::with("fuzz-local-arrays.rc", source);
    let mut args = vec![
        "fuzz",
        file.path().to_str().expect("path"),
        "--seed",
        "7",
        "--iterations",
        "16",
        "--engine",
        "both",
    ];
    args.extend_from_slice(extra);
    recant(&args)
}

fn passes(source: &str, extra: &[&str]) {
    let r = fuzz(source, extra);
    assert_eq!(r.code, Exit::Ok, "{source}\n{r:?}");
    assert!(r.out.starts_with("PASS "), "{source}\n{r:?}");
    assert!(r.out.contains("checked=16"), "{source}\n{r:?}");
}

fn field<'a>(json: &'a str, key: &str) -> &'a str {
    json.split(&format!("\"{key}\":"))
        .nth(1)
        .expect("key")
        .split(['"', ']'])
        .find(|s| !s.is_empty())
        .expect("value")
}

fn words(json: &str, key: &str) -> Vec<u32> {
    field(json, key)
        .trim_start_matches('[')
        .split(',')
        .map(|w| w.trim().parse().expect("word"))
        .collect()
}

const HEAD: &str = "edition \"2027\"\nstruct Pair { buf: [u32; 2], k: u32 }\n";

#[test]
fn fuzz_local_arrays_only_pass_both_engines_and_opt() {
    for body in [
        "out: u32\nfn main() { local a: [u32; 4] { a[0] ^= out; a[0] <=> a[3]; a[3] ^= out } delocal a }",
        "out: u64\nfn main() { local w: [u64; 2] { w[1] ^= out; w[1] <=> w[0]; w[0] ^= out } delocal w }",
        "out: u32\nfn main() { local s: Pair { s.buf[1] ^= out; s.k += s.buf[1]; s.k -= s.buf[1]; s.buf[1] ^= out } delocal s }",
        "out: u32\nacc: u32\nfn main() { with { let tmp: [u32; 2]; tmp[1] ^= out } do { acc ^= tmp[1] } }",
    ] {
        let source = format!("{HEAD}{body}\n");
        passes(&source, &[]);
        passes(&source, &["--opt"]);
        passes(&source, &["--named", "--set", "out=3"]);
        let r = fuzz(&source, &["--replay", "{ out = 5 }"]);
        assert_eq!(r.code, Exit::Ok, "{source}\n{r:?}");
    }
}

#[test]
fn fuzz_local_arrays_beside_tagged_enums_and_every_global_shape() {
    let source = format!(
        "{HEAD}struct Pt {{ x: u32, y: u32 }}\nenum Op {{ Add(u32), Nop }}\np: Pair\nrows: [Pt; 2]\nw: [i64; 2]\nnd: [[u16; 2]; 3]\nop: Op\nout: u32\nacc: u32\nfn main() {{ local s: Pair {{ s.buf[0] ^= out; s.buf[0] ^= out }} delocal s; with {{ let tmp: [u32; 2]; tmp[1] ^= out }} do {{ acc ^= tmp[1] }} }}\n"
    );
    passes(&source, &[]);
    passes(
        &source,
        &["--named", "--set", "w[1]=-1", "--set", "p.buf[1]=9"],
    );
}

#[test]
fn fuzz_local_arrays_in_imported_stdlib_procedures() {
    for (import, decls, call) in [
        (
            "std/filter.rc",
            "row: [u8; 4]\nprev: [u8; 4]",
            "cant lib::png_sub(row); recant lib::png_sub(row); cant lib::png_paeth(row, prev); recant lib::png_paeth(row, prev)",
        ),
        (
            "std/bignum.rc",
            "d: [u32; 3]\ns: [u32; 3]",
            "cant lib::add_limbs_wrap(d, s)",
        ),
    ] {
        let source = format!(
            "edition \"2027\"\nimport \"{import}\" as lib\n{decls}\nfn main() {{ {call} }}\n"
        );
        passes(&source, &[]);
    }
}

#[test]
fn fuzz_global_arrays_still_fuzzed_and_shrunk_beside_zero_local_arrays() {
    let source = "edition \"2027\"\ng: [u32; 2]\nout: u32\nfn main()\n  ensures g[0] == 0 {\n  local a: [u32; 2] { a[1] ^= out; a[1] ^= out } delocal a\n}\n";
    let r = fuzz(source, &["--json"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert_eq!(field(&r.out, "property"), "ensures", "{r:?}");
    let shrunk = words(&r.out, "shrunk_input");
    assert_eq!(shrunk, [0, 0, 0, 0, 0, 1, 0, 0, 0], "{r:?}");
    let again = fuzz(source, &["--json", "--replay", &csv(&shrunk)]);
    assert_eq!(field(&again.out, "property"), "ensures", "{again:?}");
    let named = fuzz(source, &["--named"]);
    assert!(
        named.out.contains("named_input: { g: [1, 0], out: 0 }"),
        "{named:?}"
    );
    let named_replay = fuzz(source, &["--json", "--replay", "{ g[0] = 1 }"]);
    assert_eq!(
        field(&named_replay.out, "property"),
        "ensures",
        "{named_replay:?}"
    );
    for hidden in [7, 8] {
        let mut dirty = [0; 9];
        dirty[hidden] = 9;
        let bad = fuzz(source, &["--json", "--replay", &csv(&dirty)]);
        assert_eq!(bad.code, Exit::Diagnostics, "{bad:?}");
        assert_eq!(field(&bad.out, "property"), "entry_zero", "{bad:?}");
    }
    let corpus = Temp::new("fuzz-local-arrays-corpus");
    std::fs::create_dir(corpus.path()).expect("corpus");
    std::fs::write(corpus.path().join("bad.seed"), "0,0,0,0,0,0,0,9,0\n").expect("seed");
    let bad = fuzz(
        source,
        &["--json", "--corpus", corpus.path().to_str().expect("dir")],
    );
    std::fs::remove_dir_all(corpus.path()).expect("cleanup");
    assert_eq!(field(&bad.out, "property"), "entry_zero", "{bad:?}");
    assert!(bad.out.contains("\"corpus_replayed\":1,"), "{bad:?}");
}

#[test]
fn fuzz_legacy_arrays_and_raw_memory_keep_nonzero_inputs() {
    for (source, want) in [
        (
            "r t\narray a[4]\nprocedure main\n  ensures a[3] == 0\n  t ^= a[0];\n  r += t;\n  r -= t;\n  t ^= a[0]\n",
            &[0, 0, 0, 0, 0, 1][..],
        ),
        (
            "// run: [0, 0] m [0, 0] -> [0, 0] m [0, 0]\nr t\nprocedure main\n  ensures m[1] == 0\n  t ^= m[0];\n  r += t;\n  r -= t;\n  t ^= m[0]\n",
            &[0, 0, 0, 1][..],
        ),
    ] {
        let r = fuzz(source, &["--json"]);
        assert_eq!(r.code, Exit::Diagnostics, "{source}\n{r:?}");
        assert_eq!(field(&r.out, "property"), "ensures", "{r:?}");
        assert_eq!(words(&r.out, "shrunk_input"), want, "{r:?}");
    }
}

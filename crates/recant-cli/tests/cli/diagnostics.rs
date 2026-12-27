//! `recant check` against recant-syntax's renderings: real examples with
//! mistakes that, together, give every code of the one code table (the
//! park-flag codes from recant-mir's check of the lowered program), and
//! the clean examples. `build` and `run` stop at the same diagnostics,
//! and `mir` at recant-syntax's.

use crate::support::{Temp, example, examples, recant};
use recant_ast::diag::{CODES, Code, Diagnostic, Kind};
use recant_cli::exit::Exit;
use recant_mir::{lower::lower_mapped, park, wf};
use recant_syntax::render::{human_all, json_all};
use recant_syntax::{parse_file, parse_file_checked};
use std::collections::BTreeSet;
use std::path::Path;

/// A case: its tag, the example, and the edits.
type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

/// Example `name` with each edit `(from, to)` made on the first line of
/// code (not a comment) that contains `from`.
fn edited(name: &str, edits: &[(&str, &str)]) -> String {
    let mut lines: Vec<String> = example(name).lines().map(String::from).collect();
    for (from, to) in edits {
        let at = lines
            .iter()
            .position(|l| !l.starts_with("//") && l.contains(from))
            .unwrap_or_else(|| panic!("{name}: no line of code has {from:?}"));
        lines[at] = lines[at].replacen(from, to, 1);
    }
    lines.join("\n") + "\n"
}

/// The diagnostics of `src`, from the libraries: recant-syntax's, else
/// the park-flag check's on the lowered program.
fn library(path: &Path, src: &str) -> Vec<Diagnostic> {
    let Ok(()) = parse_file_checked(path, src).map(drop) else {
        return parse_file_checked(path, src).err().unwrap_or_default();
    };
    let p = parse_file(path, src).expect("parses");
    let (m, map) = lower_mapped(&p).expect("lowers");
    park::diagnostics(&wf::check(&m).expect("well formed"), &map)
}

/// The malformed programs: one mistake or more each, in real examples.
fn malformed() -> (Vec<Temp>, Vec<(String, String)>) {
    let deep = format!("x1 += {}1{}", "(".repeat(1200), ")".repeat(1200));
    let many: String = (0..120).map(|_| "x9 += 1; ").collect();
    let wake = "memory/park_wake.rc";
    let cases: &[Case] = &[
        ("character", "sum_loop.rc", &[("x1 += x0", "x1 += x0 @")]),
        (
            "literal",
            "call_swap.rc",
            &[("x1 += 1", "x1 += 18446744073709551616")],
        ),
        ("syntax", "call_swap.rc", &[("  fi x0 == 12", "  x0 == 12")]),
        (
            "unknown-edition",
            "scoped/loop_inductive.rc",
            &[("edition \"2026\"", "edition \"2099\"")],
        ),
        ("deep", "call_swap.rc", &[("x1 += 1", &deep)]),
        ("duplicate", "call_swap.rc", &[("x0 x1", "x0 x1 x0")]),
        (
            "no-main",
            "call_swap.rc",
            &[("procedure main", "procedure mane")],
        ),
        ("undeclared", "call_swap.rc", &[("x1 ^= 2", "x1 ^= x9")]),
        ("self-update", "call_swap.rc", &[("x0 += x1", "x0 += x0")]),
        ("self-swap", "call_swap.rc", &[("x0 <=> x1", "x0 <=> x0")]),
        ("unknown", "call_swap.rc", &[("call p;", "call q;")]),
        ("main-call", "fibonacci.rc", &[("call fib;", "call main;")]),
        (
            "too-many",
            "call_swap.rc",
            &[("x1 ^= 2", &format!("{many}x1 ^= 2"))],
        ),
        (
            "two",
            "sum_loop.rc",
            &[("x1 += x0", "x1 += += x0"), ("    call add", "    call")],
        ),
        ("parked-access", wake, &[("a += 5", "a += b")]),
        ("wake-live", wake, &[("wake b", "wake a")]),
        ("wake-mode", wake, &[("wake b", "wakez b")]),
        ("park-parked", wake, &[("park b", "park c")]),
        ("join-flags", "memory/parked_bounds.rc", &[]),
        (
            "loop-flags",
            "memory/array_reverse.rc",
            &[("skip", "park h")],
        ),
        ("call-flags", "memory/call_park.rc", &[("a += 1", "b += 1")]),
        ("end-parked", wake, &[("wake b", "skip")]),
        (
            "shadow",
            "scoped/nested_locals.rc",
            &[("local t = x * x", "local z = x * x")],
        ),
        (
            "unmatched-delocal",
            "scoped/nested_locals.rc",
            &[("delocal u = y * y", "delocal t = y * y")],
        ),
        (
            "index-write",
            "scoped/popcount.rc",
            &[("c += x & 1", "i += 1")],
        ),
        (
            "for-bounds",
            "scoped/popcount.rc",
            &[("for i = 0 to 31", "for i = 31 to 0")],
        ),
        (
            "wrong-arity",
            "scoped/chacha_qr_proc.rc",
            &[("call qr(a0, b0, c0, d0);", "call qr(a0, b0);")],
        ),
        (
            "wrong-arity-no-args",
            "scoped/chacha_qr_proc.rc",
            &[("call qr(a0, b0, c0, d0);", "call qr;")],
        ),
        (
            "wrong-arity-zero-arg",
            "call_swap.rc",
            &[("call p;", "call p(x0);")],
        ),
        (
            "aliased-argument",
            "scoped/chacha_qr_proc.rc",
            &[("call qr(a0, b0, c0, d0);", "call qr(a0, a0, c0, d0);")],
        ),
        (
            "aliased-global",
            "scoped/chacha_qr_proc.rc",
            &[
                ("a += b;", "a += out;"),
                ("call qr(a0, b0, c0, d0);", "call qr(out, b0, c0, d0);"),
            ],
        ),
        (
            "dup-param",
            "scoped/chacha_qr_proc.rc",
            &[("procedure qr(a, b, c, d)", "procedure qr(a, a, c, d)")],
        ),
        (
            "param-recursion",
            "scoped/array_mix_proc.rc",
            &[("dst[i] rotl= 3;", "call mix(dst, src, key);")],
        ),
        (
            "array-size-zero",
            "scoped/fir_array.rc",
            &[("array x[4]", "array x[0]")],
        ),
        (
            "array-size-mismatch",
            "scoped/array_mix_proc.rc",
            &[("array a[4]", "array a[8]")],
        ),
        (
            "raw-memory-mix",
            "scoped/fir_array.rc",
            &[("out ^= x[tap]", "out ^= m[tap]")],
        ),
        (
            "array-kind-scalar-index",
            "scoped/fir_array.rc",
            &[("out ^= x[tap]", "out ^= y[tap]")],
        ),
        (
            "array-kind-param",
            "scoped/array_mix_proc.rc",
            &[("call mix(a, b, k);", "call mix(tag, b, k);")],
        ),
        (
            "array-aliased-arg",
            "scoped/array_mix_proc.rc",
            &[("call mix(a, b, k);", "call mix(a, a, k);")],
        ),
        (
            "invalid-const-rhs",
            "scoped/crc32_byte.rc",
            &[("const LAST_BIT = 7", "const LAST_BIT = missing")],
        ),
        (
            "invalid-const-write",
            "scoped/crc32_byte.rc",
            &[("ctx.reg ^= INIT;", "INIT ^= 1;")],
        ),
        (
            "unknown-struct",
            "scoped/crc32_byte.rc",
            &[("struct Crc32 ctx", "struct Missing ctx")],
        ),
        (
            "unknown-field",
            "scoped/crc32_byte.rc",
            &[("st.count += 1", "st.nope += 1")],
        ),
        (
            "struct-kind-scalar",
            "scoped/siphash_round.rc",
            &[("out ^= st.v1 ^ st.v3;", "out ^= st ^ st.v3;")],
        ),
        (
            "struct-kind-field-on-scalar",
            "scoped/siphash_round.rc",
            &[("out ^= st.v1 ^ st.v3;", "out ^= k0.v1 ^ st.v3;")],
        ),
        (
            "struct-kind-param-mismatch",
            "scoped/pid_struct.rc",
            &[(
                "call pid_step(g, st, r, y, u, old_p, excess);",
                "call pid_step(st, g, r, y, u, old_p, excess);",
            )],
        ),
        (
            "struct-field-alias",
            "scoped/crc32_byte.rc",
            &[(
                "call crc32_byte(ctx, byte);",
                "call crc32_byte(ctx, ctx.count);",
            )],
        ),
        (
            "contract-effect",
            "scoped/pid_struct.rc",
            &[("requires u_out == 0", "requires u_out = 0")],
        ),
        (
            "misplaced-old",
            "scoped/pid_struct.rc",
            &[("requires old_prev == 0", "requires old_prev == old(s.prev)")],
        ),
        (
            "memory-read",
            "scoped/fir.rc",
            &[("y += t * (i + 1);", "y += m[i] * (i + 1);")],
        ),
        (
            "memory-read-array",
            "scoped/fir_array.rc",
            &[("y += sx * sh;", "y += x[i] * sh;")],
        ),
        (
            "import-missing",
            "call_swap.rc",
            &[("x0 x1", "import \"no_such_module.rc\"\nx0 x1")],
        ),
        (
            "if-condition-write",
            "fibonacci.rc",
            &[("  fi x1 == x2", "  fi")],
        ),
        (
            "type-mismatch",
            "scoped/typed_packet.rc",
            &[("if s <$ 0 then", "if s < 0 then")],
        ),
        (
            "with-uncompute",
            "scoped/with_feistel.rc",
            &[("    s.l ^= f", "    s.l ^= f;\n    f += 1")],
        ),
        (
            "with-uncompute-burn",
            "scoped/with_feistel.rc",
            &[(
                "      kw <=> keys[i]",
                "      kw <=> keys[i];\n      burn b.l",
            )],
        ),
        (
            "empty-enum",
            "scoped/tagged_state.rc",
            &[(
                "enum State { Idle, Value(u64), Pair { u32 a, u32 b } }",
                "enum State {}",
            )],
        ),
        (
            "missing-variant",
            "scoped/tagged_state.rc",
            &[("    State::Pair { a, b } => { a += 1; b ^= 2 },", "")],
        ),
        (
            "secret-control",
            "scoped/secret_arx_mac.rc",
            &[("  st.b ^= n1;", "  st.b ^= n1;\n  assert st.a != 0;")],
        ),
        (
            "secret-address",
            "scoped/secret_arx_mac.rc",
            &[("  st.b ^= n1;", "  st.b ^= n1;\n  st.a <=> keys[st.b & 3];")],
        ),
        (
            "secret-operation",
            "scoped/secret_arx_mac.rc",
            &[("    t rotl= R1;", "    t rotl= k;")],
        ),
        (
            "secret-flow",
            "scoped/secret_arx_mac.rc",
            &[("  out ^= declassify(s.a ^ s.b)", "  out ^= s.a ^ s.b")],
        ),
    ];
    let borrow_cases = [
        (
            "borrow-mutation",
            include_str!("../../../recant-mir/tests/park/borrow_mutation.rc"),
        ),
        (
            "borrow-conflict",
            include_str!("../../../recant-mir/tests/park/borrow_conflict.rc"),
        ),
    ];
    let vis_lib = Temp::with(
        "vis-lib.rc",
        "edition \"2027\"\npub fn open(x: &mut u32) { x += 1 }\nfn hidden(x: &mut u32) { x += 2 }\n",
    );
    let vis_name = vis_lib
        .path()
        .file_name()
        .expect("file name")
        .to_str()
        .expect("UTF-8");
    let output = include_str!("../../../../spec/lang/ed2028/commit_horizon.rc");
    let spatial_cases = [
        ("edition", "2028", "2027"),
        ("region", "to Port", "to Missing"),
        ("capacity", "u32, 2", "u32, 0"),
        ("endpoint", "from Source to Port", "from Port to Source"),
        ("access", "commit output", "value += 1"),
        ("ownership", "value: u32", "secret value: u32"),
        ("residue", "cant Port::flush()", "skip"),
        ("horizon", "needs(Horizon)", ""),
    ];
    let extra_cases = [
        (
            "private-item",
            format!(
                "edition \"2027\"\nimport \"{vis_name}\"\nx: u32\nfn main() {{ cant hidden(&mut x) }}\n"
            ),
        ),
        (
            "undeclared-capability",
            "edition \"2027\"\nx: u32\nfn main() needs [] { burn x }\n".to_string(),
        ),
        (
            "undeclared-trap",
            "edition \"2027\"\nx: u32\nfn main() fails [] { assert x == 0 }\n".to_string(),
        ),
        (
            "unknown-effect",
            "edition \"2027\"\nfn main() needs [UnknownCap] { skip }\n".to_string(),
        ),
        (
            "generic-arity",
            "edition \"2027\"\nstruct Pair<T> { a: T, b: T }\np: Pair<u32, u64>\nfn main() { skip }\n"
                .to_string(),
        ),
        (
            "generic-recursion",
            "edition \"2027\"\nstruct Node<T> { next: Node<T> }\nn: Node<u32>\nfn main() { skip }\n"
                .to_string(),
        ),
        (
            "generic-bound",
            "edition \"2027\"\ntrait Step { fn step(&mut self); }\nstruct Plain { v: u32 }\np: Plain\nfn go<T: Step>(x: &mut T) { cant x.step() }\nfn main() { cant go(&mut p) }\n"
                .to_string(),
        ),
        (
            "unknown-trait",
            "edition \"2027\"\nstruct Plain { v: u32 }\nimpl Missing for Plain {}\nfn main() { skip }\n"
                .to_string(),
        ),
        (
            "missing-trait-item",
            "edition \"2027\"\ntrait Step { fn step(&mut self); }\nstruct Plain { v: u32 }\nimpl Step for Plain {}\nfn main() { skip }\n"
                .to_string(),
        ),
        (
            "trait-mismatch",
            "edition \"2027\"\ntrait Step { fn step(&mut self); }\nstruct Plain { v: u32 }\nimpl Step for Plain { fn step(&self) { skip } }\nfn main() { skip }\n"
                .to_string(),
        ),
        (
            "duplicate-trait-impl",
            "edition \"2027\"\ntrait Step { fn step(&mut self); }\nstruct Plain { v: u32 }\nimpl Step for Plain { fn step(&mut self) { self.v += 1 } }\nimpl Step for Plain { fn step(&mut self) { self.v += 2 } }\nfn main() { skip }\n"
                .to_string(),
        ),
    ];
    let list = cases
        .iter()
        .map(|(tag, name, edits)| (tag.to_string(), edited(name, edits)))
        .chain(
            borrow_cases
                .into_iter()
                .map(|(tag, src)| (tag.into(), src.into())),
        )
        .chain(
            spatial_cases
                .into_iter()
                .map(|(tag, from, to)| (format!("spatial-{tag}"), output.replacen(from, to, 1))),
        )
        .chain(
            extra_cases
                .into_iter()
                .map(|(tag, src)| (tag.to_string(), src)),
        )
        .collect();
    (vec![vis_lib], list)
}

#[test]
fn check_json_is_the_library_json_for_every_code() {
    let mut seen = BTreeSet::new();
    let (_deps, list) = malformed();
    for (tag, src) in list {
        let f = Temp::with(&format!("{tag}.rc"), &src);
        let ds = library(f.path(), &src);
        assert!(!ds.is_empty(), "{tag}");
        seen.extend(ds.iter().map(|d| d.code));
        let r = recant(&["check", "--json", f.path().to_str().expect("UTF-8")]);
        assert_eq!(r.code, Exit::Diagnostics, "{tag}: {r:?}");
        assert_eq!(r.err, "", "{tag}");
        assert_eq!(r.out, json_all(&ds, &src) + "\n", "{tag}");
    }
    // the energy family is `recant cost`'s and `recant build`'s, not
    // `check`'s (tests/cli/cost.rs)
    let every: BTreeSet<Code> = CODES
        .iter()
        .filter(|c| c.kind != Kind::Energy)
        .map(|c| c.code)
        .collect();
    assert_eq!(seen, every, "the cases give every code");
}

#[test]
fn every_stage_reports_the_diagnostics_for_people() {
    let (_deps, list) = malformed();
    for (tag, src) in list {
        let f = Temp::with(&format!("human-{tag}.rc"), &src);
        let ds = library(f.path(), &src);
        let p = f.path().to_str().expect("UTF-8");
        let want: String = human_all(&ds, &src)
            .lines()
            .map(|l| format!("{p}:{l}\n"))
            .collect();
        let commands: [&[&str]; 5] = [
            &["check", p],
            &["mir", p],
            &["build", p],
            &["run", p],
            &["run", p, "--engine", "emu"],
        ];
        // `mir` prints a program only the park-flag check refuses
        let flags = parse_file_checked(f.path(), &src).is_ok();
        for args in commands {
            let r = recant(args);
            if flags && args[0] == "mir" {
                assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{tag}");
                assert!(r.out.contains("begin("), "{tag}: {r:?}");
                continue;
            }
            assert_eq!(
                (r.code, r.out.as_str()),
                (Exit::Diagnostics, ""),
                "{tag} {args:?}"
            );
            assert_eq!(r.err, want, "{tag} {args:?}");
        }
    }
}

#[test]
fn clean_examples_check_clean() {
    for ex in examples() {
        let p = ex.path.to_str().expect("UTF-8");
        let r = recant(&["check", "--json", p]);
        assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{}", ex.file);
        assert_eq!(r.out, json_all(&[], &ex.src) + "\n", "{}", ex.file);
        let r = recant(&["check", p]);
        assert_eq!((r.code, r.out.as_str(), r.err.as_str()), (Exit::Ok, "", ""));
    }
}

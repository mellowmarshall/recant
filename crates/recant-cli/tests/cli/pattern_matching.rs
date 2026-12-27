#[cfg(feature = "opt-in")]
use crate::support::Temp;
use crate::support::recant;
use recant_cli::exit::Exit;

fn example() -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/pattern_matching.rc")
        .to_str()
        .unwrap()
        .to_owned()
}

#[test]
fn pattern_matching_showcase_vectors() {
    let result = recant(&["test", &example(), "--engine", "both", "--json"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let source = std::fs::read_to_string(example()).unwrap();
    for run in recant_ast::runs::runs(&source).unwrap() {
        let recant_ast::runs::Outcome::Ok(end) = run.want else {
            continue;
        };
        let store = crate::support::csv(&end);
        for engine in ["mir", "emu"] {
            let file = example();
            let mut args = vec![
                "run",
                &file,
                "--engine",
                engine,
                "--backward",
                "--store",
                &store,
            ];
            if engine == "mir" {
                args.extend(["--fuel", "512", "--budget", "128"]);
            }
            let result = recant(&args);
            assert_eq!(result.code, Exit::Ok, "{result:?}");
            assert_eq!(
                recant_ast::runs::outcome(result.out.trim()).unwrap(),
                recant_ast::runs::Outcome::Ok(run.start.clone())
            );
        }
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: per-feature bindgen native compile"]
fn pattern_matching_native_bindings() {
    for lang in ["c", "rust"] {
        let bindings = recant(&["bindgen", &example(), "--lang", lang, "--name", "kernel"]);
        assert_eq!(bindings.code, Exit::Ok, "{bindings:?}");
        let mut body = String::new();
        for (tag, expected) in [(0, 7), (1, 7), (2, 32), (3, 23), (4, 26)] {
            body += &if lang == "rust" {
                format!(
                    r#"{{
let mut s = KernelState::default();
s.states[0].tag = {tag}; s.states[0].p0 = 5; s.states[0].p1 = 11; s.states[0].p2 = 7;
s.s.tag = {tag}; s.s.p0 = 5; s.s.p1 = 9; s.s.p2 = 7;
let before = s.clone();
assert_eq!(kernel_forward(&mut s), Ok(()));
assert_eq!(s.out, {expected});
assert_eq!(s.states[0].p0, if {tag} == 2 {{ 8 }} else if {tag} == 3 {{ 7 }} else {{ 5 }});
assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);
}}"#
                )
            } else {
                format!(
                    r#"{{
KernelState s = {{0}};
s.states[0].tag = {tag}; s.states[0].p0 = 5; s.states[0].p1 = 11; s.states[0].p2 = 7;
s.s.tag = {tag}; s.s.p0 = 5; s.s.p1 = 9; s.s.p2 = 7;
KernelState before = s;
assert(kernel_forward(&s) == 0); assert(s.out == {expected});
assert(s.states[0].p0 == ({tag} == 2 ? 8 : ({tag} == 3 ? 7 : 5)));
assert(kernel_backward(&s) == 0); assert(s.out == before.out);
assert(s.states[0].tag == before.states[0].tag && s.states[0].p0 == before.states[0].p0);
assert(s.states[0].p2 == before.states[0].p2 && s.s.p0 == before.s.p0);
assert(s.states[0].p1 == 11 && s.s.p1 == 9);
}}"#
                )
            };
        }
        for (index, tag) in [(2, 0), (0, 5), (u32::MAX, 0)] {
            body += &if lang == "rust" {
                format!(
                    "{{ let mut s = KernelState::default(); s.i = {index}; s.states[0].tag = {tag}; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Err(RecantStop::SAssert)); assert_eq!(s, before); }}"
                )
            } else {
                format!(
                    "{{ KernelState s = {{0}}; s.i = {index}u; s.states[0].tag = {tag}; assert(kernel_forward(&s) == 1); }}"
                )
            };
        }
        crate::bindgen_native::compile_with_c_flags(
            lang,
            &bindings.out,
            &body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: per-feature bindgen native compile"]
fn pattern_matching_wide_nested_payloads_round_trip() {
    let source = Temp::with(
        "pattern-wide.rc",
        r#"edition "2027"
struct Fields { wide: u64, signed_value: i64 }
enum Packet { Empty, Data(Fields) }
packets: [Packet; 2]
out: u64
signed_value: i64
#[budget(erased_bits <= 0)]
fn change(items: &mut [Packet; 2], dst: &mut u64, neg: &mut i64) {
  if let Packet::Data(p) = items[1] { p.wide += 4294967297; p.signed_value -= 1; dst += p.wide; neg += p.signed_value }
}
fn main() { cant change(&mut packets, &mut out, &mut signed_value) }
"#,
    );
    for lang in ["c", "rust"] {
        let binding = recant(&[
            "bindgen",
            source.path().to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            "kernel",
        ]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        let body = if lang == "rust" {
            "let mut s = KernelState::default(); s.packets[1].tag = 1; let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, 4294967297); assert_eq!(s.signed_value, -1); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
        } else {
            "KernelState s = {0}; s.packets[1].tag = 1; assert(kernel_forward(&s) == 0); assert(s.out == UINT64_C(4294967297) && s.signed_value == -1); assert(kernel_backward(&s) == 0); assert(s.out == 0 && s.signed_value == 0 && s.packets[1].p0 == 0 && s.packets[1].p1 == 0 && s.packets[1].p2 == 0 && s.packets[1].p3 == 0);"
        };
        crate::bindgen_native::compile_with_c_flags(
            lang,
            &binding.out,
            body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

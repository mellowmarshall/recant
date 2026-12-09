use crate::bindgen_cpp::vectors::{Lane, lanes};
use crate::bindgen_native::{golden, native};
use crate::support::{Temp, examples_dir, recant};
use recant_ast::runs::{Outcome, runs};
use recant_cli::exit::Exit;
use std::path::Path;
use std::process::Command;

const LANGS: [&str; 2] = ["c", "rust"];

fn layout(file: &Path) -> Vec<Option<Lane>> {
    let src = std::fs::read_to_string(file).unwrap();
    let parsed = recant_syntax::contracts::parse_file(file, &src).unwrap();
    let layout = recant_syntax::host_layout::read_file_tagged(file, &src, true).unwrap();
    lanes(&layout, &parsed.program.vars)
}

fn word(paths: &[Option<Lane>], path: &str) -> usize {
    paths
        .iter()
        .position(|l| {
            l.as_ref()
                .is_some_and(|l| l.path == path && l.high.is_none())
        })
        .unwrap_or_else(|| panic!("no host lane {path}"))
}

fn assign(lang: &str, paths: &[Option<Lane>], words: &[u32]) -> String {
    assert_eq!(paths.len(), words.len());
    let mut body = if lang == "c" {
        "{ KernelState s = {0};\n".to_string()
    } else {
        "{ let mut s = KernelState::default();\n".to_string()
    };
    for (i, lane) in paths.iter().enumerate() {
        let Some(lane) = lane.as_ref().filter(|l| !l.low) else {
            continue;
        };
        let path = &lane.path;
        body += &match (lane.high, lang) {
            (None, "c") => format!("s.{path} = UINT32_C({});\n", words[i]),
            (None, _) => format!("s.{path} = {}u32;\n", words[i]),
            (Some(signed), _) => {
                let v = words[i - 1] as u64 | ((words[i] as u64) << 32);
                match (signed, lang) {
                    (false, "c") => format!("s.{path} = UINT64_C({v});\n"),
                    (true, "c") => format!("s.{path} = (int64_t)UINT64_C({v});\n"),
                    (false, _) => format!("s.{path} = {v}u64;\n"),
                    (true, _) => format!("s.{path} = {v}u64 as i64;\n"),
                }
            }
        };
    }
    if lang == "rust" {
        body += "let before = s.clone();\n";
    }
    body
}

fn compare(lang: &str, paths: &[Option<Lane>], words: &[u32]) -> String {
    let mut body = String::new();
    for (lane, want) in paths.iter().zip(words) {
        let Some(lane) = lane else {
            assert_eq!(*want, 0);
            continue;
        };
        let (path, shift) = (&lane.path, if lane.high.is_some() { 32 } else { 0 });
        body += &if lang == "c" {
            format!("assert((uint32_t)((uint64_t)s.{path} >> {shift}) == UINT32_C({want}));\n")
        } else {
            format!("assert_eq!(((s.{path} as u64) >> {shift}) as u32, {want}u32);\n")
        };
    }
    body
}

fn stop(lang: &str, dir: &str, stop: &str, paths: &[Option<Lane>], start: &[u32]) -> String {
    if lang == "rust" {
        return format!(
            "assert_eq!(kernel_{dir}(&mut s), Err(RecantStop::{stop}));\nassert_eq!(s, before);\n"
        );
    }
    format!("assert(kernel_{dir}(&s) == kernel_{stop});\n")
        + "for (size_t i = 0; i < sizeof s.recant_flags / sizeof s.recant_flags[0]; i++) assert(s.recant_flags[i] == 0);\n"
        + &compare(lang, paths, start)
}

fn ok(lang: &str, dir: &str) -> String {
    if lang == "c" {
        format!("assert(kernel_{dir}(&s) == kernel_OK);\n")
    } else {
        format!("assert_eq!(kernel_{dir}(&mut s), Ok(()));\n")
    }
}

struct Golden {
    start: Vec<u32>,
    forward: Outcome,
    backward_stop: Option<String>,
}

fn eval_golden(file: &Path, starts: &[(Vec<u32>, u32, u32)]) -> Vec<Golden> {
    let name = file.to_str().unwrap();
    starts
        .iter()
        .map(|(start, fuel, budget)| {
            let forward = golden(name, start, false, *fuel, *budget);
            let backward_stop = match &forward {
                Outcome::Ok(end) => {
                    assert_eq!(
                        golden(name, end, true, *fuel, *budget),
                        Outcome::Ok(start.clone())
                    );
                    None
                }
                Outcome::Stop(_) => match golden(name, start, true, *fuel, *budget) {
                    Outcome::Stop(s) => Some(s),
                    Outcome::Ok(_) => None,
                },
            };
            Golden {
                start: start.clone(),
                forward,
                backward_stop,
            }
        })
        .collect()
}

fn case(lang: &str, paths: &[Option<Lane>], g: &Golden) -> (String, bool) {
    let mut body = assign(lang, paths, &g.start);
    let reached = match &g.forward {
        Outcome::Ok(end) => {
            body += &ok(lang, "forward");
            body += &compare(lang, paths, end);
            body += &ok(lang, "backward");
            body += &compare(lang, paths, &g.start);
            if lang == "rust" {
                body += "assert_eq!(s, before);\n";
            }
            true
        }
        Outcome::Stop(s) => {
            body += &stop(lang, "forward", s, paths, &g.start);
            if let Some(s) = &g.backward_stop {
                body += &stop(lang, "backward", s, paths, &g.start);
            }
            false
        }
    };
    (body + "}\n", reached)
}

fn build(lang: &str, bindings: &str, body: &str) {
    let binary = Temp::new("bindgen-tagged-native");
    if lang == "c" {
        let header = Temp::with("tagged.h", bindings);
        let source = Temp::with(
            "tagged.c",
            &format!(
                "#include <assert.h>\n#include \"{}\"\nint main(void) {{\n{body}return 0;\n}}\n",
                header.path().display()
            ),
        );
        native(
            Command::new("gcc")
                .args(["-std=c11", "-Wall", "-Wextra", "-Werror"])
                .arg(source.path())
                .arg("-o")
                .arg(binary.path()),
        );
    } else {
        let source = Temp::with(
            "tagged.rs",
            &format!("#![forbid(unsafe_code)]\n{bindings}\nfn main() {{\n{body}}}\n"),
        );
        native(
            Command::new("rustc")
                .args(["--edition", "2024", "--deny", "warnings"])
                .args(["--crate-name", "tagged_host"])
                .arg(source.path())
                .arg("-o")
                .arg(binary.path()),
        );
    }
    native(&mut Command::new(binary.path()));
}

fn bindings(file: &Path, lang: &str, extra: &[&str]) -> String {
    let mut args = vec!["bindgen", file.to_str().unwrap(), "--lang", lang];
    args.extend(["--name", "kernel"]);
    args.extend(extra);
    let r = recant(&args);
    assert_eq!(r.code, Exit::Ok, "{args:?}: {r:?}");
    r.out
}

fn vectors(file: &Path, goldens: &[Golden], extra: &[&str], tail: [&str; 2]) {
    let paths = layout(file);
    for (lang, tail) in LANGS.into_iter().zip(tail) {
        let mut body = String::new();
        let mut reached = (false, false);
        for g in goldens {
            let (text, ok) = case(lang, &paths, g);
            body += &text;
            reached = (reached.0 || ok, reached.1 || !ok);
        }
        assert_eq!(reached, (true, true), "{file:?} needs Ok and stop vectors");
        build(lang, &bindings(file, lang, extra), &(body + tail));
    }
}

fn committed(relative: &str) -> (std::path::PathBuf, Vec<Golden>) {
    let file = examples_dir().join(relative);
    let src = std::fs::read_to_string(&file).unwrap();
    let starts = runs(&src).unwrap();
    let inputs: Vec<(Vec<u32>, u32, u32)> = starts
        .iter()
        .map(|r| (r.start.clone(), r.fuel, r.budget))
        .collect();
    let goldens = eval_golden(&file, &inputs);
    for (run, g) in starts.iter().zip(&goldens) {
        assert_eq!(g.forward, run.want, "{relative}");
    }
    (file, goldens)
}

#[test]
fn bindgen_tagged_retag_fsm_matches_recant_run_in_c_and_rust() {
    let (file, starts) = committed("../ed2027/retag_fsm.rc");
    vectors(&file, &starts, &[], ["", ""]);
}

#[test]
fn bindgen_tagged_state_matches_recant_run_with_and_without_opt() {
    let (file, starts) = committed("scoped/tagged_state.rc");
    vectors(&file, &starts, &[], ["", ""]);
    vectors(&file, &starts, &["--opt"], ["", ""]);
    for lang in LANGS {
        let text = bindings(&file, lang, &[]);
        assert!(text.contains("KernelState_1"), "{text}");
    }
}

const OTHER: &str = "edition \"2027\"\nenum Mode { Idle, Add(u32), Pair { x: u32, y: u32 } }\n";

const WIDE: &str = r#"edition "2027"
import "other.rc" as other
enum Big { Off, Wide(u64), Neg { v: i64, k: u32 } }
struct Holder { b: Big, n: u32, mo: other::Mode, cells: [u32; 2] }
const LIMIT: u32 = 7
const ADD: u32 = other::Mode::Add
h: Holder
modes: [other::Mode; 3]
grid: [[u32; 2]; 2]
w: i64
i: u32
fn main() {
  match h.b {
    Big::Off => { h.n += LIMIT },
    Big::Wide(x) => { x += 1 },
    Big::Neg { v, k } => { v -= 1; k += 2 },
  }
  retag modes[i]: other::Mode::Idle -> other::Mode::Add
  match h.mo {
    other::Mode::Idle => { h.cells[1] += 3 },
    other::Mode::Add(a) => { a += ADD },
    other::Mode::Pair { x, y } => { x += y },
  }
  w -= 5
  grid[1][0] += 2
}
"#;

#[test]
fn bindgen_tagged_wide_nested_record_array_and_imported_enums_run_in_c_and_rust() {
    let dir = Temp::new("bindgen-tagged-wide");
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(dir.path().join("other.rc"), OTHER).unwrap();
    let file = dir.path().join("wide.rc");
    std::fs::write(&file, WIDE).unwrap();
    let paths = layout(&file);
    let zero = vec![0; paths.len()];
    let set = |pairs: &[(&str, u32)]| {
        let mut start = zero.clone();
        for (path, value) in pairs {
            start[word(&paths, path)] = *value;
        }
        (start, 4096, 4096)
    };
    let starts = [
        set(&[]),
        set(&[("h.b.tag", 1), ("h.b.p0", u32::MAX), ("h.b.p1", u32::MAX)]),
        set(&[("h.b.tag", 2), ("h.b.p1", 0x8000_0000), ("h.mo.tag", 1)]),
        set(&[("h.mo.tag", 2), ("h.mo.p0", 4), ("h.mo.p1", 9), ("i", 2)]),
        set(&[("h.b.tag", 3)]),
        set(&[("modes[1].tag", 1), ("i", 1)]),
        set(&[("i", 3)]),
    ];
    let lane = word(&paths, "w");
    assert!(
        paths[lane + 1]
            .as_ref()
            .is_some_and(|l| l.high == Some(true))
    );
    let tails = [
        "assert(kernel_LIMIT == 7u && kernel_ADD == 1u);\n",
        "assert_eq!((LIMIT, ADD), (7, 1));\n",
    ];
    let goldens = eval_golden(&file, &starts);
    vectors(&file, &goldens, &["--consts"], tails);
    vectors(&file, &goldens, &["--opt"], ["", ""]);
    let c = bindings(&file, "c", &[]);
    assert!(c.contains("typedef struct Kernelother_Mode {"), "{c}");
    assert!(c.find("struct KernelBig {") < c.find("struct KernelHolder {"));
}

#[test]
fn bindgen_tagged_enum_names_keep_c_and_rust_identifier_rejections() {
    let dir = Temp::new("bindgen-tagged-ident");
    std::fs::create_dir_all(dir.path()).unwrap();
    for (decl, lang, message) in [
        (
            "enum NULL { Idle, On(u32) }\ns: NULL",
            "c",
            "unsupported host identifier `NULL`",
        ),
        (
            "enum dyn { Idle, On(u32) }\ns: dyn",
            "rust",
            "unsupported host identifier `dyn`",
        ),
        (
            "enum Stop { Idle, On(u32) }\ns: Stop",
            "c",
            "conflicts with RecantStop",
        ),
        (
            "enum Mode { Idle, On(u32) }\nkernel_RECANT_BINDINGS_H: Mode",
            "c",
            "conflicts with the include guard kernel_RECANT_BINDINGS_H",
        ),
    ] {
        let file = dir.path().join("ident.rc");
        let src = format!("edition \"2027\"\n{decl}\nx: u32\nfn main() {{ x += 1 }}\n");
        std::fs::write(&file, src).unwrap();
        let name = if decl.contains("Stop") {
            "recant"
        } else {
            "kernel"
        };
        let r = recant(&[
            "bindgen",
            file.to_str().unwrap(),
            "--lang",
            lang,
            "--name",
            name,
        ]);
        assert_ne!(r.code, Exit::Ok, "{decl} {lang}: {r:?}");
        assert!(r.err.contains(message), "{decl} {lang}: {r:?}");
    }
}

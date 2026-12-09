use crate::bindgen_cpp::vectors::{Lane, lanes};
use crate::bindgen_native::{golden, native};
use crate::support::{Temp, examples_dir, recant};
use recant_ast::runs::{Outcome, runs};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};
use std::process::Command;

const LANGS: [&str; 2] = ["python", "py"];

fn layout(file: &Path) -> Vec<Option<Lane>> {
    let src = std::fs::read_to_string(file).unwrap();
    let parsed = recant_syntax::contracts::parse_file(file, &src).unwrap();
    let layout = recant_syntax::host_layout::read_file_tagged(file, &src, true).unwrap();
    lanes(&layout, &parsed.program.vars)
}

fn host(path: &str) -> String {
    const RESERVED: [&str; 4] = ["class", "def", "is", "lambda"];
    path.split('.')
        .map(|part| {
            let end = part.find('[').unwrap_or(part.len());
            let (name, rest) = part.split_at(end);
            if RESERVED.contains(&name) {
                format!("_recant_{name}{rest}")
            } else {
                part.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(".")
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

fn assign(paths: &[Option<Lane>], words: &[u32]) -> String {
    assert_eq!(paths.len(), words.len());
    let mut body = "s = KernelState()\n".to_string();
    for (i, lane) in paths.iter().enumerate() {
        let Some(lane) = lane.as_ref().filter(|l| !l.low) else {
            continue;
        };
        let value = match lane.high {
            None => words[i].to_string(),
            Some(signed) => {
                let v = words[i - 1] as u64 | ((words[i] as u64) << 32);
                if signed {
                    (v as i64).to_string()
                } else {
                    v.to_string()
                }
            }
        };
        body += &format!("s.{} = {value}\n", host(&lane.path));
    }
    body + "before = deepcopy(s)\n"
}

fn compare(paths: &[Option<Lane>], words: &[u32]) -> String {
    let mut body = String::new();
    for (lane, want) in paths.iter().zip(words) {
        let Some(lane) = lane else {
            assert_eq!(*want, 0);
            continue;
        };
        let shift = if lane.high.is_some() { 32 } else { 0 };
        body += &format!(
            "assert ((int(s.{}) >> {shift}) & 0xFFFFFFFF) == {want}\n",
            host(&lane.path)
        );
    }
    body
}

fn stop(dir: &str, stop: &str) -> String {
    format!(
        "try:\n    kernel_{dir}(s)\n    assert False\nexcept RecantError as e:\n    assert e.stop == RecantStop.{stop}\nassert s == before\n"
    )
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

fn case(paths: &[Option<Lane>], g: &Golden) -> (String, bool) {
    let mut body = assign(paths, &g.start);
    let reached = match &g.forward {
        Outcome::Ok(end) => {
            body += "kernel_forward(s)\n";
            body += &compare(paths, end);
            body += "kernel_backward(s)\n";
            body += &compare(paths, &g.start);
            body += "assert s == before\n";
            true
        }
        Outcome::Stop(s) => {
            body += &stop("forward", s);
            if let Some(s) = &g.backward_stop {
                body += &stop("backward", s);
            }
            false
        }
    };
    (body, reached)
}

fn python(bindings: &str, body: &str) {
    let source = Temp::with(
        "tagged.py",
        &format!("{bindings}\nfrom copy import deepcopy\n{body}"),
    );
    native(
        Command::new("python3")
            .args(["-I", "-S", "-B"])
            .arg(source.path()),
    );
}

fn bindgen(file: &Path, lang: &str, extra: &[&str]) -> crate::support::Ran {
    let mut args = vec!["bindgen", file.to_str().unwrap(), "--lang", lang];
    args.extend(["--name", "kernel"]);
    args.extend(extra);
    recant(&args)
}

fn bindings(file: &Path, lang: &str, extra: &[&str]) -> String {
    let r = bindgen(file, lang, extra);
    assert_eq!(r.code, Exit::Ok, "{lang} {extra:?}: {r:?}");
    r.out
}

fn vectors(file: &Path, goldens: &[Golden], extra: &[&str], tail: &str) {
    let paths = layout(file);
    let mut body = String::new();
    let mut reached = (false, false);
    for g in goldens {
        let (text, ok) = case(&paths, g);
        body += &text;
        reached = (reached.0 || ok, reached.1 || !ok);
    }
    assert_eq!(reached, (true, true), "{file:?} needs Ok and stop vectors");
    for lang in LANGS {
        python(&bindings(file, lang, extra), &(body.clone() + tail));
    }
}

fn committed(file: PathBuf) -> (PathBuf, Vec<Golden>) {
    let src = std::fs::read_to_string(&file).unwrap();
    let starts = runs(&src).unwrap();
    let inputs: Vec<(Vec<u32>, u32, u32)> = starts
        .iter()
        .map(|r| (r.start.clone(), r.fuel, r.budget))
        .collect();
    let goldens = eval_golden(&file, &inputs);
    for (run, g) in starts.iter().zip(&goldens) {
        assert_eq!(g.forward, run.want, "{file:?}");
    }
    (file, goldens)
}

#[test]
fn bindgen_tagged_python_retag_fsm_matches_recant_run_with_and_without_opt() {
    let (file, goldens) = committed(examples_dir().join("../ed2027/retag_fsm.rc"));
    vectors(&file, &goldens, &[], "");
    vectors(&file, &goldens, &["--opt"], "");
}

const OTHER: &str = "edition \"2027\"\nenum Mode { Idle, Add(u32), Pair { x: u32, y: u32 } }\nstruct Point { x: u32, def: u32 }\n";

const MAIN: &str = r#"edition "2027"
import "other.rc" as other
enum Mode { Idle, Active(u32), Pair { a: u32, b: u32 } }
enum Big { Off, Wide(u64), Neg { v: i64, k: u32 } }
struct Holder { md: Mode, b: Big, class: u32, mo: other::Mode, pt: other::Point }
const LIMIT: u32 = 7
const ADD: u32 = other::Mode::Add
h: Holder
om: other::Mode
p: other::Point
states: [Mode; 2]
modes: [other::Mode; 2]
i: u32
fn main() {
  match h.md {
    Mode::Idle => { h.class += LIMIT },
    Mode::Active(x) => { x += 1 },
    Mode::Pair { a, b } => { a += b },
  }
  match h.b {
    Big::Off => { h.pt.def += 1 },
    Big::Wide(x) => { x += 1 },
    Big::Neg { v, k } => { v -= 1; k += 2 },
  }
  match om {
    other::Mode::Idle => { p.x += 2 },
    other::Mode::Add(a) => { a += ADD },
    other::Mode::Pair { x, y } => { x += y },
  }
  retag states[i]: Mode::Idle -> Mode::Active
  retag modes[i]: other::Mode::Idle -> other::Mode::Add
}
"#;

fn fixture(dir: &Temp, main: &str) -> PathBuf {
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(dir.path().join("other.rc"), OTHER).unwrap();
    let file = dir.path().join("main.rc");
    std::fs::write(&file, main).unwrap();
    file
}

#[test]
fn bindgen_tagged_python_inline_imported_arrays_and_nested_round_trip() {
    let dir = Temp::new("bindgen-tagged-python");
    let file = fixture(&dir, MAIN);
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
        set(&[("h.md.tag", 1), ("h.md.p0", 5), ("om.tag", 1), ("i", 1)]),
        set(&[("h.md.tag", 2), ("h.md.p0", 3), ("h.md.p1", 4)]),
        set(&[("h.b.tag", 1), ("h.b.p0", u32::MAX), ("h.b.p1", u32::MAX)]),
        set(&[("h.b.tag", 2), ("h.b.p1", 0x8000_0000), ("om.tag", 2)]),
        set(&[("om.tag", 2), ("om.p0", 4), ("om.p1", 9), ("p.def", 3)]),
        set(&[("h.md.tag", 3)]),
        set(&[("states[1].tag", 1), ("i", 1)]),
        set(&[("modes[0].tag", 2)]),
        set(&[("i", 2)]),
        set(&[("om.tag", 7)]),
    ];
    let goldens = eval_golden(&file, &starts);
    let names = "assert type(s.om).__name__ == 'Kernelother_Mode'\n\
                 assert type(s.p).__name__ == 'Kernelother_Point'\n\
                 assert type(s.h.md).__name__ == 'KernelMode'\n\
                 assert [type(m).__name__ for m in s.modes] == ['Kernelother_Mode'] * 2\n";
    vectors(&file, &goldens, &[], names);
    vectors(
        &file,
        &goldens,
        &["--consts"],
        "assert (LIMIT, ADD) == (7, 1)\n",
    );
    vectors(&file, &goldens, &["--opt", "--consts"], "assert ADD == 1\n");
    let text = bindings(&file, "python", &[]);
    for class in [
        "class Kernelother_Mode:",
        "class Kernelother_Point:",
        "    _recant_def: int = 0",
        "    _recant_class: int = 0",
        "    states: list[KernelMode]",
        "    modes: list[Kernelother_Mode]",
    ] {
        assert_eq!(text.matches(class).count(), 1, "{class}\n{text}");
    }
}

#[test]
fn bindgen_tagged_python_zero_burn_check_and_json() {
    let dir = Temp::new("bindgen-tagged-python-flags");
    let file = fixture(&dir, MAIN);
    let r = bindgen(&file, "py", &["--zero-burn", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.out.contains("\"status\":\"generated\""), "{r:?}");
    assert!(r.out.contains("\"burn_sites\":0"), "{r:?}");
    let burning = MAIN.replace("  retag states[i]", "  burn i\n  retag states[0]");
    let burn_dir = Temp::new("bindgen-tagged-python-burn");
    let burn = fixture(&burn_dir, &burning);
    let r = bindgen(&burn, "python", &["--zero-burn"]);
    assert_ne!(r.code, Exit::Ok, "{r:?}");
    assert!(r.err.contains("--zero-burn failed"), "{r:?}");
    assert!(r.out.is_empty(), "{r:?}");
    let out = dir.path().join("bindings.py");
    std::fs::write(&out, bindings(&file, "python", &[])).unwrap();
    let out = out.to_str().unwrap();
    let r = bindgen(&file, "py", &["--out", out, "--check", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.out.contains("\"status\":\"up-to-date\""), "{r:?}");
    let r = bindgen(
        &file,
        "py",
        &["--out", out, "--check", "--diff", "--consts"],
    );
    assert_ne!(r.code, Exit::Ok, "{r:?}");
    assert!(r.out.contains("+LIMIT: int = 7") || r.err.contains("+LIMIT: int = 7"));
}

#[test]
fn bindgen_tagged_python_rejects_mangled_class_collisions() {
    for local in [
        "struct other_Mode { z: u32 }",
        "enum other_Mode { A, B(u32) }",
        "struct other_Point { z: u32 }",
    ] {
        let ty = local.split_whitespace().nth(1).unwrap();
        let src = MAIN.replacen("h: Holder", &format!("{local}\nloc: {ty}\nh: Holder"), 1);
        let dir = Temp::new("bindgen-tagged-python-collide");
        let file = fixture(&dir, &src);
        for lang in LANGS {
            let r = bindgen(&file, lang, &[]);
            assert_ne!(r.code, Exit::Ok, "{local} {lang}: {r:?}");
            assert!(
                r.err.contains(&format!("duplicate host record name {ty}")),
                "{local} {lang}: {r:?}"
            );
            assert!(r.out.is_empty(), "{local} {lang}: {r:?}");
        }
    }
}

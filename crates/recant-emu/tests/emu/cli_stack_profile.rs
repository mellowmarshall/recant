#![doc = "End-to-end reversible stack reports and flamegraph exports."]

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

pub(crate) mod xml {
    use std::collections::BTreeMap;

    type Res<T> = Result<T, &'static str>;

    pub(crate) struct El {
        pub(crate) name: String,
        pub(crate) attrs: BTreeMap<String, String>,
        pub(crate) children: Vec<El>,
        pub(crate) text: String,
    }

    impl El {
        pub(crate) fn attr(&self, k: &str) -> Option<&str> {
            self.attrs.get(k).map(String::as_str)
        }
        pub(crate) fn all(&self) -> Vec<&El> {
            let mut out = vec![self];
            self.children.iter().for_each(|c| out.extend(c.all()));
            out
        }
        pub(crate) fn find(&self, name: &str) -> Vec<&El> {
            self.all().into_iter().filter(|e| e.name == name).collect()
        }
    }

    fn unescape(mut rest: &str) -> Res<String> {
        let mut out = String::new();
        while let Some(i) = rest.find('&') {
            out.push_str(&rest[..i]);
            let end = rest[i..].find(';').ok_or("bare &")?;
            let ent = &rest[i..i + end + 1];
            let ch = match ent {
                "&amp;" => '&',
                "&lt;" => '<',
                "&gt;" => '>',
                "&quot;" => '"',
                "&apos;" => '\'',
                _ => {
                    let b = ent
                        .strip_prefix("&#")
                        .and_then(|s| s.strip_suffix(';'))
                        .ok_or("entity")?;
                    let cp = b
                        .strip_prefix(['x', 'X'])
                        .map_or_else(|| b.parse(), |h| u32::from_str_radix(h, 16))
                        .map_err(|_| "entity")?;
                    char::from_u32(cp).ok_or("char")?
                }
            };
            out.push(ch);
            rest = &rest[i + end + 1..];
        }
        out.push_str(rest);
        Ok(out)
    }

    fn take_name(s: &mut &str) -> Res<String> {
        let n = s
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || b"-:_".contains(b))
            .count();
        let name = (n > 0).then(|| s[..n].to_string()).ok_or("name")?;
        *s = &s[n..];
        Ok(name)
    }

    fn element(s: &mut &str) -> Res<El> {
        *s = s.strip_prefix('<').ok_or("<")?;
        let (name, mut attrs) = (take_name(s)?, BTreeMap::new());
        let (mut children, mut text) = (Vec::new(), String::new());
        let self_closing = loop {
            *s = s.trim_start();
            if let Some(rest) = s.strip_prefix("/>") {
                *s = rest;
                break true;
            }
            if let Some(rest) = s.strip_prefix('>') {
                *s = rest;
                break false;
            }
            let k = take_name(s)?;
            *s = s.strip_prefix("=\"").ok_or("=\"")?;
            let (raw, rest) = s.split_once('"').ok_or("attr")?;
            if raw.contains('<') {
                return Err("raw <");
            }
            *s = rest;
            attrs
                .insert(k, unescape(raw)?)
                .is_none()
                .then_some(())
                .ok_or("dup")?;
        };
        if !self_closing {
            loop {
                let lt = s.find('<').ok_or("unclosed")?;
                text.push_str(&unescape(&s[..lt])?);
                *s = &s[lt..];
                if let Some(rest) = s.strip_prefix("</") {
                    *s = rest;
                    let close = take_name(s)?;
                    *s = s.strip_prefix('>').ok_or(">")?;
                    if close != name {
                        return Err("mismatch");
                    }
                    break;
                }
                children.push(element(s)?);
            }
        }
        Ok(El {
            name,
            attrs,
            children,
            text,
        })
    }

    pub(crate) fn parse(mut doc: &str) -> Res<El> {
        doc = doc.trim_start();
        let root = element(&mut doc)?;
        doc.trim_start().is_empty().then_some(root).ok_or("tail")
    }
}

use crate::cli_harness::{
    ScratchDir, emu_in, emu_pipe, emu_program, emu_stdin, fail_output, ok_text,
};
use crate::cli_json_disasm::Json;
use crate::profile::JsonParser;
use crate::profile_stack::{NEST, recursive};

const FOLDED: &str = "main 5\nmain;f 13\nmain;f;g 5\n";
const BACK: &str = ".pc 4\n.reg r1, 3\n.reg r2, 3\n.reg r3, 3\n";
const TEXT: &str = "stopped: THalt at step 24 (23 steps ran)\npc=4 br=0 dir=fwd\nregs: r1=3 r2=3 r3=3\npark:\nmem:\ninput:\noutput:\n";
const JSON: &str = r#"{"mode":"run","status":"stopped","trap":"THalt","steps":23,"pc":4,"br":0,"dir":"fwd","regs":{"r1":3,"r2":3,"r3":3},"park":{},"mem":{},"input":[],"output":[]}
"#;

fn unique_keys(value: &Json) {
    match value {
        Json::Obj(members) => {
            let mut keys = BTreeSet::new();
            for (key, child) in members {
                assert!(keys.insert(key), "duplicate key {key}");
                unique_keys(child);
            }
        }
        Json::Arr(items) => items.iter().for_each(unique_keys),
        _ => {}
    }
}

fn strict(text: &str) -> Json {
    JsonParser::parse_strict(text).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(!text.contains("-0.0"));
    let j = Json::parse(text);
    unique_keys(&j);
    assert_eq!(j.num("steps"), j.num("stack_profile.total_steps"));
    assert_eq!(
        j.num("steps"),
        j.num("stack_profile.architectures.pisa.total_cost")
    );
    j
}

fn parity(src: &str, args: &[&str]) -> Json {
    let plain = ok_text(&emu_stdin(&[args, &["--json"]].concat(), src));
    let opts = [args, &["--json", "--stack-profile"]].concat();
    let text = ok_text(&emu_stdin(&opts, src));
    let j = strict(&text);
    let (state, _) = text.split_once(",\"stack_profile\":").unwrap();
    assert_eq!(format!("{state}}}\n"), plain);
    j
}

#[test]
fn stack_json_ranks_self_steps_and_reports_exact_model_totals() {
    let j = parity(NEST, &[]);
    let p = j.get("stack_profile");
    assert_eq!(p.num("total_steps"), 23);
    assert_eq!(p.num("max_stack_depth"), 2);
    assert_eq!(p.num("frame_count"), 3);
    assert_eq!(p.num("final_stack_depth"), 0);
    assert_eq!(p.num("truncated_paths"), 0);
    let top = p.arr("top_stacks");
    assert_eq!(top.len(), 3);
    for (i, (path, own, inclusive)) in [
        (r#"["main","f"]"#, 13, 18),
        (r#"["main"]"#, 5, 23),
        (r#"["main","f","g"]"#, 5, 5),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(top[i].get("stack_path"), &Json::parse(path));
        assert_eq!(top[i].num("self_steps"), own);
        assert_eq!(top[i].num("inclusive_steps"), inclusive);
        assert_eq!(top[i].num("calls"), 1);
    }
    for (name, model, cost) in [
        ("pisa", "pisa_t", 23),
        ("2lal", "adiabatic_2lal", 111),
        ("s2lal", "adiabatic_2lal", 111),
        ("rtwo", "rtwo_8phase", 122),
        ("optical", "optical_mzi", 216),
    ] {
        let arch = p.get("architectures").get(name);
        assert_eq!(arch.num("total_cost"), cost);
        assert_eq!(arch.str("model"), model);
        let tag = if name == "pisa" {
            "[A]"
        } else {
            "[I] UNCALIBRATED"
        };
        assert_eq!(arch.str("provenance"), tag);
    }
}

#[test]
fn limits_direction_traps_and_overrides_match_unprofiled_state() {
    for (src, args) in [
        (NEST.to_owned(), &[][..]),
        (format!("{BACK}{NEST}"), &["--backward"]),
        (format!(".dir bwd\n{BACK}{NEST}"), &[]),
    ] {
        for limit in ["0", "1", "10", "22", "23", "24"] {
            let j = parity(&src, &[args, &["--steps", limit]].concat());
            assert_eq!(j.num("steps"), limit.parse::<i64>().unwrap().min(23));
            if limit == "10" {
                assert_eq!(j.num("stack_profile.final_stack_depth"), 2);
            }
        }
    }
    let src = ".mem 3\n.reg r1, 2\n.input 1\nIN_EXCH r2\nEXCH r2, [r1]\nOUT_COMMIT r2\nHALT";
    let j = parity(src, &["--reg", "r1=1", "--mem", "1=99", "--input", "7,-1"]);
    assert_eq!(j.num("mem.1"), 7);
    assert_eq!(j.arr("output"), &[Json::Num(99)]);
    assert_eq!(j.arr("input"), &[Json::Num(-1)]);
    let trap = parity(src, &["--input", ""]);
    assert_eq!(trap.str("trap"), "TIn");
    assert_eq!(trap.num("steps"), 0);
    assert_eq!(
        trap.num("stack_profile.architectures.optical.total_cost"),
        0
    );
}

#[test]
fn top_ten_keeps_the_full_recursive_frame_count() {
    let prog = recursive(12);
    let asm = recant_emu::disasm::disassemble(&prog.machine.prog);
    let j = parity(&format!(".reg r1, 12\n{asm}"), &[]);
    assert_eq!(j.str("trap"), "THalt");
    assert_eq!(j.num("stack_profile.frame_count"), 14);
    assert_eq!(j.arr("stack_profile.top_stacks").len(), 10);
}

fn parse_svg(path: &Path) {
    let root = xml::parse(&fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(root.name, "svg");
    assert_eq!(root.attr("xmlns"), Some("http://www.w3.org/2000/svg"));
    let titles: Vec<_> = root
        .find("title")
        .into_iter()
        .map(|e| e.text.split(" | ").next().unwrap())
        .collect();
    assert_eq!(
        titles,
        [
            "stack_path=main",
            "stack_path=main;f",
            "stack_path=main;f;g"
        ]
    );
    let rects: Vec<f64> = root
        .find("rect")
        .into_iter()
        .map(|e| e.attr("width").unwrap().parse().unwrap())
        .collect();
    assert!(rects.len() == 3 && rects[0] > 0.0);
    let scaled: Vec<f64> = rects
        .iter()
        .map(|&w| ((23.0 * w / rects[0]) * 1e5).round() / 1e5)
        .collect();
    assert_eq!(scaled, [23.0, 18.0, 5.0]);
}

#[test]
fn folded_and_svg_conserve_work_in_both_directions() {
    let dir = ScratchDir::new("stacks", &[]);
    let exports = [
        "--flamegraph-folded",
        "run.folded",
        "--flamegraph-svg",
        "run.svg",
    ];
    let mut reference: Option<(Json, String)> = None;
    for (src, direction, trap) in [
        (NEST.to_owned(), &[][..], "THalt"),
        (format!("{BACK}{NEST}"), &["--backward"], "TPc"),
    ] {
        let args = [direction, &exports, &["--json", "--stack-profile", "-"]].concat();
        let run = || ok_text(&emu_in(Some(dir.path()), &args, src.as_bytes()));
        let text = run();
        let j = strict(&text);
        assert_eq!(j.str("trap"), trap);
        let folded = fs::read_to_string(dir.file("run.folded")).unwrap();
        let svg = fs::read_to_string(dir.file("run.svg")).unwrap();
        parse_svg(&dir.file("run.svg"));
        assert_eq!(folded, FOLDED);
        let steps: i64 = folded
            .lines()
            .map(|l| l.rsplit_once(' ').unwrap().1.parse::<i64>().unwrap())
            .sum();
        assert_eq!(steps, j.num("steps"));
        if let Some((forward, graph)) = &reference {
            assert_eq!(j.get("stack_profile"), forward.get("stack_profile"));
            assert_eq!(&svg, graph);
        }
        assert_eq!(text, run());
        assert_eq!(folded, fs::read_to_string(dir.file("run.folded")).unwrap());
        assert_eq!(svg, fs::read_to_string(dir.file("run.svg")).unwrap());
        fs::remove_file(dir.file("run.folded")).unwrap();
        fs::remove_file(dir.file("run.svg")).unwrap();
        reference = Some((j, svg));
    }
}

#[test]
fn backward_export_only_uses_the_requested_prefix() {
    let dir = ScratchDir::new("prefix", &[]);
    let src = format!("{BACK}{NEST}");
    let opts = ["--json", "--steps", "10", "--backward"];
    let plain = ok_text(&emu_stdin(&opts, &src));
    let args = [&opts[..], &["--flamegraph-folded", "prefix", "-"]].concat();
    let text = ok_text(&emu_in(Some(dir.path()), &args, src.as_bytes()));
    assert_eq!(text, plain);
    assert_eq!(Json::parse(&text).str("dir"), "bwd");
    assert_eq!(
        fs::read_to_string(dir.file("prefix")).unwrap(),
        "main 2\nmain;f 7\nmain;f;g 1\n"
    );
}

#[test]
fn exports_alone_preserve_legacy_bytes_and_replace_old_files() {
    assert_eq!(ok_text(&emu_program("ex_nest.s", &[])), TEXT);
    assert_eq!(ok_text(&emu_program("ex_nest.s", &["--json"])), JSON);
    let dir = ScratchDir::new(
        "exports",
        &[("run.s", NEST), ("stacks", "old"), ("plot", "old")],
    );
    let run = |args: &[&str]| ok_text(&emu_in(Some(dir.path()), args, b""));
    assert_eq!(run(&["--flamegraph-folded", "stacks", "run.s"]), TEXT);
    assert_eq!(fs::read_to_string(dir.file("stacks")).unwrap(), FOLDED);
    assert_eq!(run(&["--json", "--flamegraph-svg", "plot", "run.s"]), JSON);
    parse_svg(&dir.file("plot"));
    let out = run(&[
        "--steps",
        "0",
        "--flamegraph-folded",
        "stacks",
        "--flamegraph-svg",
        "plot",
        "run.s",
    ]);
    assert!(out.starts_with("running: step limit 0 reached\n"));
    assert!(fs::read(dir.file("stacks")).unwrap().is_empty());
    assert!(
        fs::read_to_string(dir.file("plot"))
            .unwrap()
            .contains("No completed steps")
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn help_and_human_summary_explain_the_profile() {
    let help = ok_text(&emu_pipe(&["--help"], ""));
    for flag in [
        "--stack-profile",
        "--flamegraph-folded PATH",
        "--flamegraph-svg PATH",
    ] {
        assert!(help.contains(flag), "{help}");
    }
    let text = ok_text(&emu_program(
        "ex_nest.s",
        &["--stack-profile", "--zero-burn"],
    ));
    assert!(text.starts_with(TEXT));
    for line in [
        "stack profile: 23 steps, max depth 2, final depth 0, 3 frames",
        "main;f  self=13 inclusive=18 calls=1",
        "pisa: 23 [A]",
        "2lal: 111 [I] UNCALIBRATED",
        "s2lal: 111 [I] UNCALIBRATED",
        "rtwo: 122 [I] UNCALIBRATED",
        "optical: 216 [I] UNCALIBRATED",
    ] {
        assert!(text.contains(line), "{text}");
    }
}

#[test]
fn invalid_profile_options_fail_before_execution() {
    let dir = ScratchDir::new("reject", &[]);
    let reject = |opts: &[&str], reason: &str| {
        let args = [&["-"][..], opts].concat();
        let out = emu_in(Some(dir.path()), &args, NEST.as_bytes());
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        let (stdout, err) = fail_output(&out);
        assert!(stdout.is_empty(), "{args:?}");
        assert!(
            err.starts_with("recant-emu: ") && err.contains(reason),
            "{args:?}: {err}"
        );
        assert!(err.contains("usage: recant-emu"), "{args:?}: {err}");
    };
    reject(
        &["--stack-profile", "--stack-profile"],
        "only be given once",
    );
    for flag in ["--flamegraph-folded", "--flamegraph-svg"] {
        reject(&[flag], "non-empty PATH");
        for bad in [
            "",
            "  ",
            "-",
            "--",
            "--json",
            "--help",
            "--unknown",
            "--stack-profile",
        ] {
            reject(&[flag, bad], "non-empty PATH");
        }
        reject(&[flag, "a", flag, "b"], "only be given once");
        reject(&[&format!("{flag}=file")], "unexpected argument");
    }
    reject(
        &["--flamegraph-svg", "a", "--flamegraph-folded", "./a"],
        "distinct paths",
    );
    reject(&["--stdin-filepath", "--stack-profile"], "non-empty PATH");
    for request in [
        &["--stack-profile"][..],
        &["--flamegraph-folded", "a"],
        &["--flamegraph-svg", "b"],
    ] {
        for conflict in [
            &["--debug"][..],
            &["--commands", "quit"],
            &["--script", "script"],
            &["--trace"],
            &["--trace-limit", "1"],
            &["--check"],
            &["--disasm"],
            &["--stats"],
            &["--round-trip"],
        ] {
            reject(&[request, conflict].concat(), "conflicts with");
        }
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn zero_burn_refusal_precedes_profile_and_export() {
    let dir = ScratchDir::new("gate", &[("plot", "keep")]);
    let out = emu_in(
        Some(dir.path()),
        &[
            "--zero-burn",
            "--stack-profile",
            "--flamegraph-svg",
            "plot",
            "-",
        ],
        b"HALT\nBURN r1\n",
    );
    let (stdout, err) = fail_output(&out);
    assert!(stdout.is_empty());
    assert!(err.contains("--zero-burn failed"));
    assert_eq!(fs::read_to_string(dir.file("plot")).unwrap(), "keep");
}

#[test]
fn failed_exports_preserve_inputs_and_existing_files() {
    let dir = ScratchDir::new("failed", &[("nested/run.s", NEST), ("old", "keep")]);
    for (args, reason) in [
        (&["--flamegraph-folded", "missing/out"][..], "missing/out"),
        (&["--flamegraph-svg", "nested"], "nested"),
        (&["--flamegraph-svg", "new/"], "new/"),
        (&["--flamegraph-svg", "nested/run.s"], "distinct paths"),
        (
            &[
                "--flamegraph-folded",
                "old",
                "--flamegraph-svg",
                "nested/../old",
            ],
            "distinct paths",
        ),
        (
            &[
                "--flamegraph-folded",
                "old",
                "--flamegraph-svg",
                "missing/new",
            ],
            "missing/new",
        ),
    ] {
        let args = [args, &["--stack-profile", "--json", "nested/run.s"]].concat();
        let out = emu_in(Some(dir.path()), &args, b"");
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        let (stdout, err) = fail_output(&out);
        assert!(stdout.is_empty());
        assert!(
            err.starts_with("recant-emu: ") && err.contains(reason),
            "{err}"
        );
        assert!(!err.contains("panicked") && !err.contains("usage:"));
        assert_eq!(fs::read_to_string(dir.file("nested/run.s")).unwrap(), NEST);
        assert_eq!(fs::read_to_string(dir.file("old")).unwrap(), "keep");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}

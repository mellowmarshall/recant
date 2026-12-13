//! `std/arena.rc` (#2029): the showcase's run lines on every engine,
//! forward, backward and with `--opt`; `recant cost` counts erased bits
//! on the free and reset paths and none on alloc and release; release
//! stops before any write unless the block is the newest and zero again.

use crate::support::{Ran, Temp, recant, recant_native};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};

fn showcase() -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2027/arena_showcase.rc");
    p.to_str().expect("utf-8 path").to_owned()
}

fn tmp() -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("native-arena");
    std::fs::create_dir_all(&d).expect("a temporary directory");
    d
}

fn run(file: &str, engine: &str, args: &[&str]) -> Ran {
    let mut all = vec!["run", file, "--engine", engine];
    all.extend(args);
    if engine == "mir" {
        all.extend(["--fuel", "12"]);
    }
    recant_native(&all, &tmp(), None)
}

#[test]
fn arena_run_lines_pass_on_every_engine() {
    let file = showcase();
    for engine in ["mir", "emu", "native"] {
        let r = recant_native(&["test", &file, "--engine", engine], &tmp(), None);
        assert_eq!(r.code, Exit::Ok, "{engine}: {r:?}");
        assert!(r.out.contains("7/7 vectors"), "{engine}: {r:?}");
    }
    let r = recant_native(&["test", &file, "--engine", "both", "--opt"], &tmp(), None);
    assert_eq!(r.code, Exit::Ok, "--opt: {r:?}");
}

fn store(out: &str) -> Vec<u32> {
    let words = out.trim().trim_start_matches('[').trim_end_matches(']');
    words
        .split(", ")
        .map(|w| w.parse().expect("a word"))
        .collect()
}

#[test]
fn arena_release_runs_backward_and_free_stops_at_the_horizon() {
    let file = showcase();
    let set = ["--set", "n1=4", "--set", "n2=3"];
    for engine in ["mir", "emu", "native"] {
        let fwd = run(&file, engine, &set);
        assert_eq!(fwd.code, Exit::Ok, "{engine}: {fwd:?}");
        let words = store(&fwd.out);
        assert_eq!(words[..7], [0, 0, 4, 3, 0, 0, 33], "{engine}: {fwd:?}");
        let text: Vec<String> = words.iter().map(u32::to_string).collect();
        let back = run(&file, engine, &["--store", &text.join(","), "--backward"]);
        assert_eq!(back.code, Exit::Ok, "{engine}: {back:?}");
        let first = store(&back.out);
        assert_eq!(first[..7], [0, 0, 4, 3, 0, 0, 0], "{engine}: {back:?}");
        assert!(first[7..].iter().all(|&w| w == 0), "{engine}: {back:?}");

        for mode in ["mode=1", "mode=2"] {
            let mut args = vec!["--set", mode];
            args.extend(set);
            let fwd = run(&file, engine, &args);
            assert_eq!(fwd.code, Exit::Ok, "{mode} {engine}: {fwd:?}");
            let text: Vec<String> = store(&fwd.out).iter().map(u32::to_string).collect();
            let back = run(&file, engine, &["--store", &text.join(","), "--backward"]);
            assert!(
                back.out.contains("stop SHorizon"),
                "{mode} {engine}: {back:?}"
            );
        }
    }
}

fn erased_bits(file: &str, name: &str) -> u64 {
    let r = recant(&["cost", file, "--summary"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let line = r
        .out
        .lines()
        .find(|l| l.trim_start().starts_with(name))
        .unwrap_or_else(|| panic!("no {name} in {r:?}"));
    let field = line
        .split(' ')
        .find_map(|f| f.strip_prefix("erased_bits="))
        .expect("an erased_bits count");
    field.parse().expect("a count")
}

#[test]
fn arena_cost_prices_free_and_reset_as_erasure_and_release_as_none() {
    let file = showcase();
    let at = "arena::Arena__const_8::";
    assert_eq!(erased_bits(&file, &format!("{at}alloc__ar_n1_b1 ")), 0);
    assert_eq!(erased_bits(&file, &format!("{at}release__ar_n2_b2 ")), 0);
    assert_eq!(erased_bits(&file, &format!("{at}free__ar_n1_b1 ")), 9 * 32);
    assert_eq!(erased_bits(&file, &format!("{at}free__ar_n2_b2 ")), 9 * 32);
    assert_eq!(erased_bits(&file, &format!("{at}reset__ar ")), 9 * 32);
    assert_eq!(erased_bits(&file, "use_blocks "), 0);
}

#[test]
fn arena_release_stops_unless_the_block_is_newest_and_zero() {
    let src = |body: &str| {
        format!(
            "edition \"2027\"\n\nimport \"std/arena.rc\" as arena\n\nar: arena::Arena<4>\n\
             b1: u32\nb2: u32\nb3: u32\nn: u32\n\nfn main() {{\n  cant ar.alloc(&n, &mut b1)\n  \
             cant ar.alloc(&n, &mut b2)\n{body}}}\n"
        )
    };
    let cases = [
        ("older", "  cant ar.release(&n, &mut b1)\n"),
        (
            "dirty",
            "  ar.mem[b2] += 5\n  recant ar.alloc(&n, &mut b2)\n",
        ),
        ("full", "  cant ar.alloc(&n, &mut b3)\n"),
    ];
    for (why, body) in cases {
        let f = Temp::with(&format!("arena-{why}.rc"), &src(body));
        let path = f.path().to_str().expect("utf-8 path");
        for engine in ["mir", "emu", "native"] {
            let r = run(path, engine, &["--set", "n=2"]);
            assert!(r.out.contains("stop SAssert"), "{why} {engine}: {r:?}");
        }
    }
    let ok = src("  cant ar.release(&n, &mut b2)\n  recant ar.alloc(&n, &mut b1)\n");
    let f = Temp::with("arena-ok.rc", &ok);
    let path = f.path().to_str().expect("utf-8 path");
    for engine in ["mir", "emu", "native"] {
        let r = run(path, engine, &["--set", "n=2"]);
        assert_eq!(r.code, Exit::Ok, "{engine}: {r:?}");
        assert_eq!(store(&r.out)[..5], [0, 0, 0, 0, 2], "{engine}: {r:?}");
    }
}

#[test]
fn arena_release_with_a_wrapping_length_stops_before_any_write() {
    let src = "edition \"2027\"\n\nimport \"std/arena.rc\" as arena\n\nar: arena::Arena<8>\n\
               n1: u32\nn2: u32\nb1: u32\nb2: u32\n\nfn main() {\n  cant ar.alloc(&n1, &mut b1)\n  \
               cant ar.release(&n2, &mut b2)\n}\n";
    let f = Temp::with("arena-wrap.rc", src);
    let path = f.path().to_str().expect("utf-8 path");
    let set = ["--set", "n1=3", "--set", "b2=5", "--set", "n2=4294967294"];
    for engine in ["mir", "emu", "native"] {
        let r = run(path, engine, &set);
        assert!(r.out.contains("stop SAssert"), "{engine}: {r:?}");
        if engine == "native" {
            continue;
        }
        let mut args = set.to_vec();
        args.push("--json");
        let r = run(path, engine, &args);
        let at = r.out.find("store_at_stop").expect("a stop store");
        let stop: String = r.out[at..].chars().filter(|c| !c.is_whitespace()).collect();
        assert!(stop.contains("\"ar__top\":3"), "{engine}: {stop}");
        assert!(stop.contains("\"b2\":5"), "{engine}: {stop}");
    }
}

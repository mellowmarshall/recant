//! `energy.lock`'s ratchet (#390) on real programs: a raise of a locked
//! count, in any class, is refused without its declared line and passes
//! with it, even beside a lower count; a lowering passes with none; and
//! `recant-energy-lock ratchet` reads its base and body from a git
//! repository of its own.

use crate::support::Temp;
use recant_cli::energy_lock::{Entry, Lock, judge, parse, parse_under, raises, render};
use recant_cli::energy_programs::{Costed, native};
use recant_mir::cost::CLASSES;
use std::path::Path;
use std::process::Command;

pub const DOT: &str = "spec/lang/examples/dot_product.rc";

pub fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

/// The committed lock.
fn committed() -> Lock {
    let text = std::fs::read_to_string(root().join("energy.lock")).expect("energy.lock");
    let lock = parse(&text).expect("it parses");
    let under = parse_under(&text).expect("its second column parses");
    assert_eq!(render(&lock, &under), text, "the lock is in its own format");
    lock
}

/// dot_product.rc with `edit` applied, as the program of id [`DOT`].
pub fn dot(edit: impl Fn(String) -> String) -> Costed {
    let src = edit(std::fs::read_to_string(root().join(DOT)).expect("the example"));
    let t = Temp::with("dot.rc", &src);
    native(DOT, t.path()).expect("readable").expect("it checks")
}

/// The committed lock with the entries of `c` in place of its program's.
fn with(base: &Lock, c: &Costed) -> Lock {
    let mut head: Lock = base
        .iter()
        .filter(|((p, _), _)| *p != c.id)
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    head.extend(c.entries());
    head
}

#[test]
fn a_raise_is_refused_without_its_declared_line() {
    let base = committed();
    let raised = with(
        &base,
        &dot(|s| s.replacen("  x7 ^= x6;", "  x7 ^= x6;\n  x7 += x0;", 1)),
    );
    let up = raises(&base, &raised);
    assert_eq!(up.len(), 1, "{up:?}");
    assert_eq!(
        (up[0].proc.as_str(), up[0].what.as_str()),
        ("main", "data 7 -> 8, fanouts 13 -> 14")
    );
    // no line, a line under the playbook's section, a line for another
    // procedure: refused
    for body in [
        "Closes #390.\n".to_string(),
        format!("## Contract Intent\n- RAISE energy {DOT} main (the copy adds x0)\n"),
        format!("## Energy Intent\n- RAISE energy {DOT} dot (the copy adds x0)\n"),
    ] {
        let refused = judge(&up, &body);
        assert!(
            refused
                .iter()
                .any(|r| r.contains(&format!("- RAISE energy {DOT} main (why)"))),
            "{body}: {refused:?}"
        );
    }
    let short = format!("## Energy Intent\n- RAISE energy {DOT} main (x0)\n");
    assert!(
        judge(&up, &short)
            .iter()
            .any(|r| r.contains("not a declared raise"))
    );
    for line in [
        format!("- RAISE energy {DOT} main (the copy adds x0)"),
        format!("- RAISE energy {DOT} * (the copy adds x0)"),
    ] {
        let body = format!("Closes #390.\n\n## Energy Intent\n{line}\n\n## Tests\n- ok\n");
        assert_eq!(judge(&up, &body), Vec::<String>::new(), "{line}");
    }
    // a declared line with no raise is refused too
    let none = raises(&base, &base);
    assert!(none.is_empty());
    let stale = format!("## Energy Intent\n- RAISE energy {DOT} main (the copy adds x0)\n");
    assert!(
        judge(&none, &stale)
            .iter()
            .any(|r| r.contains("raises nothing"))
    );
}

#[test]
fn a_lowering_is_free_and_a_new_or_unbounded_procedure_is_a_raise() {
    let base = committed();
    let lowered = with(&base, &dot(|s| s.replacen("  x7 ^= x6;\n", "", 1)));
    assert_eq!(raises(&base, &lowered), Vec::new());
    assert_eq!(judge(&raises(&base, &lowered), ""), Vec::<String>::new());
    let added = with(
        &base,
        &dot(|s| {
            s.replacen(
                "procedure main",
                "procedure extra\n  skip\n\nprocedure main",
                1,
            )
        }),
    );
    let up = raises(&base, &added);
    assert_eq!(up.len(), 1, "{up:?}");
    assert_eq!(
        (up[0].proc.as_str(), up[0].what.as_str()),
        ("extra", "a procedure the base lock does not have")
    );
    let looped = dot(|s| {
        s.replacen(
            "  x7 ^= x6;",
            // a step that is no literal: no loop rule bounds it
            "  from x7 == 0 do\n    x7 += x1\n  loop\n    skip\n  until x7 == x0;\n  x7 ^= x6;",
            1,
        )
    });
    let up = raises(&base, &with(&base, &looped));
    assert_eq!(up.len(), 1, "{up:?}");
    assert!(
        up[0]
            .what
            .starts_with("bounded before, now unbounded: line 19: a loop"),
        "{up:?}"
    );
    // and back: unbounded to bounded is a lowering
    assert_eq!(raises(&with(&base, &looped), &base), Vec::new());
}

/// The committed lock with `f` applied to dot_product.rc main's counts.
fn bumped(base: &Lock, f: impl Fn(&mut [u64; 6])) -> Lock {
    let mut head = base.clone();
    let key = (DOT.to_string(), "main".to_string());
    let Some(Entry::Bounded(e)) = head.get_mut(&key) else {
        panic!("dot_product.rc main is bounded in the lock");
    };
    f(&mut e.0);
    head
}

#[test]
fn a_raise_in_any_class_is_a_raise_even_beside_a_lower_count() {
    let base = committed();
    let Some(Entry::Bounded(was)) = base.get(&(DOT.to_string(), "main".to_string())).cloned()
    else {
        panic!("bounded");
    };
    for (k, class) in CLASSES.iter().enumerate() {
        let up = raises(&base, &bumped(&base, |c| c[k] += 1));
        let what = format!("{class} {} -> {}", was.0[k], was.0[k] + 1);
        assert_eq!(up.len(), 1, "{class}: {up:?}");
        assert_eq!(up[0].what, what);
        assert!(
            judge(&up, "Closes #390.\n")
                .iter()
                .any(|r| r.contains(&what)),
            "{class}"
        );
    }
    // data up, fanouts down: still a raise of data
    let up = raises(
        &base,
        &bumped(&base, |c| {
            c[0] += 1;
            c[2] -= 1;
        }),
    );
    assert_eq!(up.len(), 1, "{up:?}");
    assert_eq!(up[0].what, format!("data {} -> {}", was.0[0], was.0[0] + 1));
    assert_eq!(raises(&base, &bumped(&base, |c| c[2] -= 1)), Vec::new());
}

#[test]
fn fenced_examples_are_not_declarations_and_every_section_counts() {
    let base = committed();
    let up = raises(&base, &bumped(&base, |c| c[0] += 1));
    let fence = format!(
        "## Energy Intent\n```\n- RAISE energy {DOT} main (why)\n- RAISE energy {DOT} nothing (x)\n```\n"
    );
    let refused = judge(&up, &fence);
    assert_eq!(refused.len(), 1, "only the undeclared raise: {refused:?}");
    assert!(refused[0].contains("a raise needs"), "{refused:?}");
    let two = format!(
        "## Energy Intent\n- RAISE energy {DOT} main (the copy adds x0)\n\n## Tests\n- ok\n\n## Energy Intent\n- RAISE energy {DOT} dot (the dot gets a step)\n"
    );
    let both = raises(&base, &{
        let mut h = bumped(&base, |c| c[0] += 1);
        if let Some(Entry::Bounded(e)) = h.get_mut(&(DOT.to_string(), "dot".to_string())) {
            e.0[0] += 1;
        }
        h
    });
    assert_eq!(both.len(), 2);
    assert_eq!(judge(&both, &two), Vec::<String>::new());
}

/// Run `git` in `dir`.
fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs")
        .status
        .success();
    assert!(ok, "git {args:?}");
}

/// Run `recant-energy-lock ratchet` in `dir` with `args` and `env`, with
/// the queue's and the playbook's variables of this process removed.
fn ratchet(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_recant-energy-lock"))
        .arg("ratchet")
        .args(args)
        .current_dir(dir)
        .env_remove("PLAYBOOK_BASE")
        .env_remove("SHIP_QUEUE_BODYFILE")
        .envs(env.iter().copied())
        .output()
        .expect("the binary runs");
    let text =
        String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
    (o.status.success(), text)
}

#[test]
fn the_ratchet_binary_reads_its_base_and_body_from_git() {
    let dir = Temp::new("ratchet-repo");
    let d = dir.path();
    std::fs::create_dir_all(d).expect("a directory");
    git(d, &["init", "-q"]);
    git(d, &["commit", "-q", "--allow-empty", "-m", "no lock"]);
    let lock = std::fs::read_to_string(root().join("energy.lock")).expect("energy.lock");
    std::fs::write(d.join("energy.lock"), &lock).expect("written");
    git(d, &["add", "energy.lock"]);
    git(d, &["commit", "-q", "-m", "the lock"]);
    let was = format!("{DOT} main 7 ");
    assert!(lock.contains(&was));
    std::fs::write(
        d.join("energy.lock"),
        lock.replacen(&was, &format!("{DOT} main 8 "), 1),
    )
    .expect("raised");
    let body = Temp::with(
        "body.md",
        &format!(
            "Closes #390.\n\n## Energy Intent\n- RAISE energy {DOT} main (the copy adds x0)\n"
        ),
    );
    let plain = Temp::with("plain.md", "Closes #390.\n");
    let b = body.path().to_str().expect("UTF-8");
    let p = plain.path().to_str().expect("UTF-8");
    let (ok, out) = ratchet(d, &["--base", "HEAD"], &[]);
    assert!(!ok && out.contains("1 raise(s) and no PR body"), "{out}");
    let (ok, out) = ratchet(d, &["--base", "HEAD", "--pr-body", p], &[]);
    assert!(!ok && out.contains("a raise needs"), "{out}");
    let (ok, out) = ratchet(d, &["--base", "HEAD", "--pr-body", b], &[]);
    assert!(ok, "{out}");
    let (ok, out) = ratchet(
        d,
        &[],
        &[("PLAYBOOK_BASE", "HEAD"), ("SHIP_QUEUE_BODYFILE", b)],
    );
    assert!(ok, "{out}");
    let (ok, out) = ratchet(
        d,
        &["--base", "0123456789abcdef0123456789abcdef01234567"],
        &[],
    );
    assert!(!ok && out.contains("is not a commit"), "{out}");
    let (ok, out) = ratchet(d, &["--base", "HEAD~1"], &[]);
    assert!(ok && out.contains("nothing is locked yet"), "{out}");
    let (ok, out) = ratchet(d, &[], &[]);
    assert!(!ok && out.contains("no base"), "{out}");
    std::fs::remove_dir_all(d).ok();
}

#[test]
fn the_ratchet_reads_the_project_lock_path_from_git() {
    let dir = Temp::new("manifest-ratchet-repo");
    let root = dir.path();
    let project = root.join("project");
    std::fs::create_dir_all(&project).unwrap();
    git(root, &["init", "-q"]);
    std::fs::write(
        project.join("recant.toml"),
        "[package]\nname = 'project'\nversion = '1'\n[energy]\nlock = '../custom.lock'\n",
    )
    .unwrap();
    let original = committed();
    let lock = root.join("custom.lock");
    std::fs::write(&lock, render(&original, &Default::default())).unwrap();
    git(root, &["add", "custom.lock", "project/recant.toml"]);
    git(root, &["commit", "-q", "-m", "project lock"]);
    let raised = bumped(&original, |c| c[0] += 1);
    std::fs::write(&lock, render(&raised, &Default::default())).unwrap();
    let (ok, out) = ratchet(&project, &["--base", "HEAD"], &[]);
    assert!(!ok && out.contains("1 raise(s) and no PR body"), "{out}");
    std::fs::remove_dir_all(root).ok();
}

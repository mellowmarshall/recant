//! `energy.lock`'s ratchet (#390) on real programs: a raise of a locked
//! count, in any class, is refused without its declared line and passes
//! with it, even beside a lower count; a lowering passes with none; and
//! `recant-energy-lock ratchet` reads its base and body from a git
//! repository of its own.

use crate::support::Temp;
use recant_cli::energy_lock::{Entry, Lock, judge, parse, parse_base, parse_under, raises, render};
use recant_cli::energy_programs::{Costed, native};
use recant_mir::cost::{CLASS_COUNT, CLASSES};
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

/// `text` as a lock written before the class `name` was added: no column
/// for it in its columns line or in any line.
fn without_class(text: &str, name: &str) -> String {
    let k = CLASSES.iter().position(|c| *c == name).expect("a class");
    let cut = |counts: &str| {
        let mut ws: Vec<&str> = counts.split(' ').collect();
        ws.remove(k);
        ws.join(" ")
    };
    let line = |l: &str| match l.strip_prefix("# PROGRAM PROCEDURE ") {
        Some(rest) => format!(
            "# PROGRAM PROCEDURE {}",
            rest.replace(&format!(" {name}"), "")
        ),
        None if l.starts_with('#') || l.contains(" unbounded ") => l.to_string(),
        None => {
            let mut w = l.splitn(3, ' ');
            let (p, q, rest) = (w.next().unwrap(), w.next().unwrap(), w.next().unwrap());
            let rest = match rest.split_once(" contract ") {
                Some((g, u)) => format!("{} contract {}", cut(g), cut(u)),
                None => cut(rest),
            };
            format!("{p} {q} {rest}")
        }
    };
    text.lines().map(|l| line(l) + "\n").collect()
}

#[test]
fn a_base_lock_written_before_a_class_reads_it_as_0() {
    let text = std::fs::read_to_string(root().join("energy.lock")).expect("energy.lock");
    let old = without_class(&text, "io");
    assert!(old.contains("memory control [contract data"), "{old}");
    assert_eq!(parse_base(&old), parse(&text));
    assert_eq!(raises(&parse_base(&old).unwrap(), &committed()), Vec::new());
    let renamed = old.replacen(" control ", " cycles ", 1);
    assert!(
        parse_base(&renamed)
            .unwrap_err()
            .contains("no class `cycles`")
    );
    for refused in [parse(&old).map(|_| ()), parse_under(&old).map(|_| ())] {
        let e = refused.unwrap_err();
        assert!(
            e.contains("the columns line does not name class `io`"),
            "{e}"
        );
    }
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
fn bumped(base: &Lock, f: impl Fn(&mut [u64; CLASS_COUNT])) -> Lock {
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
fn the_ratchet_refuses_a_head_lock_that_names_too_few_classes() {
    let dir = Temp::new("ratchet-columns-repo");
    let d = dir.path();
    std::fs::create_dir_all(d).expect("a directory");
    git(d, &["init", "-q"]);
    let text = std::fs::read_to_string(root().join("energy.lock")).expect("energy.lock");
    let io = CLASSES.iter().position(|c| *c == "io").expect("io");
    let base = bumped(&committed(), |c| c[io] = 3);
    let under = parse_under(&text).expect("the second column");
    std::fs::write(d.join("energy.lock"), render(&base, &under)).expect("the base");
    git(d, &["add", "energy.lock"]);
    git(d, &["commit", "-q", "-m", "a base with io 3"]);
    let one_class = "# PROGRAM PROCEDURE data [contract data] | unbounded REASON\np main 1\n";
    for (head, class) in [
        (one_class.to_string(), "erased_bits"),
        (without_class(&text, "io"), "io"),
    ] {
        std::fs::write(d.join("energy.lock"), head).expect("the head");
        let (ok, out) = ratchet(d, &["--base", "HEAD"], &[]);
        let want = format!("the columns line does not name class `{class}`");
        assert!(
            !ok && out.contains(&want) && !out.contains("raise(s)"),
            "{out}"
        );
    }
    std::fs::write(d.join("energy.lock"), &text).expect("the committed lock");
    let (ok, out) = ratchet(d, &["--base", "HEAD"], &[]);
    assert!(ok && out.contains("0 raise(s)"), "{out}");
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

const LOCK_PROJECT_MANIFEST: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n[dependencies]\npkg = { path = \"vendor\" }\n\n[test]\nroots = [\"src\"]\n";
const LOCK_VENDOR_LEAF: &str = "edition \"2027\"\nconst fn step() -> u32 { 1 }\n";
const LOCK_VENDOR_LIB: &str = "edition \"2027\"\nimport \"leaf.rc\" as leaf\nstruct Boxed { v: u32 }\nconst STEP: u32 = leaf::step()\n";

#[test]
fn energy_lock_enforces_in_source_budgets_with_imports_from_subdirectory() {
    let dir = crate::lint_uncompute::TempDir::new("energy-lock-subdir-budget");
    let root = dir.path();
    let sub = root.join("sub");
    std::fs::create_dir_all(root.join("src")).expect("src dir");
    std::fs::create_dir_all(root.join("vendor")).expect("vendor dir");
    std::fs::create_dir_all(&sub).expect("sub dir");
    std::fs::write(root.join("recant.toml"), LOCK_PROJECT_MANIFEST).expect("manifest");
    std::fs::write(root.join("vendor/leaf.rc"), LOCK_VENDOR_LEAF).expect("leaf");
    std::fs::write(root.join("vendor/lib.rc"), LOCK_VENDOR_LIB).expect("lib");
    let over = "edition \"2027\"\nimport \"../vendor/lib.rc\" as pkg\nb: pkg::Boxed\n#[budget(data <= 0)]\nfn main() {\n  b.v += pkg::STEP\n}\n";
    std::fs::write(root.join("src/main.rc"), over).expect("main");

    let refused = Command::new(env!("CARGO_BIN_EXE_recant-energy-lock"))
        .current_dir(&sub)
        .output()
        .expect("recant-energy-lock runs");
    let err = String::from_utf8_lossy(&refused.stderr);
    assert!(
        !refused.status.success(),
        "expected budget refusal from subdir: out={} err={err}",
        String::from_utf8_lossy(&refused.stdout)
    );
    assert!(
        err.contains("R-NRG-003") && err.contains("src/main.rc:4"),
        "missing R-NRG-003 diagnostic from subdir: {err}"
    );

    let refused_check = Command::new(env!("CARGO_BIN_EXE_recant-energy-lock"))
        .arg("--check")
        .current_dir(&sub)
        .output()
        .expect("recant-energy-lock --check runs");
    let check_err = String::from_utf8_lossy(&refused_check.stderr);
    assert!(
        !refused_check.status.success(),
        "expected --check budget refusal from subdir: out={} err={check_err}",
        String::from_utf8_lossy(&refused_check.stdout)
    );
    assert!(
        check_err.contains("R-NRG-003") && check_err.contains("src/main.rc:4"),
        "missing R-NRG-003 diagnostic on --check from subdir: {check_err}"
    );

    let ok_src = over.replace("data <= 0", "data <= 20");
    std::fs::write(root.join("src/main.rc"), ok_src).expect("relaxed main");
    let generated = Command::new(env!("CARGO_BIN_EXE_recant-energy-lock"))
        .current_dir(&sub)
        .output()
        .expect("recant-energy-lock generate");
    assert!(
        generated.status.success(),
        "out={} err={}",
        String::from_utf8_lossy(&generated.stdout),
        String::from_utf8_lossy(&generated.stderr)
    );
    let check = Command::new(env!("CARGO_BIN_EXE_recant-energy-lock"))
        .arg("--check")
        .current_dir(&sub)
        .output()
        .expect("recant-energy-lock check");
    assert!(
        check.status.success(),
        "out={} err={}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
    let lock_text = std::fs::read_to_string(root.join("energy.lock")).expect("energy.lock");
    assert!(lock_text.contains("src/main.rc"), "{lock_text}");
}

#[cfg(unix)]
fn mkfifo(path: &Path) {
    let status = Command::new("mkfifo")
        .arg(path)
        .status()
        .expect("mkfifo runs");
    assert!(status.success(), "mkfifo failed for {}", path.display());
}

#[cfg(unix)]
fn write_fifo_bounded(
    fifo: &Path,
    data: &[u8],
    child: &mut std::process::Child,
) -> Result<(), String> {
    use std::io::Write;
    use std::sync::mpsc;
    use std::time::Duration;

    let path = fifo.to_path_buf();
    let payload = data.to_vec();
    let (tx, rx) = mpsc::channel();
    let handle = std::thread::spawn(recant_meter::carry(move || {
        let res = (|| -> std::io::Result<()> {
            let mut file = std::fs::OpenOptions::new().write(true).open(&path)?;
            file.write_all(&payload)?;
            Ok(())
        })();
        let _ = tx.send(res.map_err(|e| e.to_string()));
    }));
    match rx.recv_timeout(Duration::from_secs(5)) {
        Ok(res) => {
            let _ = handle.join();
            res
        }
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            let _drain = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(fifo);
            let _ = handle.join();
            Err(format!("timed out feeding FIFO {}", fifo.display()))
        }
    }
}

#[cfg(unix)]
fn wait_output_bounded(mut child: std::process::Child) -> Result<std::process::Output, String> {
    use std::io::Read;
    use std::time::{Duration, Instant};

    let stdout_pipe = child.stdout.take().expect("piped stdout");
    let stderr_pipe = child.stderr.take().expect("piped stderr");
    let out_reader = std::thread::spawn(recant_meter::carry(move || {
        let mut buf = Vec::new();
        let mut pipe = stdout_pipe;
        let _ = pipe.read_to_end(&mut buf);
        buf
    }));
    let err_reader = std::thread::spawn(recant_meter::carry(move || {
        let mut buf = Vec::new();
        let mut pipe = stderr_pipe;
        let _ = pipe.read_to_end(&mut buf);
        buf
    }));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = out_reader.join().unwrap_or_default();
                let stderr = err_reader.join().unwrap_or_default();
                return Ok(std::process::Output {
                    status,
                    stdout,
                    stderr,
                });
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_reader.join();
                let _ = err_reader.join();
                return Err("timed out waiting for child process".into());
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_reader.join();
                let _ = err_reader.join();
                return Err(format!("wait failed: {e}"));
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn energy_lock_fifo_probes_open_manifest_and_shared_imports_once() {
    use std::process::Stdio;

    let prog = "edition \"2027\"\nimport \"pkg/lib.rc\" as pkg\nb: pkg::Boxed\n#[budget(data <= 20)]\nfn main() {\n  b.v += pkg::STEP\n}\n";
    let dir = crate::lint_uncompute::TempDir::new("energy-lock-fifo-valid");
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).expect("src");
    std::fs::create_dir_all(root.join("vendor")).expect("vendor");
    std::fs::write(root.join("src/a.rc"), prog).expect("a.rc");
    std::fs::write(root.join("src/b.rc"), prog).expect("b.rc");
    let m_fifo = root.join("recant.toml");
    mkfifo(&m_fifo);
    let lib_fifo = root.join("vendor/lib.rc");
    mkfifo(&lib_fifo);
    let leaf_fifo = root.join("vendor/leaf.rc");
    mkfifo(&leaf_fifo);

    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-energy-lock"))
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn recant-energy-lock");

    write_fifo_bounded(&m_fifo, LOCK_PROJECT_MANIFEST.as_bytes(), &mut child)
        .expect("feed manifest FIFO once");
    std::fs::remove_file(&m_fifo).expect("remove manifest FIFO");
    std::fs::write(&m_fifo, "[broken]\n").expect("replace manifest with malformed file");

    write_fifo_bounded(&lib_fifo, LOCK_VENDOR_LIB.as_bytes(), &mut child)
        .expect("feed lib FIFO once");
    std::fs::remove_file(&lib_fifo).expect("remove lib FIFO");
    std::fs::write(&lib_fifo, "broken syntax").expect("replace lib with invalid syntax");

    write_fifo_bounded(&leaf_fifo, LOCK_VENDOR_LEAF.as_bytes(), &mut child)
        .expect("feed leaf FIFO once");

    let out = wait_output_bounded(child).expect("wait recant-energy-lock");
    assert!(
        out.status.success(),
        "out={} err={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let lock_text = std::fs::read_to_string(root.join("energy.lock")).expect("energy.lock");
    assert!(
        lock_text.contains("src/a.rc") && lock_text.contains("src/b.rc"),
        "{lock_text}"
    );

    let bad_dir = crate::lint_uncompute::TempDir::new("energy-lock-fifo-bad-vendor");
    let bad_root = bad_dir.path();
    std::fs::create_dir_all(bad_root.join("src")).expect("src");
    std::fs::create_dir_all(bad_root.join("vendor")).expect("vendor");
    std::fs::write(bad_root.join("recant.toml"), LOCK_PROJECT_MANIFEST).expect("manifest");
    std::fs::write(bad_root.join("vendor/leaf.rc"), LOCK_VENDOR_LEAF).expect("leaf");
    std::fs::write(bad_root.join("vendor/lib.rc"), LOCK_VENDOR_LIB).expect("lib");
    std::fs::write(bad_root.join("src/a.rc"), prog).expect("a.rc");
    std::fs::write(bad_root.join("src/b.rc"), prog).expect("b.rc");
    let vendor_fifo = bad_root.join("vendor/recant.toml");
    mkfifo(&vendor_fifo);

    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-energy-lock"))
        .current_dir(bad_root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn recant-energy-lock bad vendor");

    write_fifo_bounded(&vendor_fifo, b"[broken]\n", &mut child)
        .expect("feed bad vendor manifest FIFO once");
    let out = wait_output_bounded(child).expect("wait recant-energy-lock bad vendor");
    assert!(
        out.status.success(),
        "out={} err={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let bad_lock = std::fs::read_to_string(bad_root.join("energy.lock")).expect("energy.lock");
    assert!(
        !bad_lock.contains("src/a.rc") && !bad_lock.contains("src/b.rc"),
        "{bad_lock}"
    );

    let sym_dir = crate::lint_uncompute::TempDir::new("energy-lock-fifo-retarget-symlink");
    let sym_root = sym_dir.path();
    std::fs::create_dir_all(sym_root.join("src")).expect("src");
    std::fs::create_dir_all(sym_root.join("vendor")).expect("vendor");
    std::fs::write(sym_root.join("recant.toml"), LOCK_PROJECT_MANIFEST).expect("manifest");
    let lib_fifo = sym_root.join("vendor/lib.rc");
    mkfifo(&lib_fifo);
    let leaf_fifo = sym_root.join("vendor/leaf.rc");
    mkfifo(&leaf_fifo);
    let link_path = sym_root.join("src/link.rc");
    std::os::unix::fs::symlink(&lib_fifo, &link_path).expect("create initial symlink");
    let a_src = "edition \"2027\"\nimport \"link.rc\" as pkg\nb: pkg::Boxed\nfn main() {\n  b.v += pkg::STEP\n}\n";
    let b_over = "edition \"2027\"\nx: u32\n#[budget(data <= 0)]\nfn main() {\n  x += 1\n}\n";
    std::fs::write(sym_root.join("src/a.rc"), a_src).expect("a.rc");
    std::fs::write(sym_root.join("src/b.rc"), b_over).expect("b.rc");

    let mut child = Command::new(env!("CARGO_BIN_EXE_recant-energy-lock"))
        .current_dir(sym_root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn recant-energy-lock retarget test");

    let retarget_lib = "edition \"2027\"\nimport \"../vendor/leaf.rc\" as leaf\nstruct Boxed { v: u32 }\nconst STEP: u32 = leaf::step()\n";
    write_fifo_bounded(&lib_fifo, retarget_lib.as_bytes(), &mut child)
        .expect("feed lib FIFO through initial symlink");

    std::fs::remove_file(&link_path).expect("remove initial symlink");
    std::os::unix::fs::symlink(sym_root.join("src/b.rc"), &link_path)
        .expect("retarget symlink to src/b.rc");

    write_fifo_bounded(&leaf_fifo, LOCK_VENDOR_LEAF.as_bytes(), &mut child)
        .expect("feed leaf FIFO once");
    let out = wait_output_bounded(child).expect("wait recant-energy-lock retarget");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && stderr.contains("R-NRG-003") && stderr.contains("src/b.rc:3"),
        "retargeted symlink poisoned src/b.rc: status={:?} err={stderr}",
        out.status
    );
    let sym_lock = std::fs::read_to_string(sym_root.join("energy.lock")).expect("energy.lock");
    assert!(
        sym_lock.contains("src/a.rc") && sym_lock.contains("src/b.rc"),
        "{sym_lock}"
    );
}

#[test]
fn energy_lock_keeps_untraversable_and_valid_import_keys_distinct() {
    let invalid_first_dir = crate::lint_uncompute::TempDir::new("energy-lock-invalid-first");
    let root = invalid_first_dir.path();
    std::fs::create_dir_all(root.join("src")).expect("src");
    std::fs::create_dir_all(root.join("vendor")).expect("vendor");
    std::fs::write(root.join("recant.toml"), LOCK_PROJECT_MANIFEST).expect("manifest");
    std::fs::write(root.join("vendor/leaf.rc"), LOCK_VENDOR_LEAF).expect("leaf");
    std::fs::write(root.join("vendor/lib.rc"), LOCK_VENDOR_LIB).expect("lib");
    std::fs::write(
        root.join("src/a.rc"),
        "edition \"2027\"\nimport \"./missing/../../vendor/lib.rc\" as pkg\nb: pkg::Boxed\nfn main() {\n  b.v += pkg::STEP\n}\n",
    )
    .expect("a.rc");
    std::fs::write(
        root.join("src/b.rc"),
        "edition \"2027\"\nimport \"../vendor/lib.rc\" as pkg\nb: pkg::Boxed\n#[budget(data <= 0)]\nfn main() {\n  b.v += pkg::STEP\n}\n",
    )
    .expect("b.rc");

    let generated = Command::new(env!("CARGO_BIN_EXE_recant-energy-lock"))
        .current_dir(root)
        .output()
        .expect("recant-energy-lock generate");
    let gen_err = String::from_utf8_lossy(&generated.stderr);
    assert!(
        !generated.status.success()
            && gen_err.contains("R-NRG-003")
            && gen_err.contains("src/b.rc:4"),
        "invalid-first generate hid src/b.rc budget: out={} err={gen_err}",
        String::from_utf8_lossy(&generated.stdout)
    );
    let lock_text = std::fs::read_to_string(root.join("energy.lock")).expect("energy.lock");
    assert!(
        !lock_text.contains("src/a.rc") && lock_text.contains("src/b.rc"),
        "{lock_text}"
    );
    let check = Command::new(env!("CARGO_BIN_EXE_recant-energy-lock"))
        .arg("--check")
        .current_dir(root)
        .output()
        .expect("recant-energy-lock check");
    let check_err = String::from_utf8_lossy(&check.stderr);
    assert!(
        !check.status.success()
            && check_err.contains("R-NRG-003")
            && check_err.contains("src/b.rc:4"),
        "invalid-first check hid src/b.rc budget: out={} err={check_err}",
        String::from_utf8_lossy(&check.stdout)
    );

    let valid_first_dir = crate::lint_uncompute::TempDir::new("energy-lock-valid-first");
    let vroot = valid_first_dir.path();
    std::fs::create_dir_all(vroot.join("src")).expect("src");
    std::fs::create_dir_all(vroot.join("vendor")).expect("vendor");
    std::fs::write(vroot.join("recant.toml"), LOCK_PROJECT_MANIFEST).expect("manifest");
    std::fs::write(vroot.join("vendor/leaf.rc"), LOCK_VENDOR_LEAF).expect("leaf");
    std::fs::write(vroot.join("vendor/lib.rc"), LOCK_VENDOR_LIB).expect("lib");
    std::fs::write(vroot.join("src/regular.txt"), "not a dir\n").expect("regular file");
    std::fs::write(
        vroot.join("src/a.rc"),
        "edition \"2027\"\nimport \"../vendor/lib.rc\" as pkg\nb: pkg::Boxed\n#[budget(data <= 20)]\nfn main() {\n  b.v += pkg::STEP\n}\n",
    )
    .expect("a.rc");
    std::fs::write(
        vroot.join("src/b.rc"),
        "edition \"2027\"\nimport \"./missing/../../vendor/lib.rc\" as pkg\nb: pkg::Boxed\nfn main() {\n  b.v += pkg::STEP\n}\n",
    )
    .expect("b.rc");
    std::fs::write(
        vroot.join("src/c.rc"),
        "edition \"2027\"\nimport \"./regular.txt/../../vendor/lib.rc\" as pkg\nb: pkg::Boxed\nfn main() {\n  b.v += pkg::STEP\n}\n",
    )
    .expect("c.rc");
    std::fs::write(
        vroot.join("src/d.rc"),
        "edition \"2027\"\nimport \"../vendor/lib.rc/.\" as pkg\nb: pkg::Boxed\nfn main() {\n  b.v += pkg::STEP\n}\n",
    )
    .expect("d.rc");

    let vgen = Command::new(env!("CARGO_BIN_EXE_recant-energy-lock"))
        .current_dir(vroot)
        .output()
        .expect("recant-energy-lock valid-first");
    assert!(
        vgen.status.success(),
        "valid-first failed: out={} err={}",
        String::from_utf8_lossy(&vgen.stdout),
        String::from_utf8_lossy(&vgen.stderr)
    );
    let vlock = std::fs::read_to_string(vroot.join("energy.lock")).expect("energy.lock");
    assert!(
        vlock.contains("src/a.rc")
            && !vlock.contains("src/b.rc")
            && !vlock.contains("src/c.rc")
            && !vlock.contains("src/d.rc"),
        "valid-first accepted invalid imports: {vlock}"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        struct RestoreMode(std::path::PathBuf);
        impl Drop for RestoreMode {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            }
        }

        let perm_dir = crate::lint_uncompute::TempDir::new("energy-lock-unsearchable-dir");
        let proot = perm_dir.path();
        std::fs::create_dir_all(proot.join("src")).expect("src dir");
        std::fs::create_dir_all(proot.join("locked")).expect("locked dir");
        std::fs::create_dir_all(proot.join("vendor")).expect("vendor");
        std::fs::write(proot.join("recant.toml"), LOCK_PROJECT_MANIFEST).expect("manifest");
        std::fs::write(proot.join("vendor/leaf.rc"), LOCK_VENDOR_LEAF).expect("leaf");
        std::fs::write(proot.join("vendor/lib.rc"), LOCK_VENDOR_LIB).expect("lib");
        std::fs::write(
            proot.join("src/a.rc"),
            "edition \"2027\"\nimport \"../locked/../vendor/lib.rc\" as pkg\nb: pkg::Boxed\nfn main() {\n  b.v += pkg::STEP\n}\n",
        )
        .expect("a.rc");
        std::fs::write(
            proot.join("src/b.rc"),
            "edition \"2027\"\nimport \"../vendor/lib.rc\" as pkg\nb: pkg::Boxed\n#[budget(data <= 0)]\nfn main() {\n  b.v += pkg::STEP\n}\n",
        )
        .expect("b.rc");
        let locked = proot.join("locked");
        let _restore = RestoreMode(locked.clone());
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000))
            .expect("chmod 000");

        if std::fs::read_to_string(proot.join("locked/../vendor/lib.rc"))
            .is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
        {
            let pgen = Command::new(env!("CARGO_BIN_EXE_recant-energy-lock"))
                .current_dir(proot)
                .output()
                .expect("recant-energy-lock unsearchable invalid-first");
            let perr = String::from_utf8_lossy(&pgen.stderr);
            assert!(
                !pgen.status.success() && perr.contains("R-NRG-003") && perr.contains("src/b.rc:4"),
                "unsearchable invalid-first hid src/b.rc: out={} err={perr}",
                String::from_utf8_lossy(&pgen.stdout)
            );
            let plock = std::fs::read_to_string(proot.join("energy.lock")).expect("energy.lock");
            assert!(
                !plock.contains("src/a.rc") && plock.contains("src/b.rc"),
                "{plock}"
            );

            std::fs::write(
                proot.join("src/a.rc"),
                "edition \"2027\"\nimport \"../vendor/lib.rc\" as pkg\nb: pkg::Boxed\n#[budget(data <= 20)]\nfn main() {\n  b.v += pkg::STEP\n}\n",
            )
            .expect("a.rc valid");
            std::fs::write(
                proot.join("src/b.rc"),
                "edition \"2027\"\nimport \"../locked/../vendor/lib.rc\" as pkg\nb: pkg::Boxed\nfn main() {\n  b.v += pkg::STEP\n}\n",
            )
            .expect("b.rc invalid");
            let pvgen = Command::new(env!("CARGO_BIN_EXE_recant-energy-lock"))
                .current_dir(proot)
                .output()
                .expect("recant-energy-lock unsearchable valid-first");
            assert!(
                pvgen.status.success(),
                "unsearchable valid-first failed: out={} err={}",
                String::from_utf8_lossy(&pvgen.stdout),
                String::from_utf8_lossy(&pvgen.stderr)
            );
            let pvlock = std::fs::read_to_string(proot.join("energy.lock")).expect("energy.lock");
            assert!(
                pvlock.contains("src/a.rc") && !pvlock.contains("src/b.rc"),
                "unsearchable valid-first accepted src/b.rc: {pvlock}"
            );
        }
    }
}

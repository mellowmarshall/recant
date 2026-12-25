use crate::support::{Temp, wait_bounded};
use recant_cli::exit::Exit;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub(crate) const CLEAN_2027: &str = "edition \"2027\"\nx: u32\nfn main() { x += 1 }\n";
pub(crate) const PARAMS_1MHZ: &str =
    include_str!("../../../recant-energy/params/stage2_1mhz.params");
const PKG_MAN: &str = "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2027\"\n\n\
                       [dependencies]\npkg = { path = \"vendor\" }\n";
const HELPER: &str = "//! Helper.\nedition \"2027\"\n/// Step.\nconst STEP: u32 = 2\n";

pub(crate) struct Tree(pub(crate) PathBuf);

impl Tree {
    pub(crate) fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("rc-stdin-{}-{id}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).expect("scratch dir");
        Self(p)
    }

    pub(crate) fn p(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }

    pub(crate) fn w(&self, rel: &str, src: &str) {
        let f = self.p(rel);
        fs::create_dir_all(f.parent().expect("parent")).expect("dir");
        fs::write(f, src).expect("write fixture");
    }

    pub(crate) fn put(&self, files: &[(&str, &str)]) {
        files.iter().for_each(|&(k, v)| self.w(k, v));
    }

    pub(crate) fn read(&self, name: &str) -> String {
        fs::read_to_string(self.p(name)).expect("read fixture")
    }

    pub(crate) fn env(&self, args: &[&str], input: Option<&[u8]>, envs: &[(&str, &Path)]) -> Res {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_recant"));
        cmd.current_dir(&self.0).args(args);
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        for &(k, v) in envs {
            cmd.env(k, v);
        }
        let (c, held, lim) = match input {
            Some([]) => (cmd.stdin(Stdio::null()).spawn().expect("run"), None, 30),
            Some(b) => {
                let src = Temp::new("stdin-in");
                fs::write(src.path(), b).expect("stdin");
                cmd.stdin(fs::File::open(src.path()).expect("open"));
                (cmd.spawn().expect("run"), None, 30)
            }
            None => {
                let mut c = cmd.stdin(Stdio::piped()).spawn().expect("run");
                let h = c.stdin.take().expect("pipe");
                (c, Some(h), 5)
            }
        };
        let o = wait_bounded(c, Duration::from_secs(lim)).expect("wait");
        drop(held);
        Res::from_out(o)
    }

    pub(crate) fn in_(&self, args: &str, input: Option<&[u8]>) -> Res {
        self.env(&args.split_whitespace().collect::<Vec<_>>(), input, &[])
    }

    pub(crate) fn run(&self, args: &str, input: &str) -> Res {
        self.in_(args, Some(input.as_bytes()))
    }

    #[track_caller]
    pub(crate) fn ok(&self, args: &str, input: &str) -> String {
        self.run(args, input).ok().to_owned()
    }

    pub(crate) fn go(&self, args: &str) -> Res {
        self.run(args, "")
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        #[cfg(unix)]
        unix::writable(&self.0);
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) struct Res {
    pub(crate) code: Option<i32>,
    pub(crate) out: String,
    pub(crate) err: String,
}

impl Res {
    fn from_out(o: Output) -> Self {
        Self {
            code: o.status.code(),
            out: String::from_utf8_lossy(&o.stdout).into_owned(),
            err: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    }

    #[track_caller]
    pub(crate) fn ok(&self) -> &str {
        assert_eq!(self.code, Some(Exit::Ok as i32), "{}", self.err);
        assert_eq!(self.err, "", "{}", self.out);
        &self.out
    }

    #[track_caller]
    pub(crate) fn says(&self, exit: Exit, prefix: &str) {
        assert_eq!(self.code, Some(exit as i32), "{}", self.err);
        assert_eq!(self.out, "", "{}", self.err);
        assert!(self.err.starts_with(prefix), "{prefix}: {}", self.err);
    }
}

fn doc_mod(vec: &str, imp: &str, expr: &str) -> String {
    format!(
        "// run: {vec}\n//! M.\nedition \"2027\"\nimport \"{imp}\" as p\n\
         /// X.\nx: u32\n/// M.\nfn main() {{ x += {expr} }}\n"
    )
}

fn imp_prog(imp: &str) -> String {
    format!("edition \"2027\"\nimport \"{imp}\" as p\nx: u32\nfn main() {{ x += p::STEP }}\n")
}

#[test]
fn doc_cache_virtual_and_symlink_hygiene() {
    let mk = |imp: &str| doc_mod("[1] -> [3]", imp, "p::STEP");
    let has_imp = |r: &Res| r.out.contains("R-WF-025") || r.err.contains("R-WF-025");
    let t = Tree::new("doc-virt");
    t.put(&[("helper.rc", HELPER), ("regular.rc", HELPER)]);
    t.w("recant.toml", PKG_MAN);
    fs::create_dir_all(t.p("vendor")).expect("vendor");
    let imps = "a.rc=helper.rc|pkg_dot.rc=pkg/lib.rc/.|pkg_slash.rc=pkg/lib.rc/\
                |alias_ok.rc=./alias/helper.rc|bad_up.rc=./alias/../helper.rc\
                |bad_perm.rc=./locked/../helper.rc|sym_dot.rc=./link_dot.rc\
                |sym_slash.rc=./link_slash.rc";
    for pair in imps.split('|') {
        let (f, imp) = pair.split_once('=').expect("pair");
        t.w(f, &mk(imp));
    }
    for sub in ["doc", "test"] {
        let virt = format!("{sub} --json a.rc - --stdin-filepath dir/new/v.rc");
        t.ok(&virt, &mk("../../helper.rc"));
        let bads = "../../missing/../helper.rc ../../regular.rc/../helper.rc ../../helper.rc/.";
        for bad in bads.split_whitespace() {
            assert!(has_imp(&t.run(&virt, &mk(bad))));
        }
        for bad in ["pkg_dot.rc", "pkg_slash.rc"] {
            let cmd = format!("{sub} --json {bad} - --stdin-filepath vendor/lib.rc");
            assert!(has_imp(&t.run(&cmd, HELPER)));
        }
    }
    let ov = doc_mod("[1] -> [5]", "helper.rc", "p::STEP");
    t.put(&[("a_ov.rc", &ov), ("bad/a.rc", CLEAN_2027)]);
    t.w("bad/recant.toml", "[unknown]\n");
    let ko_c = "test -x --json a_ov.rc bad/a.rc - --stdin-filepath helper.rc";
    let ko = t.run(ko_c, &HELPER.replace("= 2", "= 4"));
    let ok_r = "\"path\":\"a_ov.rc\",\"kind\":\"program\",\"passed\":true";
    let bad_r = "\"path\":\"bad/a.rc\",\"kind\":\"program\",\"passed\":false";
    assert_eq!(ko.code, Some(Exit::Diagnostics as i32));
    assert!(ko.out.contains(ok_r) && ko.out.contains(bad_r) && ko.out.contains("unknown table"));
    for tail in ["-", "- --stdin-filepath helper.rc"] {
        let lc = format!("test --list --filter a.rc --json a.rc {tail}");
        let lf = t.in_(&lc, None);
        assert!(lf.ok().contains("\"files_total\":1") && lf.out.contains("\"path\":\"a.rc\""));
    }
    #[cfg(unix)]
    unix::doc_symlinks(&t, has_imp);
}

#[test]
fn lint_cache_invalidates_rewritten_dependency_and_single_open() {
    let dep = "edition \"2027\"\nfn step(x: &mut u32) {\n  \
               local tmp: u32 = 0 {\n    x += 1\n  } delocal tmp = 0\n}\n";
    let inv = |tag: &str, imp: &str, df: &str, man: bool, abs: bool| {
        let t = Tree::new(tag);
        let c0 = format!(
            "edition \"2027\"\nimport \"{imp}\" as dep\nx: u32\n\
             fn main() {{\n  x += 0\n  cant dep::step(&mut x)\n}}\n"
        );
        let cz = format!("{c0}// run: [1] -> [2]\n");
        t.put(&[("0.rc", &c0), (df, dep), ("z.rc", &cz)]);
        if man {
            t.w("recant.toml", PKG_MAN);
        }
        #[cfg(unix)]
        if imp == "l.rc" {
            std::os::unix::fs::symlink(t.p(df), t.p("l.rc")).expect("sym");
        }
        let p = format!("{}/", t.0.display());
        let d = if abs { p.as_str() } else { "" };
        t.go(&format!("lint --fix {d}0.rc {d}{df} {d}z.rc")).ok();
        assert!(!t.read(df).contains("local tmp") && !t.read("z.rc").contains("x += 0"));
    };
    inv("lint-rel", "d.rc", "d.rc", false, false);
    inv("lint-abs", "d.rc", "d.rc", false, true);
    inv("lint-pkg", "pkg/d.rc", "vendor/d.rc", true, false);
    #[cfg(unix)]
    {
        inv("lint-sym", "l.rc", "d.rc", false, false);
        unix::lint_fifo_guards();
    }
}

#[test]
fn lint_cache_untraversable_keys_and_symlink_hygiene() {
    let ok = "edition \"2027\"\nimport \"../v/h.rc\" as H\nx: u32\n\
              fn main() {\n  x += H::STEP\n  x += 0\n}\n";
    let t = Tree::new("lint-keys");
    t.put(&[("v/h.rc", HELPER), ("s/z.rc", ok)]);
    let specs = "s/m.rc=./missing/../../v/h.rc|s/d.rc=../v/h.rc/.|s/l.rc=../locked/../v/h.rc";
    for pair in specs.split('|') {
        let (f, p) = pair.split_once('=').expect("pair");
        t.w(f, &imp_prog(p));
    }
    for bad in ["s/m.rc", "s/d.rc"] {
        let r = t.go(&format!("lint {bad} s/z.rc"));
        assert!(r.err.contains("R-WF-025") && r.out.contains("s/z.rc:6:3: LINT-007"));
    }
    #[cfg(unix)]
    unix::lint_vanish_and_drop(t);
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::process::Child;

    const V_LEAF: &str = "//! L.\nedition \"2027\"\n/// S.\nconst fn step() -> u32 { 1 }\n";
    const V_LIB: &str = "//! L.\nedition \"2027\"\nimport \"leaf.rc\" as leaf\n\
                         /// B.\nstruct Boxed { v: u32 }\n/// S.\nconst STEP: u32 = leaf::step()\n";

    pub(super) fn writable(p: &Path) {
        if let Ok(m) = fs::symlink_metadata(p)
            && !m.file_type().is_symlink()
        {
            let mode = if m.is_dir() { 0o755 } else { 0o644 };
            let _ = fs::set_permissions(p, fs::Permissions::from_mode(mode));
            if m.is_dir()
                && let Ok(es) = fs::read_dir(p)
            {
                es.flatten().for_each(|e| writable(&e.path()));
            }
        }
    }

    fn fifo(t: &Tree, rel: &str) -> PathBuf {
        let p = t.p(rel);
        fs::create_dir_all(p.parent().expect("p")).expect("d");
        let st = Command::new("mkfifo").arg(&p).status();
        assert!(st.expect("mkfifo").success());
        p
    }

    fn lock_dir(dir: &Path, probe: &str) -> bool {
        let l = dir.join("locked");
        fs::create_dir_all(&l).expect("locked");
        fs::set_permissions(&l, fs::Permissions::from_mode(0o000)).expect("chmod");
        fs::read_to_string(dir.join(probe)).is_err()
    }

    fn write_fifo(fifo: &Path, data: &[u8], child: &mut Child) {
        let (p, buf) = (fifo.to_path_buf(), data.to_vec());
        let (tx, rx) = std::sync::mpsc::channel();
        let h = std::thread::spawn(recant_meter::carry(move || {
            let f = fs::OpenOptions::new().write(true).open(&p);
            let _ = tx.send(f.and_then(|mut w| w.write_all(&buf)).ok());
        }));
        let got = rx.recv_timeout(Duration::from_secs(5));
        let _d = got.is_err().then(|| {
            let _ = (child.kill(), child.wait());
            fs::OpenOptions::new().read(true).write(true).open(fifo)
        });
        let _ = h.join();
        assert!(got.expect("FIFO timeout").is_some(), "feed FIFO");
    }

    fn feed_poison(fifo: &Path, good: &[u8], poison: &[u8], child: &mut Child) {
        write_fifo(fifo, good, child);
        fs::remove_file(fifo).expect("rm FIFO");
        fs::write(fifo, poison).expect("poison");
    }

    fn pipe_in(child: &mut Child, data: &[u8]) {
        child.stdin.take().expect("in").write_all(data).expect("w");
    }

    fn start(dir: &Path, args: &str, piped: bool) -> Child {
        let mut c = Command::new(env!("CARGO_BIN_EXE_recant"));
        c.current_dir(dir).args(args.split_whitespace());
        c.stdin(if piped { Stdio::piped() } else { Stdio::null() });
        c.stdout(Stdio::piped()).stderr(Stdio::piped());
        c.spawn().expect("run recant")
    }

    fn finish(child: Child) -> Res {
        Res::from_out(wait_bounded(child, Duration::from_secs(5)).expect("wait"))
    }

    fn pkg_fifo(tag: &str, cmd: &str, ab: (&str, &str), vm: Option<&str>, i: Option<&str>) -> Res {
        let t = Tree::new(tag);
        t.put(&[("a.rc", ab.0), ("b.rc", ab.1)]);
        let [mf, lf, ef] = ["recant.toml", "vendor/lib.rc", "vendor/leaf.rc"].map(|r| fifo(&t, r));
        let vp = vm.map(|_| fifo(&t, "vendor/recant.toml"));
        let mut c = start(&t.0, cmd, i.is_some());
        feed_poison(&mf, PKG_MAN.as_bytes(), b"[broken\n", &mut c);
        if let Some(s) = i {
            pipe_in(&mut c, s.as_bytes());
        }
        feed_poison(&lf, V_LIB.as_bytes(), b"broken syntax", &mut c);
        if let (Some(p), Some(text)) = (vp, vm) {
            feed_poison(&p, text.as_bytes(), b"[broken\n", &mut c);
        }
        write_fifo(&ef, V_LEAF.as_bytes(), &mut c);
        finish(c)
    }

    pub(super) fn doc_symlinks(t: &Tree, has_imp: impl Fn(&Res) -> bool) {
        let clean = "//! M.\nedition \"2027\"\n/// X.\nx: u32\n/// M.\nfn main() { x += 1 }\n";
        for dir in ["outside", "out_d", "out_f/modules"] {
            fs::create_dir_all(t.p(dir)).expect("dir");
        }
        let syms = "missing-dir=alias|helper.rc/.=link_dot.rc|helper.rc/=link_slash.rc\
                    |../outside=out_d/modules|../../outside/pwn.md=out_f/modules/a.md";
        for p in syms.split('|') {
            let (tgt, lnk) = p.split_once('=').expect("sym");
            symlink(tgt, t.p(lnk)).expect("sym");
        }
        let mut bads = vec!["sym_dot.rc", "sym_slash.rc", "bad_up.rc"];
        if lock_dir(&t.0, "locked/../helper.rc") {
            bads.push("bad_perm.rc");
        }
        for sub in ["doc", "test"] {
            let ok_c = format!("{sub} --json alias_ok.rc - --stdin-filepath alias/helper.rc");
            t.ok(&ok_c, HELPER);
            for &bad in &bads {
                let c = format!("{sub} --json {bad} - --stdin-filepath helper.rc");
                let r = t.run(&c, HELPER);
                assert!(r.code == Some(Exit::Diagnostics as i32) && has_imp(&r));
            }
        }
        let od = t.run("doc - --stdin-filepath sub/a.rc --out out_d", clean);
        assert!(od.err.contains("traverses a symlink"));
        let of = t.run("doc - --stdin-filepath a.rc --out out_f", clean);
        assert!(of.err.contains("refuses to write through a symlink"));
        let bs = "doc - --stdin-filepath a\\..\\..\\esc.rc --out ob";
        t.run(bs, clean).says(Exit::Usage, "recant: invalid");
        t.w("broken.rc", "x\nprocedure main\n  x += \n");
        symlink(t.p("broken.rc"), t.p("-")).expect("sym");
        let simple = format!("// run: [1] -> [2]\n{CLEAN_2027}");
        let bh = t.ok("test - --engine both --opt", &simple);
        let bj = t.ok("test - --json", &simple);
        assert!(bh.contains("PASS -  1/1 vectors"));
        assert!(bj.contains("\"path\":\"-\",\"kind\":\"program\",\"passed\":true"));
    }

    pub(super) fn lint_fifo_guards() {
        let ms = "edition \"2027\"\nimport \"pkg/lib.rc\" as pkg\nb: pkg::Boxed\n\
                  #[budget(data <= 40)]\nfn main() {\n  b.v += 0\n  b.v += pkg::STEP\n}\n\
                  // run: { b.v = 4 } -> { b.v = 5 }\n";
        let fr = pkg_fifo("lint-f", "lint --diff a.rc b.rc", (ms, ms), None, None);
        assert!(fr.out.contains("-  b.v += 0\n") && fr.err.is_empty());
        let bt = Tree::new("lint-bf");
        bt.w("a.rc", ms);
        bt.put(&[("vendor/leaf.rc", V_LEAF), ("vendor/lib.rc", V_LIB)]);
        let bf = fifo(&bt, "recant.toml");
        let mut bc = start(&bt.0, "lint a.rc -", true);
        feed_poison(&bf, b"[broken]\n", PKG_MAN.as_bytes(), &mut bc);
        pipe_in(&mut bc, ms.as_bytes());
        let br = finish(bc);
        assert!(br.err.contains("a.rc:1:1: R-WF-025") && br.err.contains("-:1:1: R-WF-025"));
    }

    pub(super) fn lint_vanish_and_drop(t: Tree) {
        if lock_dir(&t.0, "locked/../v/h.rc") {
            let r = t.go("lint s/l.rc s/z.rc");
            assert!(r.err.contains("s/l.rc:2:1: R-WF-025") && r.out.contains("LINT-007"));
        }
        let va = "edition \"2027\"\nimport \"./v/lib.rc\" as d\nimport \"./v/g.rc\" as g\n\
                  x: u32\nfn main() { x += d::STEP + g::STEP }\n";
        let vt = Tree::new("lint-vanish");
        vt.w("a.rc", va);
        let (vf, gf) = (fifo(&vt, "v/lib.rc"), fifo(&vt, "v/g.rc"));
        let mut vc = start(&vt.0, "lint a.rc -", true);
        write_fifo(&vf, &[0xff, 0xfe, b'\n'], &mut vc);
        fs::remove_file(&vf).expect("rm vanished");
        write_fifo(&gf, HELPER.as_bytes(), &mut vc);
        pipe_in(&mut vc, imp_prog("./v/lib.rc").as_bytes());
        let vr = finish(vc);
        let ln = |p: &str| vr.err.lines().find(|l| l.starts_with(p)).expect(p);
        assert!(ln("a.rc:2:1:").contains("UTF-8") && !ln("-:2:1:").contains("UTF-8"));
        let root = t.0.clone();
        drop(t);
        assert!(!root.exists(), "Tree::drop must clean mode 000 dir");
    }

    #[test]
    fn doc_cache_single_open_fifo_and_symlink_swap() {
        let vm = "[package]\nname = \"pkg\"\nversion = \"0.1.0\"\nedition = \"2027\"\n";
        let a = doc_mod("[1] -> [2]", "pkg/lib.rc", "p::STEP");
        let b = doc_mod("[4] -> [5]", "pkg/lib.rc", "p::STEP");
        for sub in ["doc", "test"] {
            let cmd = format!("{sub} --json a.rc b.rc");
            pkg_fifo(sub, &cmd, (&a, &b), Some(vm), None).ok();
        }
        let swap = Tree::new("doc-swap");
        let ss = "//! S.\nedition \"2027\"\nimport \"g1.rc\" as g1\nimport \"g2.rc\" as g2\n\
                  /// O.\nconst OLD: u32 = g1::A + g2::B\n";
        let gm = |n, v| format!("//! G.\nedition \"2027\"\n/// {n}.\nconst {n}: u32 = {v}\n");
        swap.put(&[("s.rc", ss), ("new.rc", HELPER)]);
        swap.w("a.rc", &doc_mod("[0] -> [3]", "s.rc", "p::OLD"));
        swap.w("b.rc", &doc_mod("[0] -> [2]", "s.rc", "p::STEP"));
        let (g1, g2) = (fifo(&swap, "g1.rc"), fifo(&swap, "g2.rc"));
        let (pa, pb) = (swap.p("a.rc"), swap.p("b.rc"));
        let cmd = format!("test --json {} {}", pa.display(), pb.display());
        let mut sc = start(&swap.0, &cmd, false);
        write_fifo(&g1, gm("A", 1).as_bytes(), &mut sc);
        fs::remove_file(swap.p("s.rc")).expect("rm s");
        symlink(swap.p("new.rc"), swap.p("s.rc")).expect("swap");
        write_fifo(&g2, gm("B", 2).as_bytes(), &mut sc);
        assert!(finish(sc).ok().contains("\"vectors_passed\":2"));
    }

    #[test]
    fn diff_cache_single_open_fifo_and_symlink_hygiene() {
        let a = imp_prog("pkg/lib.rc");
        let b = a.replace("STEP }", "STEP\n  x += p::STEP\n}");
        for (tag, args, i) in [
            ("df", "diff --json a.rc b.rc", None),
            ("db", "diff --json - b.rc --stdin-filepath a.rc", Some(&a)),
            ("dt", "diff --json a.rc - --stdin-filepath b.rc", Some(&b)),
        ] {
            let r = pkg_fifo(tag, args, (&a, &b), None, i.map(String::as_str));
            assert!(r.ok().contains("\"base\""));
        }
        let at = Tree::new("diff-alias");
        let af = fifo(&at, "a.rc");
        symlink("a.rc", at.p("alias\\")).expect("symlink");
        let mut ac = start(&at.0, "diff --json a.rc alias\\", false);
        write_fifo(&af, CLEAN_2027.as_bytes(), &mut ac);
        finish(ac).ok();
        let pt = Tree::new("diff-p");
        let (pa, pb) = (imp_prog("v/h.rc"), imp_prog("./locked/../v/h.rc"));
        pt.put(&[("v/h.rc", HELPER), ("a.rc", &pa), ("b.rc", &pb)]);
        if lock_dir(&pt.0, "locked/../v/h.rc") {
            assert!(pt.go("diff --json a.rc b.rc").err.contains("R-WF-025"));
            assert!(pt.go("diff --json a.rc ./locked/../a.rc").code == Some(Exit::Io as i32));
        }
    }

    #[test]
    fn debug_and_manifest_single_open_fifo_guards() {
        let man = format!("{PKG_MAN}[energy]\nparams = \"p.params\"\n");
        let t = Tree::new("man-prof");
        t.w("p.params", PARAMS_1MHZ);
        t.put(&[("vendor/lib.rc", V_LIB), ("vendor/leaf.rc", V_LEAF)]);
        let mf = fifo(&t, "recant.toml");
        let pcmd = "profile - --stdin-filepath v.rc --energy --json";
        let mut c = start(&t.0, pcmd, true);
        feed_poison(&mf, man.as_bytes(), b"[broken\n", &mut c);
        pipe_in(&mut c, imp_prog("pkg/lib.rc").as_bytes());
        finish(c).ok();
        let dt = Tree::new("dbg-fifo");
        let (pp, cp) = (fifo(&dt, "prog.pipe"), fifo(&dt, "cmd.pipe"));
        let mut dc = start(&dt.0, "debug prog.pipe --script cmd.pipe", false);
        write_fifo(&pp, CLEAN_2027.as_bytes(), &mut dc);
        write_fifo(&cp, b"step\nstatus\n", &mut dc);
        assert!(finish(dc).ok().contains("x: 0 -> 1"));
    }
}

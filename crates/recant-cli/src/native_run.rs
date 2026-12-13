#![doc = "`--engine native` (#1981): a checked program's C99 (recant-cgen), built once with the host `cc` into a cache keyed by its text, and run with a store, input words and a direction."]

use crate::exit::Exit;
use crate::stages;
use recant_mir::ir::Module;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const CFLAGS: [&str; 2] = ["-O2", "-std=c99"];

#[doc = "A built native program."]
pub(crate) struct Native(PathBuf);

#[doc = "What one native run gave: the run line without its output, the exit, the end store when it finished, and the output words."]
pub(crate) type Ran = (String, Exit, Option<Vec<u32>>, Vec<u32>);

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn csv(ws: &[u32]) -> String {
    ws.iter().map(u32::to_string).collect::<Vec<_>>().join(",")
}

fn words(list: &str) -> Result<Vec<u32>, String> {
    let inner = list
        .strip_prefix('[')
        .and_then(|l| l.strip_suffix(']'))
        .ok_or_else(|| format!("`{list}` is not a word list"))?;
    inner
        .split(", ")
        .filter(|w| !w.is_empty())
        .map(|w| w.parse().map_err(|e| format!("`{w}`: {e}")))
        .collect()
}

#[doc = "Build `m` with `cc`, or find the binary an earlier build of the same C left in the cache."]
pub(crate) fn build(m: &Module) -> Result<Native, String> {
    let c = recant_cgen::emit(m, 0).map_err(|e| e.to_string())?;
    let dir = std::env::temp_dir().join("recant-native");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let key = fnv(format!("{}\n{c}", CFLAGS.join(" ")).as_bytes());
    let bin = dir.join(format!("{key:016x}"));
    if bin.is_file() {
        return Ok(Native(bin));
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let part = dir.join(format!("{key:016x}.{}.{n}", std::process::id()));
    let src = part.with_extension("c");
    std::fs::write(&src, c).map_err(|e| format!("{}: {e}", src.display()))?;
    let cc = Command::new("cc")
        .args(CFLAGS)
        .arg(&src)
        .arg("-o")
        .arg(&part)
        .output()
        .map_err(|e| format!("cannot run cc: {e}"));
    let _ = std::fs::remove_file(&src);
    let cc = cc?;
    if !cc.status.success() {
        let _ = std::fs::remove_file(&part);
        return Err(format!(
            "cc failed: {}",
            String::from_utf8_lossy(&cc.stderr).trim_end()
        ));
    }
    std::fs::rename(&part, &bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    Ok(Native(bin))
}

#[doc = "`recant run --engine native`: the run line, exit, end store and output of `m` from `store` and `input`."]
pub(crate) fn execute(
    m: &Module,
    backward: bool,
    store: &[u32],
    input: &[u32],
) -> Result<Ran, Exit> {
    let native = build(m).map_err(|e| stages::fail(Exit::Compile, e))?;
    native
        .run(backward, store, input)
        .map_err(|e| stages::fail(Exit::Internal, e))
}

impl Native {
    #[doc = "Run the program from the flat store `store` (the variables, then the memory) with the input words `input`, forward or backward."]
    pub(crate) fn run(&self, backward: bool, store: &[u32], input: &[u32]) -> Result<Ran, String> {
        let mut cmd = Command::new(&self.0);
        if backward {
            cmd.arg("--backward");
        }
        if !store.is_empty() {
            cmd.args(["--store", &csv(store)]);
        }
        if !input.is_empty() {
            cmd.args(["--input", &csv(input)]);
        }
        let o = cmd
            .output()
            .map_err(|e| format!("cannot run the native program: {e}"))?;
        let text = String::from_utf8_lossy(&o.stdout);
        let line = text.trim_end();
        let (result, output) = match line.split_once(" out ") {
            Some((r, out)) => (r, words(out)?),
            None => (line, Vec::new()),
        };
        match o.status.code() {
            Some(0) => Ok((result.to_owned(), Exit::Ok, Some(words(result)?), output)),
            Some(3) if result.starts_with("stop ") => {
                Ok((result.to_owned(), Exit::Stop, None, output))
            }
            code => Err(format!(
                "the native program exited with {code:?}: {}{}",
                line,
                String::from_utf8_lossy(&o.stderr).trim_end()
            )),
        }
    }
}

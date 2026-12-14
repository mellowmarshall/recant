#![doc = "`--engine native` (#1981): a checked program's C99 (recant-cgen), built with the host compiler through the private cache (`native_cache`), and run with a store, input words and a direction. The store and the input go to the program in files of the cache directory, so their size has no command-line limit."]

use crate::cpu_time::{Spent, Timer};
use crate::exit::Exit;
use crate::native_cache;
use crate::stages;
use recant_mir::ir::Module;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[doc = "A built native program and the C it was built from."]
pub(crate) struct Native {
    bin: PathBuf,
    dir: PathBuf,
    stamp: native_cache::Stamp,
    c: String,
}

#[doc = "What one native run gave: the run line without its output, the exit, the end store when it finished, and the output words."]
pub(crate) type Ran = (String, Exit, Option<Vec<u32>>, Vec<u32>);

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

fn list_file(dir: &Path, tag: &str, ws: &[u32]) -> Result<native_cache::Scratch, String> {
    let file = native_cache::Scratch(native_cache::fresh(dir, tag));
    let text = ws.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    std::fs::write(&file.0, text).map_err(|e| format!("{}: {e}", file.0.display()))?;
    Ok(file)
}

#[cfg(unix)]
fn signal(o: &Output) -> Option<i32> {
    std::os::unix::process::ExitStatusExt::signal(&o.status)
}

#[cfg(not(unix))]
fn signal(_o: &Output) -> Option<i32> {
    None
}

#[doc = "The data memory words of the flat store `store` of `m`: its words past the variables."]
pub(crate) fn store_memory(m: &Module, store: &[u32]) -> u32 {
    let words = store.len().saturating_sub(m.vars.len());
    u32::try_from(words).unwrap_or(u32::MAX)
}

#[doc = "Build `m` for a data memory of `msize` words, or find its binary in the cache."]
pub(crate) fn build(m: &Module, msize: u32) -> Result<Native, String> {
    let c = recant_cgen::emit(m, msize).map_err(|e| e.to_string())?;
    let bin = native_cache::binary(&c, false)?;
    let dir = native_cache::dir()?;
    let stamp = native_cache::stamp(&dir);
    Ok(Native { bin, dir, stamp, c })
}

#[doc = "`recant run --engine native`: the run line, exit, end store and output of `m` from `store` and `input`."]
pub(crate) fn execute(
    m: &Module,
    backward: bool,
    store: &[u32],
    input: &[u32],
) -> Result<Ran, Exit> {
    let mut native =
        build(m, store_memory(m, store)).map_err(|e| stages::fail(Exit::Compile, e))?;
    native
        .run(backward, store, input)
        .map_err(|e| stages::fail(Exit::Internal, e))
}

impl Native {
    fn launch(
        &self,
        timer: Option<&Timer>,
        backward: bool,
        store: &Path,
        input: &Path,
    ) -> std::io::Result<(Output, Option<Spent>)> {
        let mut cmd = Command::new(&self.bin);
        if backward {
            cmd.arg("--backward");
        }
        let at = |p: &Path| format!("@{}", p.display());
        cmd.args(["--store", &at(store), "--input", &at(input)]);
        match timer {
            Some(t) => t.output(&cmd).map(|(o, s)| (o, Some(s))),
            None => cmd.output().map(|o| (o, None)),
        }
    }

    #[doc = "Run the program from the flat store `store` (the variables, then the memory) with the input words `input`, forward or backward. A cached binary that cannot start is built again once."]
    pub(crate) fn run(
        &mut self,
        backward: bool,
        store: &[u32],
        input: &[u32],
    ) -> Result<Ran, String> {
        self.run_with(None, backward, store, input).map(|r| r.0)
    }

    #[doc = "`run` forward through `timer`, with the time the run took."]
    pub(crate) fn run_timed(
        &mut self,
        timer: &Timer,
        store: &[u32],
        input: &[u32],
    ) -> Result<(Ran, Spent), String> {
        let (ran, spent) = self.run_with(Some(timer), false, store, input)?;
        let spent = spent.ok_or("the launcher gave no time")?;
        Ok((ran, spent))
    }

    fn run_with(
        &mut self,
        timer: Option<&Timer>,
        backward: bool,
        store: &[u32],
        input: &[u32],
    ) -> Result<(Ran, Option<Spent>), String> {
        if native_cache::stamp(&self.dir) != self.stamp
            || !native_cache::trusted(&self.bin, &self.dir)
        {
            self.dir = native_cache::dir()?;
            self.bin = native_cache::binary(&self.c, false)?;
            self.stamp = native_cache::stamp(&self.dir);
        }
        let files = (
            list_file(&self.dir, "store", store)?,
            list_file(&self.dir, "input", input)?,
        );
        let mut out = self.launch(timer, backward, &files.0.0, &files.1.0);
        if out.is_err() {
            self.bin = native_cache::binary(&self.c, true)?;
            out = self.launch(timer, backward, &files.0.0, &files.1.0);
        }
        drop(files);
        let (o, spent) = out.map_err(|e| format!("cannot run the native program: {e}"))?;
        let text = String::from_utf8_lossy(&o.stdout);
        let line = text.trim_end();
        let (result, output) = match line.split_once(" out ") {
            Some((r, out)) => (r, words(out)?),
            None => (line, Vec::new()),
        };
        let ran = match (o.status.code(), signal(&o)) {
            (Some(0), _) => Ok((result.to_owned(), Exit::Ok, Some(words(result)?), output)),
            (Some(3), _) if result.starts_with("stop ") => {
                Ok((result.to_owned(), Exit::Stop, None, output))
            }
            (_, Some(sig)) => Err(format!("the native program was killed by signal {sig}")),
            (code, None) => Err(format!(
                "the native program exited with {}: {line}{}",
                code.map_or_else(|| "no code".into(), |c| c.to_string()),
                String::from_utf8_lossy(&o.stderr).trim_end()
            )),
        }?;
        Ok((ran, spent))
    }
}

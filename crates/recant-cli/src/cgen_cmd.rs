#![doc = "`recant build --emit c`: the native C99 form of a checked program (recant-cgen)."]

use crate::build_cmd::BuildArgs;
use crate::exit::Exit;
use crate::stages;
use recant_mir::ir::Module;

const ASM_ONLY: [&str; 4] = ["--msize", "--stats", "--json", "--zero-burn"];

pub(crate) fn emit_flag<'a>(
    value: Option<&'a str>,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<bool, String> {
    match value {
        None | Some("asm") => Ok(false),
        Some("c") => match ASM_ONLY.iter().find(|f| get(f).is_some()) {
            Some(f) => Err(format!(
                "{f} builds PISA-T assembly and cannot go with --emit c"
            )),
            None => Ok(true),
        },
        Some(other) => Err(format!("--emit takes asm or c, not `{other}`")),
    }
}

pub(crate) fn write(
    a: &BuildArgs,
    raw: Module,
    need: Option<u32>,
    pebble: Option<&crate::opt_pebble::Pebble>,
    park: Option<&crate::opt_park::Park>,
) -> Result<Exit, Exit> {
    let m = crate::opt_pebble::optimized(a.opt, pebble, park, raw)?;
    stages::checked(&m, |_| Ok(()))?;
    let msize = need.filter(|_| m.uses_memory()).unwrap_or(0);
    let c = recant_cgen::emit(&m, msize)
        .map_err(|e| stages::fail(Exit::Compile, format!("{}: {e}", a.path())))?;
    match &a.out {
        Some(o) => std::fs::write(o, c).map_err(|e| stages::fail(Exit::Io, format!("{o}: {e}")))?,
        None => stages::say(&c)?,
    }
    Ok(Exit::Ok)
}

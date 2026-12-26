use super::{PARSE_STACK, stack};
use crate::contracts::{ImportSnapshot, ParseFileError};
use recant_ast::ast::Program;
use recant_ast::diag::Diagnostic;
use std::path::Path;
use std::sync::Mutex;

const MAX_THREADS: usize = 8;

/// Parallelism for one file graph or a batch of independent entry points.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParseParallelConfig {
    /// Worker limit, clamped to 1 through 8. One processes all inputs serially.
    pub threads: usize,
}

impl Default for ParseParallelConfig {
    fn default() -> Self {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(MAX_THREADS));
        Self { threads }
    }
}

/// Parse a file with a bounded number of sibling import workers.
pub fn parse_file_with_config(
    path: &Path,
    src: &str,
    config: ParseParallelConfig,
) -> Result<Program, Vec<Diagnostic>> {
    parse_file_snapshot_with_config(path, src, config)
        .map(|(program, _)| program)
        .map_err(|err| err.diagnostics)
}

/// Parse a file and keep the imported sources and resolution probes even on failure.
pub fn parse_file_snapshot_with_config(
    path: &Path,
    src: &str,
    config: ParseParallelConfig,
) -> Result<(Program, ImportSnapshot), Box<ParseFileError>> {
    super::parse_file_disk(path, src, false, None, config)
        .map(|(program, found, _)| (program, found.imported_sources))
}

/// Parse with the given worker limit and check the resulting core program.
pub fn parse_file_checked_with_config(
    path: &Path,
    src: &str,
    config: ParseParallelConfig,
) -> Result<Program, Vec<Diagnostic>> {
    let program = parse_file_with_config(path, src, config)?;
    recant_ast::check::check(&program)?;
    Ok(program)
}

/// Parse independent entry files in input order. Each worker processes its own
/// imports serially so the batch and import levels never multiply the limit.
pub fn parse_batch_parallel(
    units: &[(&Path, &str)],
    config: ParseParallelConfig,
) -> Vec<Result<Program, Vec<Diagnostic>>> {
    if let [(path, src)] = units {
        return vec![parse_file_with_config(path, src, config)];
    }
    config.map(units, |&(path, src)| {
        parse_file_with_config(path, src, ParseParallelConfig { threads: 1 })
    })
}

impl ParseParallelConfig {
    /// Hand out disjoint output slots with their inputs. The lock only covers
    /// advancing the iterator. A failed thread creation leaves work in the queue.
    pub(crate) fn map<T: Sync, R: Send>(
        self,
        inputs: &[T],
        parse: impl Fn(&T) -> R + Sync,
    ) -> Vec<R> {
        let count = self.threads.clamp(1, MAX_THREADS).min(inputs.len());
        if count < 2 {
            return inputs.iter().map(parse).collect();
        }
        let mut out: Vec<_> = inputs.iter().map(|_| None).collect();
        let queue = Mutex::new(inputs.iter().zip(&mut out));
        let work = || loop {
            let next = queue.lock().expect("parser queue").next();
            let Some((input, slot)) = next else { break };
            *slot = Some(parse(input));
        };
        std::thread::scope(|s| {
            for _ in 0..count {
                if std::thread::Builder::new()
                    .stack_size(PARSE_STACK)
                    .spawn_scoped(
                        s,
                        recant_meter::carry(crate::phases::carry(|| stack::run_marked(work))),
                    )
                    .is_err()
                {
                    work();
                    break;
                }
            }
        });
        out.into_iter().map(|r| r.expect("parsed input")).collect()
    }
}

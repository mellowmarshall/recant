//! One R-MIR block in QF_BV, for the simulation certificates
//! ([`crate::sim_invert`], [`crate::sim_backend`]): its head's assertion,
//! then its body and tail, from given words. A block is straight-line
//! code, so this is exact; the certificates cut every loop and every call
//! at block boundaries and call sites.
//!
//! The words and operators are those of [`crate::rmir`] (one definition,
//! `rmir_word`). A call is not inlined: a [`Calls`] gives its outcome,
//! which is how a certificate uses the callee's own relation (its entry
//! and exit) at each call site.

use crate::rmir::EncodeError;
use crate::rmir_word::{Known, Words, step, truth};
use crate::smtlib::{Script, Sort, eq};
use recant_mir::ir::{Block, Dir, Instr, Label, Link, Region, Value};
use std::collections::HashMap;

/// How a run enters a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Via {
    /// At the procedure's `begin`.
    Begin,
    /// By this label (a jump head).
    Label(Label),
    /// A conditional entry: the `Bool` that the run comes by `labels[0]`.
    First(String),
}

/// How a run leaves a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exit {
    /// At the procedure's `end`.
    End,
    /// By this label.
    Jump(Label),
    /// By a conditional jump.
    Fork {
        /// The labels for a true and a false condition.
        labels: [Label; 2],
        /// The structure the jump belongs to.
        region: Region,
        /// The `Bool` that the run takes `labels[0]`.
        first: String,
    },
}

/// What a call does, as the certificate's [`Calls`] gives it.
#[derive(Clone, Debug)]
pub struct Called {
    /// The `Bool` that the callee's run ends.
    pub ok: String,
    /// The `Bool` that it stops with `SAssert`.
    pub assert: String,
    /// The callee's end words, one per store variable.
    pub results: Vec<String>,
}

/// The outcome of each call a block makes, in order.
pub trait Calls {
    /// The outcome of `call` (`dir` forward) or `uncall` of procedure
    /// `proc` on the words `args`.
    fn call(
        &mut self,
        s: &mut Script,
        dir: Dir,
        proc: usize,
        args: &[String],
    ) -> Result<Called, EncodeError>;
}

/// A block's run from its head to its tail.
#[derive(Clone, Debug)]
pub struct Ran {
    /// Its calls, in order.
    pub calls: Vec<Called>,
    /// How it leaves.
    pub exit: Exit,
    /// The words its tail passes, in store order.
    pub words: Vec<String>,
}

/// The encoder of single blocks in one script: it keeps what is known of
/// the words (`rmir_word`).
#[derive(Default)]
pub struct Blocks {
    known: Known,
}

impl Blocks {
    /// A `Bool`: `head`'s assertion holds when the run enters by `via`
    /// with `words` (true but for a conditional entry, whose condition
    /// must be true exactly when the run comes by `labels[0]`).
    pub fn assertion(
        &self,
        s: &mut Script,
        proc: &str,
        head: &Link,
        via: &Via,
        words: &[String],
    ) -> Result<String, EncodeError> {
        let wrong = |msg: String| EncodeError::Malformed {
            proc: proc.to_string(),
            msg,
        };
        let env = values(proc, head, words)?;
        match (head, via) {
            (Link::Ends(_), Via::Begin) => Ok("true".to_string()),
            (Link::Jump(l, _), Via::Label(m)) if l == m => Ok("true".to_string()),
            (Link::Fork(f), Via::First(_) | Via::Label(_)) => {
                let w = Words {
                    proc,
                    env: &env,
                    flags: &self.known.flags,
                };
                let c = truth(&w.expr(&f.cond)?);
                let first = match via {
                    Via::First(b) => b.clone(),
                    Via::Label(l) if *l == f.labels[0] => "true".to_string(),
                    Via::Label(l) if *l == f.labels[1] => "false".to_string(),
                    _ => return Err(wrong(format!("{via:?} is not a label of the entry"))),
                };
                Ok(s.define("g", Sort::Bool, &eq(&c, &first)))
            }
            _ => Err(wrong(format!("a block entered by {via:?} at {head:?}"))),
        }
    }

    /// Run `b`'s body and tail of procedure `proc` from the words of its
    /// head's values; each call's outcome comes from `calls`.
    pub fn run(
        &mut self,
        s: &mut Script,
        calls: &mut dyn Calls,
        proc: &str,
        b: &Block,
        words: &[String],
    ) -> Result<Ran, EncodeError> {
        let mut env = values(proc, &b.head, words)?;
        let mut done = Vec::new();
        for i in &b.body {
            match i {
                Instr::Call {
                    dir,
                    proc: callee,
                    args,
                    results,
                } => {
                    let ws = read_all(proc, &env, args)?;
                    args.iter().for_each(|v| drop(env.remove(v)));
                    let c = calls.call(s, *dir, *callee, &ws)?;
                    if c.results.len() != results.len() {
                        return Err(EncodeError::Malformed {
                            proc: proc.to_string(),
                            msg: "a call gives the wrong number of words".to_string(),
                        });
                    }
                    env.extend(results.iter().copied().zip(c.results.iter().cloned()));
                    done.push(c);
                }
                _ => step(s, &mut self.known, proc, &mut env, i)?,
            }
        }
        let words = read_all(proc, &env, b.tail.values())?;
        let exit = match &b.tail {
            Link::Ends(_) => Exit::End,
            Link::Jump(l, _) => Exit::Jump(*l),
            Link::Fork(f) => {
                let w = Words {
                    proc,
                    env: &env,
                    flags: &self.known.flags,
                };
                let c = truth(&w.expr(&f.cond)?);
                Exit::Fork {
                    labels: f.labels,
                    region: f.region,
                    first: s.define("g", Sort::Bool, &c),
                }
            }
        };
        Ok(Ran {
            calls: done,
            exit,
            words,
        })
    }
}

/// The live values of a block entered at `head` with `words`.
fn values(
    proc: &str,
    head: &Link,
    words: &[String],
) -> Result<HashMap<Value, String>, EncodeError> {
    let vals = head.values();
    if vals.len() != words.len() {
        return Err(EncodeError::Malformed {
            proc: proc.to_string(),
            msg: format!("{} words for {} values", words.len(), vals.len()),
        });
    }
    Ok(vals.iter().copied().zip(words.iter().cloned()).collect())
}

/// The words of `vs`.
fn read_all(
    proc: &str,
    env: &HashMap<Value, String>,
    vs: &[Value],
) -> Result<Vec<String>, EncodeError> {
    let none = HashMap::new();
    let w = Words {
        proc,
        env,
        flags: &none,
    };
    vs.iter().map(|v| w.read(*v)).collect()
}

//! The Recant v0 surface syntax, slice 1 (issue #110; reference:
//! spec/lang/README.md).
//!
//! spec/lang/grammar.ebnf is the one authored source of the syntax. The
//! generator ([`tablegen`], run by `scripts/generate/all.sh`) compiles it into
//! [`grammar`]: the productions as data, the terminal table and a constant
//! for every terminal. The [`engine`] runs those productions over characters
//! ([`lexer`]) and tokens ([`parse`](mod@parse)); no Rust table restates a
//! keyword, operator, production or expression level. The reading rules
//! EBNF cannot state (the start and token-class productions, the
//! longest-token rule, literal radixes, statement roles, left grouping, the
//! depth limit) are in the code; spec/lang/README.md lists them.
//!
//! [`check`] is core.bend's static well-formedness `wf` on the named
//! program, [`print`](mod@print) writes a program back as source, and [`lower`] writes
//! it as core.bend terms. [`runs`] reads a program's stated results (its
//! `// run:` lines) and [`corebend`] runs lowered programs on core.bend's
//! `exec` in Bend 2, for the real-tool tests.

pub mod ast;
pub mod check;
pub mod corebend;
pub mod diag;
pub mod ebnf;
pub mod engine;
pub mod tablegen;
#[rustfmt::skip]
pub mod grammar;
pub mod levels;
pub mod lexer;
pub mod lower;
pub mod parse;
pub mod pegcheck;
pub mod print;
pub mod runs;

pub use parse::parse;

/// Parse `src` and run the static check: the program, or every diagnostic
/// (a syntax error stops at the first).
pub fn parse_checked(src: &str) -> Result<ast::Program, Vec<diag::Diagnostic>> {
    let p = parse(src).map_err(|d| vec![d])?;
    check::check(&p)?;
    Ok(p)
}

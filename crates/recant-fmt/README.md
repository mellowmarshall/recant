# Recant source formatter

`recant-fmt [--check | --diff | --stdout] [--json] [--stdin-filepath PATH] [PATH...]`
formats `.rc` files. Pass files, recursive directories, or `-` for standard
input. With no paths, the command scans the current directory. Directory scans
skip symbolic links and child directories that are named `target` or that start
with a dot. A directory that you pass as a path is always scanned. Paths that
name the same file select it once. The formatter processes files in path order,
then standard input.

The formatter reads and formats all inputs before it writes. If one input has a
read error or a syntax error, the formatter reports each error, changes no
file, writes nothing to standard output, and exits with status 2.

By default, the formatter rewrites changed files and writes standard input to
standard output. `--stdout` writes all results to standard output. `--check`
lists changed paths on standard error. `--diff` writes a unified diff with three
context lines for each changed file to standard output and does not rewrite
files. Use only one of `--check`, `--diff`, and `--stdout`, and use it once.
`--stdin-filepath PATH` (or `--stdin-filepath=PATH`) names standard input in
`--check` lines, diff headers, `--json` paths, and error messages. It needs `-`
among the paths, and the formatter does not read or write `PATH`. Give `-` only
once.

`--json` writes one `recant.fmt.v1` JSON object to standard output, the same
schema as `recant fmt --json`: `schema`, `mode` (`write`, `check`, or `diff`),
`clean`, `checked`, `changed`, and `files`. Each entry in `files` has `path` and
`changed`. In diff mode, each changed entry also has `diff`, which holds the
unified diff. With `--json`, the formatter does not write paths to standard
error or raw diffs to standard output. Without `--check` or `--diff`, it
rewrites changed files and then writes the report. If a read, syntax, or write
error occurs, the formatter writes no JSON. You cannot use `--json` with
`--stdout`, and you cannot use `--json` with `-` unless you also use `--check`
or `--diff`. Exit status is 0 for
success, 1 for differences in check or diff mode, and 2 for usage, input,
output, or syntax errors.

The `recant_fmt::format_str` library function and the command use the Recant
lexer and grammar. They accept programs and declaration-only modules. Formatting
uses source text alone, so it also works for a program with imports on standard
input. The formatter preserves tokens, comments, and the column-one status of
`// run:` directives. It uses two spaces per block level, keeps inline structs
compact, and keeps at most one blank line between paragraphs. Output ends with
one line feed.

# Recant source formatter

`recant-fmt [--check | --diff | --stdout] [--json [--edits]] [--jobs N] [--lines START:END] [--stdin-filepath PATH] [PATH...]`
formats `.rc` files. Pass files, recursive directories, or `-` for standard
input. With no paths, the command scans the current directory. Directory scans
skip symbolic links and child directories that are named `target` or that start
with a dot. A directory that you pass as a path is always scanned. Paths that
name the same file select it once. The formatter reports results and writes
files in path order, then handles standard input.

`--jobs N` or `--jobs=N` limits concurrent file reads and formatting to
`N` workers. The default is the available parallelism, with a fallback of one.
Use a positive integer. One worker, batches of at most two files, and standard
input run on the calling thread.

`--lines START:END` or `--lines=START:END` selects an inclusive range of
original lines in a single file or `-`. Line numbers start at one. For example,
`recant-fmt --diff --lines 3:8 example.rc` previews changes to lines 3 through
8. The formatter checks the whole file and preserves bytes outside the range,
including CRLF endings. A line join across the end of the selection waits until
both lines are selected. Line numbers past the end have no effect.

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

Add `--edits` to `--json` to include an `edits` array on each changed file.
Each edit replaces the original UTF-8 byte range `start_byte..end_byte`
(zero-based, end exclusive) with `text`. The original `start_line` and
`end_line` are one-based and inclusive. An insertion has equal byte offsets.
Edits are sorted and disjoint. Apply them in reverse order for in-place changes,
or pass them to `recant_fmt::apply_edits`. The library also exposes
`recant_fmt::format_edits` for comparing two texts and `recant_fmt::format_lines`
for the same selection as `--lines`.

The `recant_fmt::format_str` library function and the command use the Recant
lexer and grammar. They accept programs and declaration-only modules. Formatting
uses source text alone, so it also works for a program with imports on standard
input. The formatter preserves tokens, comments, and the column-one status of
`// run:` directives. It uses two spaces per block level, keeps inline structs
compact, and keeps at most one blank line between paragraphs. Output ends with
one line feed.

In Edition `"2028"`, each region and channel starts on its own line. Region
state and functions are indented one level, with another level for statements
such as `send samples, data[i]`, `recv samples, value`, and `commit output`.
Empty regions use `{}`. Channel declarations keep the stream type compact,
as in `channel samples: Stream<u32, N + 1> from A to B via wire`. The formatter
preserves the chosen effect syntax, spelling it `needs(Horizon)` or
`needs [Horizon]`.

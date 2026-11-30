# recant-lift: the LLVM-IR lifter

recant-lift (issues #132, #156, #212 and #360, part of #51) takes the LLVM IR that rustc emits
(`rustc --emit=llvm-ir`, no other LLVM tool) for scalar functions and
functions on fixed arrays passed by reference and lifts it to reversible R-MIR (`crates/recant-mir`). The
lifted program computes the function's result into an output variable and
cleans every other variable it used, so it runs forward and backward on
R-MIR's interpreter. This file is the crate's documentation (the crate root
includes it).

| Module | Role |
|---|---|
| `llvm` | The IR subset: functions, blocks, phis, instructions, terminators |
| `parse` | The reader for rustc's IR text; it refuses anything outside the subset |
| `parse_inst` | The instruction lines of a block (operators, divisions, casts, phis, intrinsics) |
| `cfg` | Self-loops, immediate post-dominators, the users of each value |
| `ops` | Each instruction as an R-MIR expression on 32-bit words |
| `divide` | `udiv` and `urem` as a reversible restoring division |
| `divide_bound` | Value bounds in definition order: fewer division steps |
| `panic` | Guarded panics: a branch to a `noreturn` call, read as a stated precondition |
| `walk` | The structuring walk: the compute half, Bennett style |
| `inplace` | Loops as reversible in-place updates |
| `unroll` | Loops that are not in place, unrolled by a stated bound |
| `bound` | The bound the lifter states on a loop it unrolls |
| `relation` | The relation the lifter states at each loop's top |
| `trips` | The pass count the lifter states for each in-place loop under the entry contract (#440, #447) |
| `embed` | The store, compute–copy–uncompute, the lowering to R-MIR, the costs |
| `memory` | Arrays and scalars passed by reference: the words a function loads and stores, the bound of each index, the data-memory layout (#360) |
| `slice` | Read-only slice parameters (`&[T]`) at an external capacity: copy-in placement, the stated `len <= capacity` contract, and bounded `i64` values (#471) |
| `low64` | Low-word `i64` values (#488): `zext` to `i64`, `shl i64` and `trunc` from `i64` in a function with no slice, no loop and no array, each value's word its low 32 bits |
| `two64`, `two64_groups` | Two-word `i64` values (#496): each `i64` value as its low and high words, each 64-bit instruction of the form as a fixed group of 32-bit instructions |
| `lex` | LLVM's lexer of one line: names (`[-$._A-Za-z0-9]` only), labels, metadata, attribute groups, debug records, integers, words, strings, punctuation; total over any text (#503, #509) |
| `gate`, `gate_define`, `gate_int`, `gate_mem`, `gate_flow` | The allow list of every function the reader takes: each line one production of the line shapes rustc writes in the real functions, whole, and LLVM's printing of its tokens (#503, #509) |
| `gate_text` | The module's text before any reading: bytes `\n` and ` `–`~` only, no string open at a newline, every line of an allowed kind (module level and body), exactly one rustc data layout of one target and at most one triple, that target's (#509, #511), one definition per name (#509) |
| `gate_module` | The module lines a function depends on: each table's and panic-argument's global definition (#509, #584) |
| `gate_decl` | Each `@llvm.*` intrinsic, `@rust_eh_personality`, and panic `declare` a function depends on, and each `attributes #N` group and owner rule (#509, #577, #583) |
| `gate_meta`, `gate_meta_di`, `gate_meta_nodes` | Metadata attachments on `define`, globals, and body lines, `[distinct ]!{...}` tuples, all 17 `!DI*` node schemas, and transitive `!N` definitions (#582, #594) |
| `gate_names` | The type of each local name (#566) and the monotonic slot order of numbered values and labels (#578): defined once in its function, used only at the type of its definition (a label where a block goes) |
| `gate_phi` | Each `phi`'s incoming entries against its block's predecessors (#578): one entry per branch edge into the block, none in the entry block, and matching values on duplicate edges from one block |
| `clang`, `clang_scan` | The clang front (#4, #51): C99 that clang compiles for RV32IM, refused by name outside the integer subset (floating point, varargs, exceptions, atomics, inline assembly, debug records, an unknown function attribute, a target that is not RV32IM), then rewritten line by line into rustc's shapes (the triple, `local_unnamed_addr`, the function's attribute group, a result's extension, the unnamed entry label, `exact`, hint attachments) for the unchanged strict gate (`lift_clang`, `lift_clang_copy`) |
| `target` | The targets the lifter reads (#511): x86-64 and RV32IM; a module's target from its one data layout line (its triple, when it has one, the same target's), and from the target every width that follows from the pointer (a `usize`, a `getelementptr` index, a copy's length and intrinsic name); both little-endian |
| `gate_call`, `inline` | A `call void` of a function of the module (#766): its one production, and the inliner that replaces it with the callee's lines before any reading |
| `gate_scall`, `scall`, `scall_module` | A pure scalar call `%v = call iW @f(...)` of a function of the module (#1026): its production (the inliner leaves it), its reading and its site (`p__in ^= a; call p; v op= r; uncall p; p__in ^= a`), and each callee lifted once alone under the copy contract, its compute half `C` the procedure `p` (`Lifted::callees`, `Lifted::fuel`) |
| `fixed`, `fixed_walk`, `fixed_ins`, `fixed_mem`, `fixed_val` | Fixed arrays walked on their constants (#1031, `aes128::round`, `aes128::expand_key`): a function with a `null` operand, or loop-free with a store in a block that branches, run block by block on known values (pointer iterators into `dereferenceable(N)` parameters and `alloca`s, the `null` niche, `select ptr`, `llvm.memset`/`memcpy`, a guarded panic never reached), its integer code written, each branch on data walked arm by arm to its join (`phi`s for values and bytes), every byte forwarded from its store and each stored word stored once at the return; refused by name outside its rules (`fixed::walked`, the same text as recant-smt's `llvm_fixed`). A function that touches arrays may call pure scalar callees (`wrap` keeps their procedures). #1025: whole `aes128::encrypt_block` — `i1` call arguments (`gate_call`, a constant `br` walked), a `select` arm `undef` (refused where used), two pointers into one array compared, a copy of caller bytes not read yet (`load i8` each) |
| `gate_touched` | #503's narrower shapes, for a function the local arrays' pass rewrites |
| `line` | One line as LLVM's grammar reads it: the comment cut outside quoted strings, the tail parsed as metadata attachments alone, else the line refused (#503) |
| `local` | Local arrays (`alloca`) at constant offsets, their words read only in the block that set them, and `llvm.memcpy` of whole 32-bit words, rewritten before the reader reads the function (#503) |
| `wrap` | The program with the data memory: the touched words moved in, the scalar program, the stored words moved out (#360) |
| `position` | Each statement's LLVM line (its span in the `.ll`) and the Rust line from debug info |
| `error` | Why a function does not lift |

`lift(ir, name)` finds `name` (a symbol, or a Rust path such as
`kernels::qr_a` or `suite::bits::pop`, matched against the legacy and
v0 manglings, a module path too), reads it,
lifts it and lowers the result with `recant_mir::lower` (recant-syntax's
check, then R-MIR's own `wf` check). It returns the core syntax tree, the
R-MIR module, the store layout and the costs. `lift_with(ir, name, slices)`
(and `lift_copy_with`) takes external `(ptr_param, capacity)` pairs for
read-only `&[T]` parameters (`Slice`, #471).

## The subset

- **Low-word `i64` values (#488, `src/low64.rs`).** When the reading
  refuses a function with no slice capacities, the parser reads it again
  with `i64`, and takes that reading only when each 64-bit value is defined
  by `zext iK to i64` (`K <= 32`) or `shl i64`, is read only by a 64-bit
  `shl` or a `trunc` to `iK` (`K <= 32`), and the function has no 64-bit
  parameter, return word or phi, no loop and no array. The low 32 bits of
  each of these results depend only on the low 32 bits of its operands, so
  the word holds the value's low word: a 64-bit constant is its low word,
  `zext` and `trunc` are the existing rules, and `shl` is the table's
  64-bit shift steps `t ^= (a * m) * (n < 32)` (`rules::shift_steps`: the
  low word of a shift by 32 to 63 is 0, not poison). Else the first refusal
  stands, with the form's reason after it when the second reading read the
  function. The real program is `quant::rounding_divide_by_pot` (2 copies,
  the workloads crate and the kernels fixture): it runs equal to the
  workload's function on the R-MIR interpreter, the emulator and
  core.bend, forward and backward, at every exponent of its precondition
  (`tests/low64.rs`). No other of the 900 real functions changes its
  reading or its refusal.
- **Two-word `i64` values (#496, `src/two64.rs`, `src/two64_groups.rs`).**
  When the reading and the low-word reading refuse a function with no
  slice capacities, the parser reads it a third time, and takes that
  reading only when `two64::check` holds. Each `i64` value `%v` is two
  32-bit words, `%v.lo` (bits 0 to 31) and `%v.hi` (bits 32 to 63). The
  form: an `i64 noundef` parameter (the two parameters `%v.lo`, `%v.hi`);
  `sext i32` to `i64`, `add`, `mul`, `ashr` by a constant from 1 to 31,
  `sdiv` by `2^k` (`k` from 1 to 31), `select` of two constants and
  `llvm.smax`/`llvm.smin` at 64 bits, on such values or constants; `icmp sgt` and `trunc` to 32
  bits or fewer read them. Each 64-bit instruction is a fixed group of
  32-bit instructions on its line (its other values `%v.t1`, `%v.t2`, ...;
  `two64_groups` states each group): `add` with the carry of the low words,
  `ashr` with the high word's low bits shifted in, `smax`/`smin` and `icmp
  sgt` by the high words (signed) and then the low words (unsigned),
  `sext` with the high word `0 - (a >> 31)`, `select` as a mask (`b ^ ((0 -
  zext c) & (a ^ b))`, no product; the mask is poison when an arm is, where
  LLVM's `select` is not, so an arm that is a value is refused), `sdiv` by `2^k` with the bias `2^k - 1`
  of a negative dividend, and `mul` from the four products of the low
  words' 16-bit halves (each below `2^32`) plus `a.hi * b.lo + a.lo * b.hi`
  for the high word. The function is then a 32-bit function, and the rule
  table lifts it as it is. Refused by the form, by name: any other 64-bit
  instruction (`sub`, `lshr`, an `icmp` other than `sgt`, a `zext` to
  `i64`, a `select` with an arm that is a value, ...; most refused by the 32-bit reading itself, `type i64`), a
  `poison` operand, a 64-bit parameter other than `i64 noundef %v`, an
  array, a value read but not defined (a 64-bit value read outside its
  words), and a group's name that the function defines already. A refusal
  of this reading adds nothing to the function's refusal: 895 rows of the
  900-function scan stay byte-identical (the 2 low-word rows among them),
  and the 5 that change are the functions it lifts (main 136, after 141). The real programs (`tests/two64.rs`, `tests/two64_mul.rs`):
  `fir::round_sat_q15` and `iir::round_sat_q14` (the workloads crate: 24
  compute statements, 22 ancillas, 49 R-MIR instructions, 366 PISA-T
  words), and `quant::saturating_rounding_doubling_high_mul` (3 copies: the
  workloads crate, the kernels fixture's `kernels::quant`, and
  `kernels::refused_wide`, which inlines it: 66 compute statements, 51
  ancillas, 133 R-MIR instructions, 1,106 PISA-T words). Each runs equal to
  the workload's function on the R-MIR interpreter and the emulator,
  forward and backward (269 inputs each for `round_sat`, the saturation
  edges, the rounding ties and the carries into the high word among them;
  369 pairs for the product, every pair of 13 edge words among them), and
  on core.bend at 4 starts each.
- **The 64-bit division by a constant (#498, `src/two64_div.rs`).** In
  the two-word form, `sdiv` and `srem i64 a, d` for a constant `d` from 3
  to `2^31 - 1` that is no power of two, and `ashr i64 a, 63` (the sign
  word in both words). The group: the magnitude `|a|` (with the carry of
  its low word), a restoring division of `|a|` one bit per stage from bit
  `63 - k0` (`k0 = bits(d) - 1`; each stage `y = fshl r, s, 1`, `g = icmp
  uge y, d`, `m = sext g`, `r' = y - (m & d)`, and for `sdiv` `q' = fshl
  q, m, 1`), then the result negated when `a < 0`. No `udiv`: a 32-bit
  `udiv` by a constant is a restoring division in the lifted program and
  `bvudiv` in the reading, which Z3 does not link. The real program is
  `q16::wrap_angle` (`div_euclid` by `2 PI = 411,774`: 46 stages; 643
  compute statements, 533 ancillas, 1,287 R-MIR instructions, 19,242
  PISA-T words): it runs equal to the workload's function on the R-MIR
  interpreter and the emulator, forward and backward, at 233 inputs (each
  multiple of `2 PI` that `a + PI` reaches at the ends of `i32` and around
  0, minus `PI`, with ±1 and ±2; the ends of `i32`; 0 and ±`PI`; 200 other
  words), and on core.bend at 4 starts (`tests/two64_div.rs`). Refused by
  name: `srem` by `2^k`, a negative divisor or one of `2^31` or more, a
  divisor that is a value, `ashr` by 32 to 62. The re-scan of the 900 real
  functions: 899 rows byte-identical, `wrap_angle` lifts. Since #500 the
  kernels fixture has a copy (`kernels::q16::wrap_angle`, below), so the
  solver suite proves its backend certificates too.
- **A line's tail (#503's second re-check, `src/line.rs`).** Every
  line the lifter reads (the reader's, the local arrays', the slice
  pointers') goes through `line::text`. The comment starts at the first
  `;` outside a quoted string (`%"a;b"`, `!"a;b"`). The tail starts at
  the first `,` outside quotes and brackets that `!` follows (white space
  between, or none), and must be one or more attachments `, !kind !N` or
  `, !kind !{...}` (balanced braces, quote-aware), then the end of the
  line; anything else there is a second instruction LLVM reads, and the
  line is refused: `text after a metadata attachment`. Attribute groups
  `#N` are the call's own text, before the tail. In the 912 real
  functions (and the debug-info fixture) every tail is one to five
  `, !kind !N`; the re-scan changed no row. A line refused so reads as no
  text in the local arrays' pass, so it passes through as it is and the
  reader refuses it. Two instructions on one line with no attachment
  between them (two stores) are refused by the gate (#509, below).
- **The gate: an allow list for every function (#503's fourth re-check,
  #509; `src/gate.rs`).** Every line of every function the reader takes
  (the `define` line, each label, each body line, each blank line and
  debug record, the `}`), after the comment cut and the tail parser, must
  lex into LLVM's tokens (`lex`: total over any text) and match ONE
  production of `gate::PRODUCTIONS`, token by token, to its end; else the
  reader refuses the function at that line, before any other reading.
  The 24 productions are the line shapes rustc writes in the real
  functions both readers take (#509's scan: 154 functions, 5,566 lines,
  and the kernels fixture with debug info): `define`, `label`, `end`,
  `blank`, `binary`, `icmp`, `select`, `cast`, `intrinsic`, `phi`,
  `load`, `store`, `getelementptr`, `alloca`, `insertvalue`, `lifetime`,
  `memcpy`, `assume`, `scope`, `panic`, `br`, `ret`, `unreachable`,
  `debug`. An operand is a type, then flags and attributes from its
  kind's explicit set in LLVM's order (`nuw nsw` for `add`, `exact` for
  `lshr`, `disjoint` for `or`, `samesign` for `icmp`, `nneg` for `zext`,
  `nsw` for `trunc`, a pointer parameter's 13 attributes), then ONE value
  token: a local name, a global name, an integer as LLVM prints it for its
  type (signed, in range, no leading zero, never `-0`; `true`/`false` for
  `i1`), or one of the kind's keywords (`poison` in a `phi`). `align` is a
  power of two up to `2^32`. No constant expression is an operand, but the
  one a real panic call passes (`inttoptr (i64 N to ptr)`). A name holds
  only `[-$._A-Za-z0-9]`, and a line that matches must be byte for byte
  LLVM's printing of its tokens (`gate::printed`: two spaces before a body
  line and four before a debug record, one space between tokens, none
  before `(` `)` `]` `,` or after `(` `[`, a phi's brackets spaced, ` (`
  after a constant expression's opcode, `c"..."` and `"k"="v"` glued, a
  name unquoted). So every text split after the gate (`" = "`, `' '`,
  `'@'`, `'('`, the commas of `parse::parts`) cuts the line exactly
  between the gate's tokens. A function the local arrays' pass rewrites
  must also keep to #503's nine shapes (`gate_touched`).
- **The module's text (#509, its review and its re-check,
  `src/gate_text.rs`, `src/lex_line.rs`).** Each reader finds a `define`,
  a global, a `declare`, an attribute group and the data layout by raw
  text lines and cuts a comment at `;`, where LLVM's lexer reads bytes
  and tokens. What holds: on every line of a function a reader takes,
  and on each module line it depends on, the productions (below) match
  the line token by token to its end, which stops a second instruction
  or entity there. On every other line the text rules below refuse a
  second entity or instruction, whether it starts with a separate token
  or is glued to the token before it (#516 closed the three shapes of
  #509's third review: F1, a word glued to a number or a numbered name,
  `!7define`, `4store`; F2, a second instruction that has a value,
  `… align 4 atomicrmw xchg …`; F3, an id written another way, `#03`
  after `#3`). The rules, each refusing by name at its
  line:
  - **bytes:** `\n` and the printable ASCII bytes ` ` to `~` only
    (`a byte outside the module alphabet`). A bare `\r` ends a comment
    for LLVM but not for the readers (the review's cr01 hid a second
    store, e03r a string's opening line); a tab, form feed, NUL or a byte
    past 0x7E is refused too. rustc writes none: strings and names print
    such bytes as `\XX` (the 8 real modules: 0 such bytes);
  - **strings:** no string is open at a newline (e01, e03);
  - **every line lexed to its end** (`a module line that does not
    lex`): each line, the bodies of functions no reader takes and the
    metadata included, its `;` comment cut, is read into tokens of
    LLVM's classes; a character that starts none is refused. Each token
    ends where LLVM 23.1.1's `LLLexer` ends it (#516): `%N`, `@N`, `!N`,
    `#N` and an integer at their digits, a type `iN` at its digits, a
    keyword at its last letter, digit or `_`; two tokens of which neither
    is punctuation must have a space between them (`two tokens with no
    space between them`; rustc glues only `c"..."`), and an id (`%N`,
    `@N`, `!N`, `#N`, a label `N:`) must be LLVM's printing of its number
    (`a number of a name or label not as LLVM prints it`: LLVM reads
    `%02` as `%2` and wraps `#4294967297` to `#1`). A quoted label
    `"x":`, a `$` (a comdat), a `+` before no `inf` and a word LLVM cuts
    after `cc` are refused by name. `/` starts no token, so no block
    comment opens (rustc's LLVM 23 reads `/* */`), and a bare `!` must
    open `!{` (LLVM reads `! 0 = !{}` as an entity). No line ends with a
    space;
  - **line kinds, one entity per line:** at the module level a blank
    line, a `;` comment, `source_filename = "s"`, `target datalayout =
    "s"` and `target triple = "s"` (each whole), `@name = `, `declare …
    @f(`, `define … @f(… {` (`{` its last token), `attributes #N = {`,
    `!name = `, each at column 0; in a body (from `define` to the line
    that is `}` alone) an indented line, a label alone, a `;` comment or
    a blank line. After a line's own start no token starts another
    entity (a word of `STARTS`, which with the names followed by `=` is
    LLVM 23.1.1's `parseTopLevelEntities` list, `src/gate_words.rs`), and
    outside brackets no label and no instruction word of LLVM 23.1.1's
    `parseInstruction` (69 words with `tail`, `musttail`, `notail`; with
    a result or not, since LLVM numbers an instruction written without
    `%N =`), but a constant expression's opcode followed by its flags and
    `(` (the real IR's 20 `inttoptr (` and `getelementptr inbounds nuw (`
    operands). Every line's brackets
    balance, but a `define`'s last `{`, the `}` line and a `switch`'s
    `[` … `  ]`. An indented module line (the review's dl01) or a joined
    one (the re-check's dl02: a big-endian layout after the `target
    triple` line) is refused;
  - **header order:** the target lines before the first global,
    `declare`, `define`, attribute group or metadata line;
  - **the data layout:** exactly one line, rustc's x86-64 layout, for any
    function (not only one with a table);
  - **one definition per name:** no global, `declare` or `define` name,
    attribute group or metadata name twice (the lexer has made every id
    LLVM's printing of its number, so text equality is LLVM's), and no
    Rust path that two `define`s match.
- **The module lines (#509, `src/gate_module.rs`).** Then each module
  line a function depends on must be one production whole and LLVM's
  printing of its tokens: each table a `getelementptr` or a copy reads
  (`@g = private unnamed_addr|local_unnamed_addr constant [N x i8]
  c"...", align N`, its string LLVM's printing of N bytes), the `declare`
  of each function a panic calls, and the attribute group it names; else
  the function is refused, naming the module line. So a function line
  is read as LLVM reads it because of three allow lists together: the
  bytes, the line kinds, and the productions with the printing rule, and
  the name table (below) checks each name against its definition. What
  they do not check: anything in a line the readers never read (another
  function's body, metadata). The rules
  before the gate (names, escapes, tails, the slice and store rules) stay
  as a second line, each with a near miss the gate takes
  (`tests/support/rules_ir.rs`); #516 removed the table rules the
  `global` production and the layout rule replace (another linkage,
  another initializer, a big-endian layout) and the aggregate field-width
  rule the `insertvalue` production replaces, and the table reader now
  cuts a line at its last `, align` (a string may hold that text). A
  line of no production is refused with the name of its construct
  (`src/gate_construct.rs`, #516: `a call`, `intrinsic `llvm.NAME``,
  `instruction `OP``, `` `load i64` ``, `a `ptr` parameter with
  `dead_on_return``, `a `i64` result`, …), the same words as
  recant-smt's. recant-smt's `llvm_gate` and `llvm_gate_text` are the
  same rules, written apart; a differential fuzz of the two finds no
  difference (the PRs of #509 and #516).
- **The type of each name (#566, `src/gate_names.rs`).** After every
  line of a function is a production, and before its module lines, each
  local name must be defined once in the function, and each use of it
  must be at the type of its definition. Two passes over the gated lines
  (a loop's `phi` uses a value defined later): (1) the definitions, each
  parameter at its first token (`sret([N x i8])` and `range(iK …)` in
  its attributes name other types), each label as `label`, each `%v =`
  at its production's result type (`icmp` `i1`; `getelementptr`,
  `alloca` `ptr`; `insertvalue` `{ i32, i32 }`; a cast the type after
  `to`; `select` its second type word; an intrinsic call the type before
  the callee; `binary`, `load`, `phi` the first type word); (2) the uses,
  each local name at the type word nearest before it on its line (a
  `phi`'s block slot `, %b ]` a `label`; the operand with no type word
  of its own has the type of the one before it). Globals (each a `ptr`,
  taken only where a `ptr` goes) and constants (typed by the
  productions) need no entry. The refusals, at the line:
  `a local name used at another type than its definition's: `%x` is
  `i1`, used as `i32``; `a local name defined twice in the function:
  `%x`` (a label and a value of one name too: LLVM has one namespace for
  both); `a local name with no definition in the function: `%x` (used as
  `i32`)`. LLVM's parser rejects each such text, and before #566 the
  readers read it: a `select` whose condition is an `i32` was lifted
  (the condition a whole word) and passed the structural check (#566's
  finding on main; since #572 that check refuses such a reading on its
  own, recant-smt's `lift_struct_widths`). Every swap of two values of different types in a
  line of a real function both readers take is now refused by both
  readers, and `llvm-as` rejects each (the opt-in oracle
  `opt_in_rustc_llvm_rejects_every_swap_and_both_readers_refuse_it`:
  2,180 swaps on x86-64, 2,695 on RV32IM); no real function is refused
  and every reading and lifted program is unchanged. Not covered (no
  name is used at another type): two names of one type swapped (another
  program, which LLVM accepts), and the `ret` type against the
  function's result type (the reader's own signature rule refuses `ret
  i8` in an `i32` function). recant-smt's `llvm_gate_names` is the same
  rule, written apart. Near misses: `tests/support/names_ir.rs`.
- **Metadata attachments, node schemas, and transitive `!N` definitions
  (#594, `src/gate_meta.rs`, `src/gate_meta_di.rs`,
  `src/gate_meta_nodes.rs`, `src/gate_flow.rs`, `src/gate_decl.rs`,
  `src/gate_module.rs`, `src/lex_line.rs`).** `lex_line` refuses empty
  quoted `%""` module-wide (`a `%` with no name`); `gate_decl` and
  `gate_module` wrap multi-token `||` alternatives in `c.attempt(...)`
  (#598) and refuse trailing `, !...` on `declare` and `attributes`
  lines (`gate_meta` refuses trailing `, !...` on `#dbg_*` lines).
  `gate_meta` checks ordered non-duplicate attachments on `define`
  (`!dbg` -> `distinct !DISubprogram`, `!guid` -> `!{i64 <sint64>}`),
  module globals (`!dbg` -> `!DIGlobalVariableExpression`, `!guid` ->
  `!{i64 <sint64>}`), and body lines (`!dbg` -> `!DILocation`, `!prof`
  -> `branch_weights` tuple with optional `!"expected"` on `select` and
  conditional `br i1`, `!llvm.loop` -> self-referential `distinct !{!N,
  ...}` on `br`, `!alias.scope` and `!noalias` -> scope lists over
  `distinct` scope/domain tuples on memory/call/intrinsic ops, and
  `!noundef` -> `!{}` on `load`, plus single-scope lists on
  `noalias.scope.decl`). `gate_meta_di` requires tight `key:` labels
  (no space before `:`) and checks ordered non-duplicate field schemas
  and integer bounds on `!DILocalVariable`, `!DIBasicType` (inline or
  numbered), and `!DILocation` (walking `inlinedAt` chains with cycle
  rejection). `gate_meta` and `gate_meta_nodes` parse every transitively
  reached `!N` definition seeded from the function and its referenced
  globals: `[distinct ]!{...}` tuples (`!N`, `!"..."`, `null`, typed
  `i8`/`i16`/`i32`/`i64`/`i128` integers) and all 17 `!DI*` heads
  (`!DILocalVariable`, `!DILocation`, `!DIBasicType`,
  `distinct !DICompileUnit`, `!DIFile` with paired checksum fields,
  `!DISubprogram` requiring `distinct` iff `DISPFlagDefinition`,
  `!DILexicalBlock`, `!DILexicalBlockFile`, `!DISubroutineType`,
  `!DIDerivedType`, `!DICompositeType`, `!DIEnumerator` with
  non-negative unsigned values, `!DISubrange`, `!DINamespace`,
  `!DITemplateTypeParameter`, `!DIGlobalVariable` with non-empty `name`,
  and `!DIGlobalVariableExpression`; LLVM `Verifier` rules (single-node
  or cross-node) beyond attachment, `#dbg_*`, `inlinedAt`, and `var`
  target checks are out of scope). `recant-smt`'s `llvm_gate_meta`,
  `llvm_gate_meta_di`, and `llvm_gate_meta_nodes` enforce the same
  rules, written apart (`tests/support/aimed_meta_ir.rs`,
  `tests/support/aimed_meta_body_ir.rs`,
  `tests/support/aimed_meta_di_ir.rs`,
  `tests/support/aimed_meta_nodes_ir.rs`, `tests/grammar.rs`,
  `tests/llvm_as.rs`).
- **Intrinsic and personality `declare`s and `attributes #N` groups
  (#583, `src/gate_decl.rs`, `src/gate_text.rs`, `src/lex.rs`).**
  `lex` reads `...` and glues `:` after `memory(...)` location words;
  `gate_decl` checks exact rustc `declare` shapes for every `@llvm.*`
  intrinsic a gated function calls (`assume`, `noalias` scope,
  `lifetime.{start,end}.p0` with `captures(none)`, target `memcpy`,
  matching-width `scmp.iK.iK` returning `range(iK -1, 2) iK`, and 9
  intrinsics at `i8`/`i16`/`i32`/`i64`), `@rust_eh_personality` on
  x86-64 when `define` names it, and panic callees, matched by
  canonical `@name` (`#591`). Every `attributes #N` group named by
  those `declare`s, `define`, or panic call sites must have a
  non-empty ordered attribute body (refusing `memory(none, ...)`),
  effective `argmem` `write`/`readwrite` when `define` has a
  `writable` parameter, and only the target's narrow panic attribute
  words on panic callees and panic call sites (refusing `willreturn`,
  `speculatable`, and `memory(...)`). `recant-smt`'s `llvm_gate_decl`
  enforces the same rules, written apart
  (`tests/support/aimed_decl_ir.rs`, `tests/grammar.rs`,
  `tests/llvm_as.rs`).
- **Canonical top-level entity names for `TWICE` (#591, `src/gate_text.rs`,
  `src/lex_line.rs`).** `lex_line` refuses empty quoted `@""` names
  (which LLVM numbers as `@0`) and `\00` NUL escapes inside quoted `@`/`%`
  names; `entity` extracts the first `@` or `!` token outside string literals up
  to its closing quote or first non-identifier byte (` `, `(`, `=`, ...), refuses
  module-level `!"..." = ...`, and canonicalizes quoted and `\HH`/`\\`-escaped
  `@` names to match unquoted `@` names while keeping numbered `@N` distinct from
  named `@"N"`. `recant-smt`'s `llvm_gate_text` and `llvm_lex_line` enforce the
  same rules, written apart (`tests/support/text_ir.rs`, `tests/grammar.rs`,
  `tests/llvm_as.rs`).
- **Debug-record metadata kinds (#582, `src/gate_module.rs`).** Each `#dbg_*`
  record's variable metadata token (`arg 1`) must resolve to a module
  `!DILocalVariable(...)` node (optional `distinct`), and its location metadata
  token (`arg 3`) must resolve to a `!DILocation(...)` node (optional
  `distinct`), each with a non-empty balanced `(...)` body (its inner
  fields are checked by #594) and nothing outside
  comments after `)`, refusing swapped or wrong metadata kinds (`the debug
  record metadata `!N` is not a `!DILocalVariable`` / ``!DILocation``).
  `recant-smt`'s `llvm_gate_module` enforces the same rule, written apart
  (`tests/support/aimed_ir.rs`, `tests/grammar.rs`, `tests/llvm_as.rs`).
- **Panic-argument global shapes and alignments (#584, `src/gate_module.rs`,
  `src/gate.rs`).** Each `@g` passed as a panic argument must match either
  `MODULE`'s byte-array `global` production (`[N x i8] c"...", align P`) or
  `panic_location` (`@g = private unnamed_addr constant <{ ptr, [N x i8] }>
  <{ ptr @f, [N x i8] c"..." }>, align P`, with matching byte counts, power-of-two
  alignment, tight `<{` / `}>` token printing, and `@f` itself defined in the
  module as a byte-array `global`), while `memcpy` / `getelementptr` tables still
  require `global` alone. `recant-smt`'s `llvm_gate_module` enforces the same
  rule, written apart.
- **Block terminators, `#dbg_*` placement, and implicit entry parity (#581,
  `src/gate_phi.rs`, `src/parse.rs`).** Every function has at least one block,
  every block ends in a terminator (`br`, `ret`, `unreachable`), and every
  `#dbg_*` record precedes an instruction in its block (refusing `#dbg_*`
  before the first label, after the last terminator, or between a terminator
  and a label at the gate); an implicit entry block computes its numeric slot
  as `max(param_slot + 1)` across unnamed numeric parameters (handling gaps as
  LLVM does), matching `recant-smt`'s `llvm_ir` reader (`tests/support/phi_order_ir.rs`,
  `tests/names.rs`).
- **Phi entries and numbered value order (#578, `src/gate_phi.rs`,
  `src/gate_names.rs`).** Each `phi` sits at the top of its block and has one
  entry for each incoming branch edge of its block and none for another block,
  no `phi` sits in the entry block and no branch targets the entry block, and
  two entries for the same predecessor hold the same value; unnamed numeric
  parameters, labels, implicit blocks (consuming a slot without adding a
  targetable label; debug records skipped) and local definitions stay in LLVM's
  monotonic slot order (`id >= next; next = id + 1`). Across 1,208 x86-64 and
  1,176 RV32IM real definitions at `debuginfo=0` and `debuginfo=2` (4,768 rows
  total), 0 rows change and every accepted reading and lifted program is
  hash-identical. recant-smt's `llvm_gate_phi` and `llvm_gate_names` enforce
  the same rules, written apart. Near misses and agreements:
  `tests/support/phi_order_ir.rs`.
- **Names by LLVM's rule for quotes (#503's third re-check,
  `line::names`).** A `"` opens a name only right after `%` or `@`, and
  the name closes at the next `"` (no `\"`). In a function the local
  arrays' pass rewrites, any other `"` on its `define` line or its lines
  (a string attribute `"x"="y"`, a `c"..."` constant, a quoted label) is
  refused: `a quoted string that is not a name`. A string could start a
  false name at a `%` inside it and hide a real name from a scan: a
  parameter named with an escape, used plainly, lifted wrong and proved
  (a01). Every scan of the pass reads names this way (the copy-name
  clash set, the escape refusal, a value's definition, a pointer
  operand, the uses of a local array), and the clash set is every `%`
  name of the function and its labels, so `%"memcpy.12.0"` and
  `%memcpy.12.0` are one name. The 912 real functions have no such
  string in a function the pass rewrites (the re-scan changed no row).
- **Local arrays and copies (#503, `src/local.rs`).** Before the reader
  reads a function, `local::rewrite` rewrites its lines. A copy `call void
  @llvm.memcpy.p0.p0.i64(ptr %d, ptr %s, i64 L, i1 false)` with `L` a
  constant multiple of 4 is `L / 4` moves of a 32-bit word at byte `4 k`
  of both sides, in order. A local array is `%a = alloca [N x i8], align
  A` whose every use is a `getelementptr [inbounds] [nuw] i8` at a
  constant index from it (inside its `N` bytes), `llvm.lifetime.start.p0`
  or `end.p0` of the array itself, or a side of a copy at a multiple of 4
  bytes, all in one block: rustc's buffer that copies fill and empty. No
  caller sees it, so it is placed nowhere (no data word, no store
  variable): its lines are dropped, and in its one block, where the lines
  run in order, a copy out of it moves the words that the copies into it
  set last. Its words start unset, as LLVM's do (`undef` until stored), and
  a lifetime marker unsets them again: a copy of an unset word is refused
  by name, so no claim reads one and the certificates waive nothing for
  it. A copy's side that is no local array becomes
  `%"memcpy.<line>.<k>.src" = getelementptr inbounds nuw i8, ptr %s, i64
  4k` and `%"memcpy.<line>.<k>" = load i32` (or `...dst` and a `store
  i32`), which the reader then takes under its own rules (an array, a
  constant table, the return slot) on the copy's line; a word of an array
  read by a copy is the input `memcpy.<line>.<k>`, so the caller passes
  such an array as 32-bit words (little-endian, as every array's words are
  its access width). Refused by name (each `alloca` line of the function
  names the reason, and no line of it is rewritten): an `alloca` of no
  byte array (`[12 x i32]`, two arrays, another address space), a pointer at a run-time or
  outside offset or in steps other than bytes, a use in a second block, a
  copy's word misaligned or past the array, a copy of a word before a copy
  sets it, a lifetime marker inside the array, a copy within one array or
  of bytes that are not whole 32-bit words, a copy longer than a side's
  stated `dereferenceable(N)` or than 65,536 bytes, or copies of more
  than 65,536 bytes in all in one function (bounded before any line is
  written), text after a copy's or a lifetime marker's call (LLVM reads a
  second instruction there; only attribute groups `#N` may follow), a
  name written with an escape (`%"a\2Eb"` is `%a.b`) in a function this
  pass rewrites (#503's re-check: it hid a clash), an offset past `2^32` bytes (checked arithmetic), and any other use of the
  array's pointer: a `load` or a `store` through it (no real program has
  one yet), a store of the pointer, a call, an `invoke`, a `phi`,
  `llvm.memset`. A copy of no constant length, a volatile copy, a copy of
  other than whole words with no local side, and a copy whose names the
  function defines (its parameters' and its block labels' names
  included: #503's review and re-check) stay calls, refused with the
  reason. recant-smt reads
  the same form apart (`llvm_alloca`). The real program is the workload
  suite's `chacha20::initial_state` (3 copies: the workloads crate, the
  kernels fixture, the arrays fixture): rustc keeps its state in a 48-byte
  `alloca`, fills it from the constant `expand 32-byte k` and the key by
  two copies and copies it into the return slot by a third. It lifts as
  64 IR instructions, no ancilla and no statement (its 16 result words are
  its inputs: the counter, the key's 8 words, the nonce's 3 and the
  table's 4, consumed in place), with three arrays in the data memory
  (`key` 8 words, `nonce` 3, the table 4: `msize` 15), and runs equal to
  the workload's function on the R-MIR interpreter, the backend and the
  emulator, forward and backward, at RFC 8439 §2.3.2's inputs and 22 more,
  and on core.bend at 4 starts (`tests/locals.rs`). The re-scan of the 912
  real functions: 741 rows byte-identical; 3 lift (main 143, after 146);
  the 167 other functions refused first for `alloca` name the first use
  this form does not take (a store into the array 75, a call or `invoke`
  57, a pointer stored into it 21, a second block 7, a load 4, a `double`
  stored 3); `PidQ15::new`'s copy is read, and its refusal moves to its
  `store i64 0`.
- Types `i1`, `i8`, `i16`, `i32`. A value of width `w` is held in a 32-bit
  word, zero-extended; each operator that can carry past bit `w - 1` is
  masked (`ops` gives every rule). The inputs must be zero-extended too:
  `Lifted::store` cuts them; a caller that loads the store itself (the
  backend, `recant_mir::interp::run`) must do the same.
- `add sub mul xor and or shl lshr ashr` (shifts by constants and by
  run-time amounts, below: Shifts by a value), `icmp` (all ten predicates), `select`, `zext sext
  trunc freeze`, `phi`, `br`, `ret`; the intrinsics `llvm.fshl`/`fshr`
  (rotations and funnel shifts), `llvm.umin/umax/smin/smax`,
  `llvm.abs`, `llvm.bitreverse`, `llvm.scmp` (operands of the result's
  width) and `llvm.ctpop`, each a rule of `rules::RULES`;
  `llvm.assume` is a hint and `#dbg_` records describe the code; both
  are dropped. Flags (`nuw nsw exact disjoint
  nneg samesign`) only add poison cases and are ignored; `poison` and
  `undef` operands read as 0. Division by zero is immediate undefined
  behaviour in LLVM: the lifted program gives some word there, and the
  checker states a nonzero divisor as a precondition, by name
  (`pre_*divide_*`).
- A guarded panic (#212): a conditional branch to a block that calls a
  function the module declares `noreturn` (rustc's
  `panic_const_div_by_zero`, `panic_fmt`), then `unreachable`. The lifted
  program has no panic path: the branch is a jump to its other target,
  and the guard is a precondition the lifter states (`Lifted::panics`:
  the block, the condition, the value that panics, the callee). The
  checker reads the branch apart from the lifter, asserts the
  precondition by name (`pre_*panic_*`), claims that no run panics, and
  refuses a lifted program that does not state exactly its guards. A
  jump to a panic block with no guard, a branch whose both targets panic,
  a phi of a panic block, a panic in the entry block and a panic block
  no branch reaches are refused.
- Arrays and scalars passed by reference (#360, `src/memory.rs`): a
  parameter `ptr noalias ... dereferenceable(N)` (rustc's `&mut [T; n]`,
  `&[T; n]`, `&mut T`), `load` and `store` of words at constant byte
  offsets into it (through `getelementptr [inbounds] [nuw] i8` or `[S x
  i8]` with a constant index). The lifter proves each index bound on
  constants (aligned, `offset + w / 8 <= N`); each word is loaded at most
  once, stores are in the block that returns, and no load of a word
  follows its store. The touched words are then inputs and the stored
  words results of a scalar function (below, The data memory). Without an external
  capacity, a slice (`&[T]`, `&mut [T]`: rustc's named `ptr %x.0, i64 %x.1`
  or unnamed `ptr %0, i64 %1`) is refused by name with both parameters
  (#466, #471), while non-slices (`{*const u8, u64}` by value, `Option<&[u8]>`,
  `(&u8, usize)`) keep their non-slice refusal. With `lift_with` (#471,
  `src/slice.rs`), each read-only `&[T]` (`readonly`, element size 1, 2 or 4
  bytes from the length's `range(i64 0, HI)`) given `(ptr_name, capacity)`
  (`capacity >= 1`, `capacity * elem_bytes <= u32::MAX`, `msize <= u32::MAX`) is placed
  in its own copy-in region of `capacity` words in the data memory (the caller
  copies each Rust `&[T]` into its region, so overlapping caller slices occupy
  disjoint regions), `Lifted::slices` states `Slice { ptr, len, capacity }`
  (`len <= capacity`), the length is an R-MIR input, and `i64` values proven
  below `2^32` from `capacity` (`phi`, `add`, `and` with a constant, `icmp eq`,
  `trunc i64 to i1` without `nuw`/`nsw`, slice `load`) are kept in 32-bit
  words; `&mut [T]` and stores into slices are refused by name.
- Run-time loads (#361, #368): a `load iN` through `getelementptr T, ptr
  %q, i64 (zext iK %x)`, `%q` at a constant byte offset into an array the
  function never stores (a read-only parameter, or a constant global
  table, `table`), `T` a step of `N / 8` bytes (`i8`, `[2 x i8]`, `[4 x
  i8]`). The lifter bounds `%x` on its form (below `2^K`, at most `C`
  for `and %y, C`, at most `(2^K - 1) >> C` for `lshr %y, C`) and needs
  the bound below the words left from the element `k` the pointer steps
  from; the load is `Op::Load`, emitted `v ^= m[a]` (MXOR) where with
  `len` the remaining words from `k` on a fixed-size region,
  `store::bounded_address` (#490) forms `base + k` (`len == 1`),
  `(base + k) + (x & (len - 1))` (`len > 1` a power of two, leaving the
  address visibly below `msize` for the backend), or `(base + k) + x`
  (any other `len`, and every slice load).
  The certificates prove the bound again on the checker's reading.
- **Stores at a run-time index (#387, `store`):** `store iN %v` through
  such a pointer into an array parameter, with the same bound and step
  rules. The array is written: each of its words is an input and a
  result, the program works on its shadow (after the arrays in the data
  memory, filled by `x <=> m[s + i]` and copied out by `out ^= m[s + i]`),
  and each store is `h ^= v; h <=> m[a]`, `h` a fresh history word that
  takes the overwritten word, so `inv(C)` gives it back. Such stores may
  sit in any block (a branch's arm too), and loads of the array read what
  the stores left. A written array reached at a constant index, and a
  store in any loop (no certificate covers one yet, #403), are refused.
  `llvm.experimental.noalias.scope.decl` is dropped: it scopes alias
  metadata, which only adds undefined behaviour.
- Anything else is `Error::Unsupported` naming the construct and its line:
  a run-time index the lifter cannot bound
  below the words left (`a run-time index into an array`), a step that is
  not the load's width, a run-time index into an array the function
  stores, a store into a constant global, a global that is not `constant`
  or whose initializer is not definitive, an access past an array, at an
  offset of 2^32 bytes or more, or of two widths in one array, a store
  outside the block that returns (a panic block's included), a word
  loaded twice, a load of a word after its store, any other pointer
  parameter (refused before the body is read), an `alloca` outside the
  local-array form (above), any other call, any float instruction or type, `i64`
  and wider, `switch`, `invoke`, `unreachable` but after a `noreturn`
  call.

## The reversible embedding

The store is the inputs, then the outputs (`out`, or `out0`, `out1`, ...
for a function of several result words: a returned aggregate or return
slot, `src/parse_ret.rs`), then the ancillas; all start at 0 but the
inputs. The program is

```text
C;  out ^= r;  inv(C)
```

(one copy per result word) where `C` is the compute half, `r` the returned
value and `inv(C)` the
statements of `C` inverted (core.bend's `inv`: `+=` and `-=`, `rotl=` and
`rotr=` swapped, `^=` its own inverse, the `if` condition and assertion
swapped, a loop's entry assertion and exit condition swapped) in reverse
order. `inv(C)` returns every ancilla to 0, so a forward run maps
`(x, 0, 0)` to `(x, f(x), 0)` with no garbage, and a backward run maps
`(x, y, 0)` to `(x, y ^ f(x), 0)`; from the forward run's end it gives the
start back.

**The closed-form erase (#762).** A copy-contract function of exactly one
in-place loop (no unrolled loop, no tail-duplicated copy, no stored array
word) whose stated pass count is a counter by 1 to a constant or a slice
counter to the slice's length may end with `C; out ^= r; E` instead
(`Lifted::erased`, `src/erase.rs`). `E` gives every ancilla its 0 back
from the inputs, the outputs and the ancillas not yet erased, in reverse
order of `C`'s writes and mirroring `C`'s branches: the loop's counter and
counter phi by their closed-form exit words (`k -= n` and `i -= end` for a
counter loop; `k -= len` and `i -= len` for a slice loop), its
clean temporaries are 0 already, and each other state word from the output
that holds it (`x ^= out ^ K`). The loop runs once, not twice. `C` must
change no input, so the lifter walks again with the inputs kept when its
first walk updated one in place (charged once more); on any failure it
keeps the first walk's `inv(C)`, so every other program is unchanged.
`crc32::checksum` and `suite::checksum::crc32c_word` are erased.
An erased slice loop then takes the countdown form (#787, below).

**The consuming contract (#263).** A bijection made of updates in place
(the walk makes no ancilla, and the 32-bit result words are a permutation
of the inputs) is lifted as `C` alone, `x → f(x)`, with no copy and no
uncompute half; `Lifted::outputs` says which input variable holds each
result word. The choice and its argument are stated once, in
`src/consume.rs`; `lift_copy` keeps the copy contract.

**Straight-line code (Bennett).** Each SSA value gets a fresh ancilla
`t`, computed once by `t ^= e` from its operands (an expression tree of
`ops`) and never written again until `inv(C)` clears it with the same
step. Nothing is overwritten, so every step is reversible however lossy
the operator.

**Branches and phis.** A conditional branch becomes
`if c then T else F fi c`. The condition is a value no arm changes (an
input or a Bennett ancilla; anything else is first copied into a `Cond`
ancilla), so it is also the exit assertion: it is true after the join
exactly when the true arm ran, and stays held until `inv(C)` uncomputes
it. Each arm runs to the branch's immediate post-dominator (the join). A
phi gets its own ancilla, and each edge into its block copies the
incoming value for that edge (`p ^= v`) at the end of the arm that takes
the edge, so the phi is written once on every path. A block that two arms
reach before the join (rustc's unrolled-loop epilogue) is emitted in each
(tail duplication, capped at 16 block emissions per block of the
function, in total); its ancillas are
shared (a loop's counter excepted: each loop emitted has its own), and
only one copy runs.

**Divisions.** `udiv` and `urem` are no R-MIR expression, with two
exceptions (`rules::div_const`, #366): a constant power of two is a shift
or a mask, and at 16 bits or fewer any other constant whose reciprocal
fits is a multiply by it, `q = (a * M) >> s` (Granlund and Montgomery) and
`r = a - q * c`, when `(2^w - 1) * M` stays below `2^32`: one 32-bit multiply and one shift
(every constant at 8 bits; at 16 bits 45,228 of the 65,519 that are no
power of two, 255 among them, not 7). That is one statement, as for any
operator. The rest take the steps: the product's high word built from
16-bit products, which they would need, has lemmas Z3 does not decide at
32 bits, and only the form whose product fits is swept at 16 (recant-smt
`lift_div_sweep`, worst 14.8% of the attempt limit). The two-word `mul`
group (#496) builds that high word from 16-bit products too; recant-smt
proves it by a plan of four small lemmas and their instances, not in one
query (`lift_two64_mul`: the one query is undecided at the attempt limit).

Every other division is a restoring division in place on two scratch
ancillas, the remainder `R` and the quotient `Q`. First `R ^= a`; then
for each bit `i` of the dividend, from the top, `Q ^= ((R >> i) < b) << i
^ 2^i` sets bit `i` of the quotient when `R >= b 2^i`, and `R -= b * (Q &
2^i)` takes `b 2^i` when it is set. No update reads the word it changes.
The compare shifts `R` down, never `b` up, so nothing carries out of the
word. The result (`Q` or `R`) is copied into the value's own ancilla,
then the steps run inverted, so both scratch ancillas are 0 again and the
next division reuses them (compute, copy, uncompute, in place). Two
scratch words, where one per bit (#158) spilled the store. A 32-bit
run-time `urem` or `udiv` alone in a function is now 2,672 PISA-T (10,806
and 14,648 before).

**Fewer steps under a dividend bound** (#797). By a constant `c` with no
reciprocal, when `divide_bound` bounds the dividend by `A` (one pass in
definition order: constants, `zext`, `and` and `lshr` by a constant,
`urem` by a constant, an `add` that cannot wrap, and a phi of bounded
values defined before it; never `nuw` or `nsw`), the quotient is below
`2^bits` for `bits` the length of `A / c`, and only the steps of bits
`bits - 1` down to 0 run. `adler32::checksum` at capacity 43 runs one
step per `% 65521`: 11,647 PISA-T on the pangram on the host (215,617
before), 13,877 on RV32IM (218,143).

**Shifts by a value** (#367). R-MIR's expressions shift only by a
constant, but its updates turn a word by a run-time amount (`rotl=`,
`rotr=`; the backend's five-stage rotation), and turning 1 left by `n`
gives `2^n`. Outside loops lifted in place a shift by a value is
`rules::shift_steps`, on the value's own ancilla `t` and an ancilla of its
own, `m` (`Role::Power`):

```text
m ^= 1; m rotl= n                      m = 2^n
shl:  t ^= a * m                       one multiply-accumulate, masked
lshr: t ^= a & (0 - m); t rotr= n      a's bits from n up, turned down
ashr: the lshr of a ^ s, then t ^= s   s the sign word
```

Both words keep their values to the end of the compute half (Bennett, no
copy and no undo: cheaper than shared scratch with an undo, 286 against
460 PISA-T on pcg_hash), and `m`, which holds no LLVM value, is stated so
at every loop top after it (`Walk::shift`, `relation::Holds`, never
`Zero`). For `n < w` the word is the shift; `n >= w` is poison, and the
word stays below `2^w`. pcg_hash fell from 2,364 PISA-T to 286 and
pcg_rxs_m_xs from 2,294 to 230. In a loop lifted in place the shift is
still its one expression (`ops::shifted`): the `|` over every `k < w` of
`(n == k) * shift_k`, the loop's pure value, exactly as before #367, so no
loop that lifted in place is refused (`tests/shifts.rs`'s fixture,
`tests/support/shift_loop.rs`). Funnel shifts by a value (`llvm.fshl`,
`llvm.fshr`, #608) step outside in-place loops as `rules::funnel_steps`
(`amt = n` at 32 bits, `n & (w - 1)` below; `m ^= 1; m rotl= amt`, then
`(a ^ b) * m` or `(0 - m)` at 32 bits and `(a << w) | b` below, 32-bit
`a == b` still `straight`'s rotation in place) and keep `ops::funnel`
inside in-place loops.

**Power-of-two population compares** (#608, `rmw::ctpop_cmp`,
`ops::ctpop_cmp`). Outside in-place loops, a single-use `llvm.ctpop(x)`
immediately followed by `icmp eq 1` (`ctpop.eq1`) or `icmp ult 2`
(`ctpop.ult2`) fuses into one expression on `x` (`(0 < x) & ((x & (x -
1)) == 0)` or `(x & (x - 1)) == 0`), giving `ctpop` no ancilla.

**Loops (in place).** A block that jumps to itself is a loop:

```text
from k == 0 do k += 1; U loop skip until c
```

`k` is a fresh counter, one for each loop emitted (a loop block that tail
duplication emits in two arms is two loops, with two counters): 0 on
entry, at least 1 on every return, so the
entry assertion holds exactly on entry; `inv(C)` counts it back to 0, where
the inverse loop's exit condition `k == 0` stops it. `c` is the exit
condition, read at the end of the body; in the inverse loop it is the entry
assertion, true at the state the forward loop exited in and false at every
earlier iteration's end. The loop's phis are its state, one ancilla each,
set on the entry edge and then changed only by `U`: the body's 32-bit
`add`, `xor`, `sub` and rotations of a state value that nothing later
reads, as `x += e`, `x ^= e`, `x -= e`, `x rotl= n`. Other body values are
pure and inlined into their readers. Every read checks that its variable
still holds the value it wants, and at the end each state variable must
hold its phi's back-edge value; anything else is `Error::NotInPlace`, not
a wrong lift. The choice is greedy (the first operand that qualifies), so
a loop that is reversible but needs a temporary, such as one that reads a
state word after the step that updates it, is refused too. Shifts (#198):
`lshr i32 u, 1` is the rotation `x rotr= 1` where `u` is even, so it is
in place there. Where `u` is a phi even at the loop's top (each edge into
the loop is taken only when `(u | …) & 1 == 0`), the rotation is in the
body. Where it is the back edge's value of `x`'s phi, with the loop going
on exactly while `u & 1 == 0`, the rotation is the loop's `r`
(`from k == 0 do k += 1 loop x rotr= 1 until c`), which runs only by the
back edge; the exit test reads the state before it. No per-iteration history is kept: a loop costs its state,
its counter, and no garbage. A loop that drops information each iteration
is refused, with one exception (#749, `src/inplace/crc.rs`): the
reflected-CRC bit step `x' = (x >> 1) ^ (c ? K : 0)`, `c = (x & 1) ^ d`,
with bit 31 of `K` set, in rustc's two RV32IM forms (a `select` of the
xored and the shifted word, `crc32::checksum`; or `xor` of
`select (x & 1) == 0, 0, K` and the shift, `crc32c_word`). It is a
bijection with `c` kept in bit 31: `rules::crc_step` emits
`[x ^= d;] x rotr= 1; t ^= x >> 31; x ^= (0 - t) & k; t ^= x >> 31` on a
clean temporary `t`, `k = K & 0x7fff_ffff`; when two or more steps of a
body share `k`, one more clean temporary `kp` holds it, hoisted (#777):
`kp ^= k` right before the loop and again right after it, never written
in the body, stated `Holds::Const(k)` at the loop's top (and `Any` at a
later top, being written). Eight form-A steps in a row whose
data bits are bits 0 to 7, LSB first, of one loaded `i8` (#765,
`src/inplace/crc_byte.rs`; `crc32::checksum`) are one byte step,
`rules::crc_byte`: `x ^= b` once on the load's open temporary `b`, then 8
zero-data steps (33 statements, not 40). Taken only when every
instruction from step 0's last to step 7's is the chain's and every value
of the chain but the last dies by step 7. When the load itself feeds only
the chain (every instruction from the load's next one to step 7's last is
the chain's, `%b` dies by step 7, the index does not read `x`), the byte
goes straight into `x`: `rules::crc_byte_mem`, `x ^= m[base + i]` and the
8 zero-data steps (#777; no `b`, one memory access per byte). Any other
read-only slice load in the body is
a bracket `b ^= m[base + i] … b ^= m[base + i]` on a clean temporary
`b`, closed right before the first update of a variable its index reads
(`src/inplace/temps.rs`). `t` and `b` are 0 at the top (the relation
states them `Zero`) and again by the end of each pass.

**Loops (unrolled).** A loop of more than one block, or a loop of one
block that is not in place (the walk fails on it with `NotInPlace`, and
the lift starts again), is unrolled when the lifter can state a bound `n`
on its iterations (`bound`): a constant trip count (its control runs on
constants alone; the lifter runs it, at most 64 iterations), or a phi that
every back edge shifts by a constant `k >= 1` (`shl` or `lshr`), so it is
0 after `ceil(w / k)` iterations: `n = ceil(w / k) + 1`. For a slice loop (`bound::counted`, #471), a header phi starting at constant `c0` and stepping by `next = add %i, k` (`k >= 1`) until `icmp eq`/`ne` `%next, %target` leaves the loop, with `%target` outside the loop bounded by `M >= c0 + k` under `Function::slices`, has bound `n = (M - c0) / k`. `unroll` copies
the loop's blocks `n` times into acyclic code (copy `j` of block `b` is
`b~j`, its values `%v~j`), the back edges of copy `j` going to copy
`j + 1` and those of the last copy to a stop block, and the walk lifts the
result like any other code: each iteration's values get ancillas of their
own (Bennett per iteration), all cleared by `inv(C)`. A loop value read
after the loop outside an exit phi gets a phi in the loop's one exit
block (loop-closed form). The stop block is `if 1 then s += 1 else s -= 1
fi 0` (a word of its own, so its arms are not empty): a run that needs more than `n` iterations stops with `SAssert`, and
never gives a wrong word. The bound is the lifter's statement, not a
fact it proves: `Lifted::unrolled` gives each unrolled loop's header and
`n`, and recant-smt's lift checks unroll the LLVM function by it, on
their own reading, and prove that no run that meets the preconditions
goes past it. The mark and the stop are control templates of the rule
table (`rules::mark`, `rules::stop`), which recant-smt's structural check
matches and proves once each (#180). Each iteration starts with a mark, the
one-iteration loop `from k == 0 do k += 1 loop skip until 1`, where the
lifter states the relation (a `Header` with its `iteration`; the values
of iteration `j` named `%v~j`), so the certificate cuts the unrolled loop
iteration by iteration; the marks cost a counter each. A loop with no such bound is refused
(`NotInPlace`, or `Unstructured` for a loop of more than one block).
A loop inside a loop (#198) is unrolled outermost first: copy `j` of the
inner loop is then a loop of the unrolled function (header `b~j`), lifted
in turn, and each unrolled copy is a statement of its own, in order
(`Lifted::unrolled`; iteration `i` of copy `j` is `b~j~i`). A third bound
rule guesses the outer loop's bound from an inner loop that shifts a word
the outer loop carries (`bound`, rule 3). Two more rules guess the bound
of a known iteration (#240): a Newton step for the square root,
`g = (x / g + g) >> 1` (rule 4: `log2(w / 2) + 1` iterations, the suite's
`isqrt_newton`), and a Euclid step, `(u, v) = (v, u % v)` (rule 5: Lamé's
bound, the suite's `gcd_euclid`). Each iteration's top has its
own mark and header, once. An unrolled function of more than
`embed::MAX_UNROLLED` instructions is refused (`Unstructured`): the
stated relation holds the whole store at every iteration's top, so a
nested unrolling of 33 by 33 iterations does not fit. The suite's `gcd`,
with its outer and inner loops both unrolled, was lifted once by hand
with the limit raised (2026-11-05): 6,220 ancillas, 1,188 marks, 15,085
R-MIR instructions, 7.5 GB peak memory and 23 s to lift; the interpreter
took about 19 s a run. With its three shift loops in place (#198), `gcd`
unrolls only its outer loop, and each copy of the inner loop is in place.
The price: an unrolled loop costs its body's
ancillas `n` times, and its nested arms (each iteration inside the one
before) make long programs; the longest (`modexp16` of the suite) need
the backend's long branches (recant-backend README, Long branches).

**The relation at each loop's top** (`relation`, `Lifted::headers`).
The walk keeps, on the path it emits, the LLVM value each variable it
wrote holds: an input its parameter, a Bennett ancilla its instruction, a
phi's ancilla the phi, a condition's ancilla the condition, a loop's state
variable its phi inside the loop and the loop's last value after it.
Where the arms of a branch meet, a variable that holds the same value on
both keeps it; any other one the arms wrote holds a word that depends on
the arm. At each loop it emits, the walk records this, and the branches
the path took: each `Header` gives, for every store variable, an LLVM
value, 0, the loop's counter, or any word. It is the lifter's statement
of its invariant; recant-smt's structural check checks it true at each
top against its own walk, and its `lift-sim` certificate (the audit's)
proves that every segment between two loop tops keeps it
(crates/recant-smt/README.md).

**The data memory (#360).** A function that touches arrays is lifted
twice over. `Lifted::module` is the scalar program of the embedding
above, whose inputs are the integer parameters and then the touched words
(array, then element order; a load's value is its word's input), and
whose results are the returned words and then the stored words. The
layout puts the arrays in parameter order, each from its own base word,
one data word per word of the array's access width (zero-extended), not
per element of its Rust type, with no gap (callers and functions sharing
an array must agree on its width); `msize` is the sum of their lengths,
and every address is a constant below it.
`Lifted::memory` (`src/wrap.rs`) is the program with the data memory:
either classic `<load moves>; C'; <store moves>` inline in `main` (with no
helper procedures or calls, #679), or store-through `<load moves>; C;
copy_rets; (s op= e_0; s <=> m[a_0]); ...; inv(C)` (#685, under
`Contract::Copy` with no `#387` written arrays, `>= 2` stored words, no
memory statements in `C`/`inv(C)`, and every stored copy an update or
disjoint masked load), which trims the `stored_count - 1` extra stored-output
variables from `program.vars` and streams every stored word through one
scratch variable `s` before `inv(C)`. In both forms, the load moves move
each stored word into its input variable with EXCH (leaving its data word 0)
and copy each read-only word with MXOR, and each stored result is exchanged
into its zeroed data word with EXCH. The
backend compiles it with the layout's `msize` (`compile_mem`). The
certificates: the scalar program against recant-smt's scalar reading (its
own reading of the memory, `llvm_mem`) by the existing `lift`, `lift-sim`
and structural checks, and the moves by `lift-mem` (recant-smt README).
The kernel is the workload suite's own ChaCha20 rounds
(`chacha20::rounds`, `&mut [u32; 16]`): rustc keeps the state in
registers across its loop, so it lifts as 16 loads, the loop of 10 double
rounds in place and 16 stores (`tests/arrays.rs`).

**Costs.** `Stats` gives, per function: the IR instructions; the ancillas
(nothing is uncomputed before the copy, so every ancilla may hold a word
there: the count is also the peak), the loop state and counters among
them; the updates of the compute and uncompute halves (equal: the
uncompute overhead is one step per compute step, plus the copy); and the
R-MIR instructions. The `stats` test prints them for every kernel.

## The fixture

`crates/recant-lift-kernels` compiles the workloads' own sources
(`#[path]` to `recant-workloads/src/{chacha20,crc32,q16,quant}.rs`) and wraps
them as scalar `pub fn`s: the ChaCha20 quarter round (one wrapper per
output word, `qr_a` … `qr_d`, since a four-word return is memory in the
ABI), the CRC-32 bit step and byte step, and `qr_rounds_a`, the quarter
round `n` times (a loop with a run-time trip count). The `ops_*` functions
are real Rust written to reach every operator family and both loop-exit
polarities (`ops_join_loop` has a loop after a branch's join, so some
ancillas hold a word on one arm's path only at its top); the `refused_*` functions are real Rust outside the subset (a
load, a call, a float, a CRC loop, a
loop that reads a state word after updating it). `refused_wide`, the `i64`
doubling high multiply, lifts since #496 (two-word `i64` values); its
name stays, so its rows (the scan, `energy.lock`) are its own. Since #500
the fixture includes `q16.rs` (its float conversions stay out: they are
`#[cfg(feature = "std")]`, a feature the fixture declares and never
enables), so its copy of `q16::wrap_angle` (the 64-bit division by a
constant, #498; the only q16 function that lifts) is one of the lifted
kernels: recant-smt's solver suite proves its `invert`, `invert-sim`,
`backend-sim` and `backend-back-sim`, and it has its own `energy.lock` row.

A second fixture, `crates/recant-lift-kernels/src/gaps.rs` (issue #156),
is compiled alone as the crate `gaps`, so the first fixture's functions
and counts stay. It has the loops the lifter unrolls (`ops_pow`,
`ops_branch_loop`, `ops_const_loop`, `ops_halve`: both bound rules, one
block and more, a loop value read after the loop), `llvm.abs` with both
flags (`ops_abs`), `llvm.bitreverse` at three widths (`ops_rev`),
divisions by constants and by run-time divisors (`ops_divide`,
`ops_divide8`), a loop inside a loop (`nested`, #198: 5 outer by 5
inner iterations), an in-place shift loop inside an unrolled loop
(`shift_in_loop`, #204, as `gcd`'s), two guarded panics
(`panic_divide`, rustc's guard of a division; `panic_guard`, an explicit
`panic!`, #212), and two loops still refused (a loop of blocks with a
run-time trip count; `refused_nested`, a loop inside a loop past the size
limit). `tests/gaps.rs` runs them.

The tests make the IR at run time with the toolchain's rustc (the command
is in `tests/support/ir.rs`); no IR is committed. They compile at
`opt-level=1`, the lowest level at which the kernels are memory-free
(SROA has removed the tuples and the inlined callees' stack slots); it
keeps the loops loops (unrolled, with an epilogue), so the lifter sees
real branches, phis and loops. A coverage test reads the IR and checks
that it still holds every operator family and both loop-exit polarities,
so a toolchain whose optimizer folds one away fails loudly.

## Tests

- `tests/kernels.rs`: every kernel and `ops_*` function, on edge words
  and deterministic splitmix64 inputs: the forward run ends with the
  native function's result in `out`, the inputs unchanged and every
  ancilla 0, and the backward run from that end gives the start back.
  Also the RFC 8439 §2.1.1 quarter-round vector, the CRC-32 check value of
  "123456789" through the lifted byte step, the backward run from another
  output word (`y ^ f(x)`), the loop's iteration budget, the costs, the
  coverage of the fixture's IR (every operator family, the narrow widths,
  both loop-exit polarities), the same lift from IR with debug info, and
  the lifted quarter round on recant-backend and the recant-emu emulator,
  forward and backward.
- `tests/refused.rs`: each `refused_*` function gives the error that names
  its construct (`refused_wide` lifts since #496; its IR with the `sdiv` by
  `2^31` changed to a division by 3 is refused).
- `tests/two64.rs`, `tests/two64_mul.rs` (#496): the two-word real
  programs on the three machines, both ways, and the near misses of the
  form, each refused by name (rustc's IR with one line changed,
  `tests/support/two64_ir.rs`, which recant-smt's twins read too).
- `tests/locals.rs` (#503): `chacha20::initial_state` in its three
  copies on the R-MIR interpreter, the backend and the emulator, both
  ways, and on core.bend (opt-in, Bend 2); the last copy into a word
  winning (a second local array, #503's review); and its 58 near misses and its 120 line mutants (every real line with a token more, a token less, or a constant expression operand)
  (rustc's IR with one line changed, `tests/support/locals_ir.rs`, which
  recant-smt's twin reads too), each refused by name in every copy.
- `tests/grammar.rs` (#509): the module text's 13 near misses
  (`tests/support/text_ir.rs`: the review's cr01, e03r and dl01, a tab, a
  NUL, a non-ASCII byte, `\r\n` ends, a form feed, no layout, two
  layouts, `module asm`, an indented `define`, a second `define`) and the
  line grammar's 17 near misses (#509's
  probes v07, a06, a07, e01, e03, d01, their twins on `quarter_round`,
  and the module lines: a table's linkage, `thread_local`,
  `addrspace(1)`, an escaped printable byte, `zeroinitializer`, a
  big-endian layout, a panic's `declare` and attribute group), each
  refused by name (`tests/support/grammar_ir.rs`, which recant-smt's twin
  reads too); and the line mutants of the three functions they change
  (a token appended, a token dropped, a constant expression, the next
  instruction on the line), each refused by the gate or, a flag or an
  attribute dropped, read as edited. recant-smt's twin runs both readers
  on every function of the kernels fixture that both take. #516 adds the
  token boundaries' 35 near misses (`tests/support/token_ir.rs`: the
  third review's h01, h05, h06, g01, i01, i02 and `#03`, an id written
  with a leading zero or past `2^32 - 1`, a word glued after each token
  class of LLVM's lexer, and the review's labels after an instruction,
  `999:` and `-1:`), the older rules' near misses that the
  gate takes (`tests/support/rules_ir.rs`), and a `phi` from a value
  (`[ %bb, %v ]`) refused by name, not a panic.
- `tests/llvm_as.rs` (opt-in, rustc's `llvm-tools`): LLVM 23.1.1's
  verdict on the kernels IR and on every near miss of the grammar, the
  text and the token boundaries, pinned (49 read, 29 rejected).
- `tests/arrays.rs` (#360): the hand-written near misses of each memory
  rule (the twins of recant-smt's `tests/certs/mem_reader.rs`); the
  kernel's program with the data memory on core.bend
  (`chacha20_rounds_runs_on_core_bend`, needs Bend 2); and the fourth fixture,
  `crates/recant-lift-kernels/src/arrays.rs`, compiled alone as the crate
  `arrays`: the ChaCha20 rounds against the suite's golden model on the
  inputs of its RFC 8439 vectors (§2.3.2, A.1) and a seeded sweep, a
  `&mut` scalar, two arrays with a returned word, `u8` elements, each on
  the interpreter, the backend and the emulator, forward and backward;
  and the accesses refused by name.
- `tests/slices.rs` (#466, #471): slice name rules (unnamed `%0, %1`,
  non-slices `{*const u8, u64}`, `Option<&[u8]>`, and `(&u8, usize)`),
  capacity and `i64` refusals, two overlapping caller `&[u8]` slices in
  copy-in regions, and all three copies of `crc32::checksum` and
  `crc32::checksum_table` (`workloads`, `kernels`, `arrays`) lifted at
  even and odd capacities against native code on the R-MIR interpreter,
  the backend, the emulator and `core.bend` (on RV32IM `crc32::checksum`
  lifts in place since #749; on x86-64 its `i64` length keeps it
  unrolled).
- `tests/gaps.rs` (#156): the second fixture (`gaps.rs`): `llvm.abs`,
  `llvm.bitreverse` and the divisions against native code (an 8-bit
  run-time division on a grid of every divisor), each unrolled loop with
  the bound the lifter states, the unrolled loops and the divisions on the
  backend and the emulator, the two loops it refuses, and the guarded
  panics: stated, and off the panic path the same words as native code
  on the interpreter and the emulator; panics with no guard refused.
- `tests/suite.rs`: the differential suite, slice 1 (#154, part of #53).
  `crates/recant-lift-suite` holds real, published scalar algorithms
  (Hacker's Delight, Bit Twiddling Hacks, MurmurHash3, PCG, FNV-1a,
  Jenkins, hash-prospector, libfixmath, CRC-32C, Adler-32 and more), each
  citing its source. The tests compile that crate to IR as the crate
  `suite` (apart from the fixture, so the fixture's counts stay), and the
  table `tests/support/suite.rs` gives, for each algorithm, its native
  function, an independent check of its output where one exists, and
  whether it lifts or the exact reason it is refused; a test requires a
  row for every function of the suite's IR. Every accepted
  algorithm runs on native code, the R-MIR interpreter and the emulator,
  forward and backward, on the test vectors (published ones: RFC 3720's
  CRC-32C examples, the FNV draft's test strings, pcg-c's outputs, OEIS
  A006577, ...; and two Adler-32 runs against the workloads' Adler-32) and a seeded
  sweep (the edge tuples, then `SWEEP` random tuples); the three give the
  same words. recant-smt certifies them (`tests/certs/algorithms.rs`).
- Every test above compiles its IR for x86-64 by name
  (`recant_lift::llvm::HOST_TARGET`, `tests/support/ir.rs`); the RV32IM
  tests (`tests/target32*.rs`) compile for RV32IM by name or read `ir32`;
  `tests/default_target.rs` (#543) pins the default target's lifts and the
  statistics of the functions whose programs differ between the targets.

## Open design points

The owner did not decide these. The choices below can be reversed.

1. **Through the core syntax.** The lifter builds a recant-syntax program
   and lowers it with `recant_mir::lower`, so R-MIR's lowering, structure
   and checks are reused, not restated. A direct R-MIR builder would let
   later slices pass fewer values per link.
2. **Bennett for every value.** Each SSA value outside loops gets an
   ancilla, even where the value could be inlined into its readers'
   expressions (as loop bodies do) or computed in place. Inlining and
   in-place updates would cut ancillas, at the cost of larger
   expressions; the backend spills what does not fit in registers (about
   28 variables) to data memory, so `crc32_byte`, with 54 ancillas, costs
   `EXCH` moves on the emulator path.
3. **Loops in place, or unrolled.** A loop whose update is not reversible
   in place needs per-iteration history, which needs memory (a stack) when
   its trip count has no bound; R-MIR has a fixed store. With a bound the
   lifter can state, the history is the unrolled iterations' ancillas;
   without one the loop is refused. Loops of more than one block are
   always unrolled (none is lifted in place), and loops do not nest.
4. **No i64.** The integer PID step keeps an `i64` integrator in `&mut
   self` and works in `i64`: it is neither memory-free nor 32-bit, so it is
   not lifted. Two-word values (add with carry, a 32×32→64 multiply from
   16-bit limbs) are a later slice.
5. **Poison reads as 0.** `poison`/`undef` operands, and shifts by an
   amount of the width or more, give 0. Any value refines poison, so this
   is sound for code without undefined behaviour.
6. **The phi of a loop exit.** Values of a loop read after it are read
   from the loop's final state; a value overwritten before the loop ended
   is `NotInPlace`.
7. **One output.** A function returns one word, so the four-word quarter
   round has four wrappers; multi-word results (an `sret` buffer) need
   memory.
8. **Arrays (#360, #361, #368, #387).** Loads at a run-time index the
   lifter can bound (a table lookup, `t[i & 7]`, a byte table, a load from
   a constant offset) are MXOR on the data memory, and the scalar
   certificates model the memory for them; constant global tables are in
   the start memory. Stores at a run-time index work on a shadow with a
   history word each (`store`); only the whole-run `lift` and `lift-mem`
   certificates take them, the structural check and `lift-sim` refuse
   them by name. A store at a constant index outside the block that
   returns, a load after such a store, a written array also reached at a
   constant index, a store in any loop, a run-time load in an in-place
   loop, and `alloca` arrays at a run-time index, in two blocks or seen
   by a call are refused (#503 takes them at constant offsets in one
   block, with no data word: the next form needs a region of the data
   memory for them, cleared back to 0 at the end, since no caller sees
   them).

## A second target: RV32IM (#511)

Slice of #51. The lifter compiled the real programs for the x86-64 host
only (`RUSTC_FLAGS` has no `--target`), where every `usize` is an `i64`;
PISA-T is a 32-bit machine. The readers now also take rustc's output for
`riscv32im-unknown-none-elf` (the CMOS baseline's target, #22) as a
second allowed target, beside the host's, not in its place. The default
target does not change in this slice.

- **One target per module** (`target`, `gate_text`). The module's one
  `target datalayout` line names its target: x86-64's
  `e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128`
  or RV32IM's `e-m:e-p:32:32-i64:64-n32-S128`; any other layout, or two
  layout lines, refuses the module (`not exactly one data layout,
  rustc's`). At most one `target triple` line, and it must be the same
  target's (`x86_64-unknown-linux-gnu`, `riscv32`), else `a target triple
  not the data layout's target's`. Both layouts are little-endian (Tier 1
  `every_target_is_little_endian`), so `table` reads a word's bytes the
  same way on both.
- **The widths that follow from the pointer are read from the target**:
  the type of a `getelementptr` index and of a panic's `usize` argument
  (`i64`, `i32`), the copy intrinsic (`llvm.memcpy.p0.p0.i64`, `.i32`) and
  its length, a slice's length and the `range` that gives its element
  size (`2^(w-1)` bytes of 1-byte elements, half of it of 2-byte ones, a
  quarter of 4-byte ones), the offsets of the return slot's and of #503's
  copies' `getelementptr` lines. The places: `gate_mem` (`getelementptr`,
  `memcpy`), `gate_flow` (a panic's arguments, `inttoptr`), `gate_module`
  (a `declare`'s `usize` parameter), `gate_touched` (#503's copy and step
  shapes), `local` (the copy's name and length, the lines it writes),
  `memory` (constant and run-time indexes), `slice` (the length's type and
  range), `parse_ret` (the return slot's offsets), `slice_ptr` (the
  pointer offsets' width and index type, since #536, below).
- **RV32IM's own line shapes**, each a production alternative taken only
  in an RV32IM module, from its real lines: `define dso_local` (rustc's
  static relocation model marks every function but an `internal fastcc`
  one), `zeroext` or `signext` on an `i8` or `i16` parameter (its calling
  convention extends a narrow argument), a `getelementptr` with an `i32`
  index, `llvm.memcpy.p0.p0.i32` with an `i32` length, a panic's `i32`
  argument and `inttoptr (i32 N to ptr)`, `declare dso_local void` with
  `i32 noundef` parameters, a table `@g = dso_local local_unnamed_addr
  constant`, a panic callee's attribute group (`nounwind`; `"target-cpu"=
  "generic-rv32" "target-features"="+m,+zmmul,+forced-atomics"`), and
  #503's `define dso_local void` with no personality (RV32IM's panics
  abort). The refusal's construct name (`gate_construct`) skips RV32IM's
  own words.
- **A run-time index on a 32-bit target** (`memory`). On x86-64 the index
  of a `getelementptr` is `zext iK %x to i64`, read as `%x` and bounded
  below `2^K` (the `zext` is no instruction of the program). On RV32IM the
  index is `i32 %x` itself, an ordinary word of the program; its bound is
  its form's: `and %y, C`, `lshr %y, C`, or `zext iK %y to i32` (below
  `2^K`), whose word stays an instruction. With no such form the load is
  refused as unbounded, as on the host.
- **Refused by name on a 32-bit target** until #536: the pointer-iterator
  form of #477 (`slice_ptr`), whose element offsets were 64-bit values
  read from x86-64's `i64` indexes. #536 reads them at the target's width
  (the section below).
- **The fixture**: `recant-lift-kernels/ir32/{kernels,suite,gaps,outputs}.ll`,
  the four fixture crates' RV32IM IR, written by `recant-ir32` (part of
  `scripts/generate/all.sh`, with a `--check` mode; it needs the target,
  which the repository's toolchain file lists). Tier 1 reads the committed
  text. Line 1 of each file is the generated-file marker (PLAYBOOK §4,
  #533): `; GENERATED from <the crate's root> by crates/recant-lift
  (recant-ir32); do not edit`, an LLVM comment, so both readers and
  LLVM 23.1.1's `llvm-as` read the module as rustc wrote it; rustc's text
  follows it unchanged (`tests/target32.rs` pins the marker). Each fixture
  crate's root has
  `#![cfg_attr(target_os = "none", no_std)]` on what was a blank line, so
  no line number moves and the host IR is byte-identical.
- **The three machines** (`tests/target32_machines.rs`, opt-in: it needs
  Bend 2): all 110 RV32IM lifts run equal on the R-MIR interpreter, the
  PISA-T emulator and core.bend's `exec`, both ways, from 4 starts each.
  Since #534 `recant_syntax::corebend::source` writes a core term deeper
  than 1,500 brackets as several Bend definitions of the same value, so
  the lifted `gcd_euclid` (1,057,290 bytes of terms, depth 6,262) and
  `modexp16` (1,509,506 bytes, depth 4,763) run too, on the host's lift
  as on RV32IM's. Bend 2 (bun 1.4.4) overflows its machine stack in its
  checker at depth 4,094 and in its parser at 4,705; a larger stack limit
  for bun does not move that. A term within the limit is written as
  before. A Tier 1 test reads the two programs' files back: no definition
  is deeper than 1,500, and with the definitions put back the text is the
  lowering's own.

## The pointer-iterator form and `sub i64` on RV32IM (#536)

Slice of #51 (items of #525). On RV32IM 8 functions that lift on the
host did not lift. This slice takes 6 of them: 4 by #477's
pointer-iterator form at 32 bits, 2 by `sub i64` in the two-word form.

- **The pointer-iterator form at the target's width** (`slice_ptr`). An
  element offset has the width of the target's `getelementptr` index
  (`target`): 64 bits on x86-64, 32 bits on RV32IM. The pointer `phi`, the
  `getelementptr` sum, the operands of the pointer `icmp` and the load's
  index take that width; a step's index has the target's index type (`i32
  1`, `i32 %data.1` on RV32IM); a `zext ... to` the index type is a
  run-time index of `memory`, not a pointer step. A slice holds fewer than
  `2^(w-1)` bytes (`slice`), so an offset into it does not wrap, and two
  pointers into one slice are equal exactly when their offsets are. On
  x86-64 every line reads as before (the scan's host rows are
  byte-identical). Now lift on RV32IM: `adler32::update` and
  `adler32::checksum`, the suite's and the workloads' copies (the
  workloads' RV32IM lines are the suite's but for the symbols).
- **Near misses** (`tests/support/target32_ir.rs`, read by both readers'
  tests): the suite's RV32IM `adler32::update` with one line changed, each
  refused by name with `%data.0` placed: a pointer step by a `zext ... to
  i32` value (`` `zext` index `%_0.i` into derived slice pointer ``),
  x86-64's `i64 1` step in an RV32IM module (the gate), and `icmp ult ptr`.
- **Mutants**, each killed by a Tier 1 test: the offsets 64 bits wide on
  every target, and the step's index type `i64` on every target
  (`slices_ptr::rv32im_copies_of_adler32_lift_and_run`); the `zext` rule
  read as `to i64` on every target
  (`target32::near_misses_of_the_32_bit_pointer_form_are_refused`).
- **Runs**: at capacities 1, 8 and 9, every length up to the capacity,
  forward and backward on the interpreter and the emulator, equal to the
  Rust functions (Tier 1, 1.5 s); on the three machines, equal to the host
  lift (`tests/target32_machines.rs`, which now also compiles the
  workloads' `adler32` module for both targets).
- **Certificates** (recant-smt, `tests/certs/target32.rs`): `lift-mem` and
  every `lift-struct` lemma of the 4 functions at capacities 1, 8 and 9
  prove (the most: rlimit 17,154). `lift-sim` at capacity 1 is undecided
  (the host's proves): 39 of its 40 claims prove, and claim 13, the result
  word after the loop exits, is `sat, unknown` at the attempt limit and,
  for `update`, at the long limit (rlimit 2,000,015,172). Its terms reach
  two `urem i32 ..., 65521` of the loop-top words `a` and `b`, which are
  free there. The host's matching claim cannot occur at capacity 1 (its
  loop body, unrolled by 2, has two loads that cannot both be in bounds),
  so it proves with no `urem` work.
- **`sub i64` in the two-word form** (`two64`, `two64_groups`). On
  RV32IM LLVM writes `q16::wrap_angle`'s `srem i64 %_8, 411774` as `sdiv`,
  `mul i64 %q.i, 411774` and `sub i64 %_8, %0`. The group of `sub i64 a,
  b`: `v.lo = sub a.lo, b.lo`, the borrow `v.t1 = icmp ult a.lo, b.lo`,
  `v.t2 = zext v.t1`, `v.t3 = sub a.hi, b.hi`, `v.hi = sub v.t3, v.t2` (no
  flags: a flag only adds poison). Now lift on RV32IM: `q16::wrap_angle`,
  the kernels' and the workloads' copies. The host's programs do not
  change (its `wrap_angle` has `srem`, no `sub`).
- **Near misses** (`target32_ir::near_misses_sub32`, read by both
  readers' tests): RV32IM's `wrap_angle` with its `sub` line changed, each
  refused by the two-word reading by name: `sub i64 %_8, undef`, `sub i64
  %_8, %r` (a value no line defines), `sub i128`. #496's near miss `sub
  i64 %acc, 16384` (`tests/support/two64_ir.rs`) reads now; it is replaced
  by `xor i64 %acc, 16384`, still refused.
- **Mutants**, each killed by a Tier 1 test: the borrow as `icmp ugt`, and
  the high word plus the borrow
  (`two64_div::rv32im_wrap_angle_runs_on_the_interpreter_and_the_emulator`:
  233 inputs on the interpreter, forward and backward, 24 on the emulator,
  equal to the workload's function; 0.4 s).
- **Certificates** (recant-smt, `tests/certs/target32.rs`): of both
  copies, each group lemma with its plan (`sub` at rlimit 244,639; the
  most, `mul`, 24,981,737), `lift-sim` claim by claim (6,581,701), every
  `lift-struct` lemma and the whole-run `lift` (938,094) prove.
- **Pins**: the suite's RV32IM lifts 59 → 61 and the kernels' 33 → 34,
  as on the host's counts plus `TrustedRandomAccessNoCoerce::size` (which
  lifts on RV32IM only). The scan of the 6 real crates: 142 → 148 lifts
  on RV32IM (only the 6 rows change), every host row byte-identical. The
  machine test runs 116 lifts (110 before; the workloads' `q16` module is
  compiled for both targets too).
- **Left** (#525): the run-time index of a loop counter
  (`huffman::count_lengths` ×2, `deflate::length_index`), the default
  target, the other items of #525; and the RV32IM `lift-sim` of
  `adler32` at capacity 1 (claim 13: the `urem` equation on free
  loop-top words).

## The bound of a `phi` of constants on RV32IM (#539)

Slice of #51 (items of #525). The issue named 3 functions that lift on
the host and not on RV32IM. The measurement of the real lines gives a
different picture:

- **`deflate::length_index`** does not lift on the host (the gate
  refuses its `{ i64, i32 }` result). On RV32IM its result is `{ i32,
  i32 }`, and its index is `%.lcssa = phi i32 [ 28, %start ], ..., [ 0,
  %bb6.i.28 ]`, 29 constants into the 29 `i16` words of `LENGTH_BASE`.
  This slice takes it.
- **`huffman::count_lengths`** (the workloads' and the arrays' copies):
  on the host LLVM unrolls the 16 iterations, so every load of
  `%lengths` is at a constant offset. On RV32IM the loop stays. The
  index of `%lengths` is the loop counter `%iter.sroa.0.06 = phi i32 [ 0,
  %start ], [ %spec.select7, %bb7 ]`, and the back edge is taken only
  when `icmp samesign ult i32 %spec.select7, 16` is true. A rule for that
  form (an incoming value bounded by the compare of its edge) was tried
  in a scratch build: the index is then bounded at 15, and the next
  refusal is `a store at a run-time index in a loop (no certificate
  covers it yet, #51)` (`store::in_loop`). That is a missing certificate,
  not a bound, so the rule is not kept, and both copies stay refused by
  their index.

- **The rule** (`index_phi`, called by `memory`'s index on a 32-bit
  target only). The bound of an index that is an `i32` `phi` whose every
  incoming value is a non-negative decimal constant is its largest
  constant. Any other incoming value (a local value, `undef`, `poison`,
  a negative constant) gives no bound, and the access is refused by name
  as before. The host's index is a `zext` to `i64`; its rules do not
  change. The checker proves the same statement on its own reading
  (recant-smt `lift_load_phi`).
- **Near misses** (`target32_ir::near_misses_phi32`, read by both
  readers' tests): RV32IM's `length_index` with one incoming constant
  changed: `[ 28, %start ]` to `[ 29, %start ]` (refused: `that the
  lifter bounds at 29`, past the 29 words), and `[ 0, %bb6.i.28 ]` to `[
  -1, %bb6.i.28 ]` (refused: `that the lifter bounds at 4294967295`).
- **Mutants**, each killed by a Tier 1 test: the smallest constant in
  place of the largest, and a non-constant incoming value skipped
  (`target32::near_misses_of_the_phi_of_constants_are_refused`); no
  `phi` rule (`target32::the_rv32im_length_index_lifts_by_its_phi_of_constants`).
- **Runs**: for every length 3 to 258, forward and backward on the
  interpreter and the emulator, equal to the workload's function
  (`LENGTH_BASE`'s `rposition`, as `deflate.rs` writes it; Tier 1, 0.6
  s for the test file); on the three machines (`tests/target32_machines.rs`,
  which compiles the crate of `deflate`, `huffman`, `inflate` and `lz77`
  for both targets). The function's RV32IM lines in that crate are the
  whole workloads crate's but for a panic location's constant name.
- **Certificates** (recant-smt, `tests/certs/target32_phi.rs`): every
  `lift-struct` lemma (the load's bound: rlimit 1,778; the most, `sub`:
  1,958), `lift-sim` (374,827), `lift-mem` (42) and the whole-run `lift`
  (139,381) prove, the same kinds as a host lift with no loop.
- **Pins**: the scan of the 6 real crates: 148 → 149 lifts on RV32IM
  (only `length_index`'s row changes), every host row byte-identical.
  The machine test runs 117 lifts (116 before). The fixture counts do not
  change (`length_index` is in no fixture).
- **One target only** (the input of #525's default-target switch), each
  from the scan: on the host only, `huffman::count_lengths` ×2 (above).
  On RV32IM only: `deflate::length_index` (the host's `{ i64, i32 }`
  result); `TrustedRandomAccessNoCoerce::size` ×3 (kernels, arrays,
  workloads: the host's gate refuses its `i64` result, an `i32` on
  RV32IM); and `qconv::Conv2dParams::output_size` (workloads: the host's
  gate refuses `load i64` of a `usize` field, a `load i32` on RV32IM).
- **Left** (#525): `huffman::count_lengths` on RV32IM (a run-time store
  in a loop, #51), the default target, the other items of #525.

## The trip fold: a 16-trip loop with a store on RV32IM (#540)

Slice of #51 (an item of #525). At `-C opt-level=1` LLVM unrolls
`huffman::count_lengths` (`for i in 0..16`) on x86-64 and keeps the
loop on RV32IM: one block `bb7`, two counter phis
(`%spec.select7 = phi [1, %start], ...`, `%iter = phi [0, %start],
[%spec.select7, %bb7]`), the step `add nuw %spec.select7, zext (icmp
samesign ult %spec.select7, 16)`, a load of `lengths[%iter]` and a
read-modify-write of `counts` at a run-time index. The memory reading
refused the counter's index (bounded by nothing) before any loop rule ran.

- **The fold** (`trip_fold` and `trip_fold_eval`, 438 code lines). Before `memory` reads the
  function, a function of exactly three blocks — the entry block holding
  only `br label %L`, a block `L` that branches to itself and holds a
  `store`, and the exit block holding only a `ret` — whose loop control
  (the closure of the exit condition and `L`'s phis) is a function of
  constants, is run on its constants (rule 1 of `bound`, at most 64
  iterations) and written out as one block: the copies of `L`'s lines that
  are not control, each control value its constant in that iteration,
  each other value `%v` named `%u<j>.v` in copy `j > 0`, then the `ret`.
  The fold runs on a 32-bit target (RV32IM) only: x86-64's LLVM unrolls
  such loops itself, and the host's reading stays as it was (the stores
  tests pin its refusal of a synthetic 4-trip loop with a store).
  This is the host's shape: each load of `%lengths` is at a constant
  offset (an input word), the 16 read-modify-writes are straight-line
  (`rmw`, #387/#482), and no loop, mark or header is left. The folded
  lines are numbered as a text of their own (`memory` names a store
  `store@<line>`, so each copy needs a line of its own). Every other
  function is read as before.
- **Refused by name** inside that shape: a control instruction other than
  `add`/`sub` (`nuw`, `nsw`), `icmp` (`samesign`), `zext` (`nneg`); a flag
  the constants violate (a poison control value); more than 64
  iterations; a phi with other edges than one from the entry block and one
  from `L`; a value of `L` returned; a quoted name; a copy's name taken.
- **The checker** folds by its own code (recant-smt `llvm_trip_fold`, no
  code shared). A Tier 1 test checks that both give the same text on both
  copies, on the exit compared with 15, on each near miss, and on every
  function of the committed fixtures. Over the scan's 912 host and 900
  RV32IM functions, both folds change exactly the 2 RV32IM
  `count_lengths` and refuse none.
- **Near misses** (`target32_ir::near_misses_fold32`, both readers): the
  exit compared with 17 (copy 16 loads byte 16: `an i8 access at byte 16
  of %lengths`), with 65 (`a constant trip count above 64`), with `-16`
  under `samesign` (`samesign that the constants violate`); a store into
  `%lengths` at the counter's index (`accesses of two widths`); the step
  a data value (no fold, read as before: the counter bounded by nothing).
  Agreements: the exit compared with 15 folds 15 copies on both readers
  (15 byte inputs); the index of `counts` the counter lifts on both (the
  host's constant-index store: `counts[j] += 1`, run equal on the
  interpreter and the emulator); the store made a value no line reads is
  folded by neither.
- **Mutants**, each killed by Tier 1 tests (`target32`, and recant-smt's
  `target32_fold`), 4 per reader: the fold stops one iteration early; one
  late; the counter's constant off by one; the fold on a loop with no
  store.
- **Runs**: both copies (the workloads', in the crate of `deflate`; the
  arrays fixture's, its `huffman` module as a crate) equal the workload's
  function on 7 inputs, forward and backward, on the interpreter and the
  emulator (Tier 1, 0.8 s for the test file); on the three machines
  (`tests/target32_machines.rs`, 119 lifts).
- **The LLVM oracle**: `opt` (LLVM 23.1.1) `-passes=loop-unroll-full
  -unroll-threshold=100000 -unroll-full-max-count=64` on the real RV32IM
  IR gives two blocks (`start` branches to `bb7`, which returns). Both
  readers lift it; its lifted program is the fold's line for line (275
  lines) once the LLVM names in the variable names are dropped, and 64
  random inputs give equal memory and outputs on the interpreter. Against
  the host's lift (243 lines) the fold's program has one more copy per
  iteration and direction: RV32IM's `zext` to `i32` is an instruction of
  its own, the host's `zext` to `i64` part of the access.
- **Certificates** (recant-smt `tests/certs/target32_fold.rs`, from an
  empty cache): the 4 `lift-struct` lemmas (store bound 140,
  read-modify-write 195,628, `and` 914, `zext` 914), `lift-struct` (3),
  `lift-sim` (6,145,558), `lift-mem` (19,932) and the whole-run `lift`
  (95,023) prove for both copies: the host's 4 kinds. A shape of more
  blocks (`opt`'s two; a first version of the fold that kept the three)
  proves `lift-struct` and `lift-mem` but leaves `lift` and `lift-sim`
  undecided (tested on both): the stepped store proof (recant-smt
  `lift_store_plan`, #482) reads one block only.
- **Pins**: the scan, 149 → 151 lifts on RV32IM (only the 2 rows change),
  every host row byte-identical; the lifted programs of the other 149
  RV32IM and 146 host lifts byte-identical. `arrays::refused_loop_store`
  keeps its refusal (its exit compares with a parameter). The machine
  test runs 119 lifts (117 before).
- **One target only**: on the host only, none. On RV32IM only, the 5 of
  #539 (`deflate::length_index`, `TrustedRandomAccessNoCoerce::size` ×3,
  `qconv::Conv2dParams::output_size`).
- **Left** (#525): the default target and the other items of #525.

## The default target: RV32IM (#543)

Slice of #51 (the first item of #525). After #540 every host lift has its
RV32IM lift, so the default target is now RV32IM
(`riscv32im-unknown-none-elf`), the target of the CMOS baseline: a lifted
program and the CMOS count of the same function come from IR of one
target and one set of flags.

- **One statement of target and flags** (`llvm`): `RUSTC_TARGET` (now
  RV32IM) and `RUSTC_FLAGS`. They are read by recant-cli's
  `energy_programs` (the programs of `energy.lock` and of the bank's
  traces), by `recant-ir32` (the fixtures in `recant-lift-kernels/ir32`),
  and by recant-baseline's `workload::TARGET`, which the firmware and the
  kernel harness of the CMOS count build for. `HOST_TARGET` names x86-64,
  the second target both readers keep. `recant --cmos-rv32` refuses IR
  whose `target datalayout` is not the default target's (a usage error,
  before any build).
- **Which tests follow the default.** The shared test support
  (`tests/support/ir.rs`) has no default compile: every caller names its
  target. A test of a reader form, a certificate or a pipeline stage
  (every test of this crate but `default_target.rs`, every recant-smt
  suite, the backend audit, the oracle) compiles for `HOST_TARGET`, so
  its pins, its certificates' queries and its budgets are the host's, as
  before; the RV32IM tests (`target32*.rs`) compile for RV32IM by name or
  read `ir32`. A test of the product path (recant-cli's `analyze_lifted`,
  `profile` and `cost_contract`, recant-core-model's energies and runs)
  compiles for `RUSTC_TARGET`.
- **What moved** (the product path only): 7 rows of `energy.lock` (6 up,
  `kernels::q16::wrap_angle` down), the contract column of `ops_loops`
  (`cost_contract`), and recant-core-model's pins of the lifted kernels'
  run and dual-issue energy (`KERNELS_RUN`, `KERNELS_RATIO`,
  `lane2_pins::KERNELS`, `KERNEL_VERDICTS`) and of the crc32 table kernel
  (`TABLE_BLOCK_RUN` 4,422 → 5,490 PISA-T for 48 bytes, `TABLE_BLOCK`,
  `restated_pins_crc32::BLOCKS`). `bank_eta.tsv` (its 3 traced kernels'
  programs are byte-identical on both targets), the calibration and the
  `ir32` fixtures do not change. (Since #798, `bank_eta.tsv` reads the
  frozen traces of `bank_traces.tsv` in recant-spice, not the live suite.)
  The PR of #543 lists each number.
- **The programs of both targets** (`tests/default_target.rs`, no solver,
  each crate compiled at test time). Of the 146 functions that lift on
  both, 106 programs are byte-identical, 11 differ only in names or in
  the memory map, and 29 (18 functions, some in several crates) differ in
  their statistics:

  | Function | x86-64: IR, ancillas, compute, R-MIR | RV32IM | Cause |
  |---|---|---|---|
  | `kernels::ops_signed` | 30, 25, 36, 73 | 27, 25, 35, 71 | a branch is a `select` |
  | `kernels::ops_unsigned` | 21, 14, 18, 37 | 18, 14, 17, 35 | a branch is a `select` |
  | `kernels::qr_rounds_a` | 57, 17, 63, 127 | 24, 8, 21, 43 | x86-64 unrolls by 2 with a remainder |
  | `kernels::ops_loops` | 119, 54, 124, 249 | 40, 21, 33, 67 | x86-64 unrolls by 8 with remainders |
  | `q16::wrap_angle` | 10, 533, 643, 1287 | 11, 319, 386, 773 | `srem i64` is `sdiv`, `mul`, `sub` |
  | `crc32::update_block` | 72, 32, 32, 81 | 72, 40, 40, 97 | the table's `i32` index is an instruction |
  | `crc32::checksum_table` | 57, 86, 91, 223 | 21, 84, 92, 217 | an unrolled loop; the `i32` index |
  | `crc32::checksum` | 67, 484, 484, 985 | 67, 476, 484, 985 | the `i32` index (in place on RV32IM since #749) |
  | `adler32::update` | 47, 85, 2444, 4907 | 22, 91, 2193, 4403 | x86-64 unrolls by 2 |
  | `adler32::checksum` | 49, 92, 2718, 5457 | 20, 90, 2190, 4397 | x86-64 unrolls by 2 |
  | `suite::checksum::crc32c_word` | 28, 162, 210, 421 | 13, 258, 354, 709 | x86-64 unrolls by 4; the lifter unrolls 32 (in place on RV32IM since #749) |
  | `gaps::ops_divide` | 18, 13, 473, 947 | 19, 14, 344, 689 | `urem` by a value is `udiv`, `mul`, `sub` |
  | `gaps::wrong_bound` | 43, 393, 853, 1707 | 13, 234, 331, 663 | x86-64 unrolls the loop |
  | `gaps::ops_const_loop` | 31, 146, 241, 483 | 11, 282, 401, 803 | x86-64 unrolls the loop |
  | `aes128::sub_bytes_table` | 96, 16, 0, 48 | 96, 32, 16, 80 | the `i32` index |
  | `huffman::count_lengths` | 128, 32, 64, 240 | 129, 48, 80, 272 | the trip fold (#540); the `i32` index |
  | `arrays::store_index` | 5, 2, 2, 30 | 4, 2, 2, 30 | the `i32` index |
  | `arrays::lookup` | 5, 2, 1, 5 | 4, 2, 1, 5 | the `i32` index |

  The test pins this table on both targets, and the functions that lift
  per crate: on RV32IM kernels 34, suite 61, gaps 14, outputs 4, arrays
  17, and the workloads modules as crates adler32 2, q16 1, quant 2, fir 1,
  iir 1, chacha20 4, deflate (with huffman, inflate, lz77) 2; on x86-64
  33, 61, 14, 4, 16, 2, 1, 2, 1, 1, 3, 1. A default that is not RV32IM
  fails it.
- **Certificates**: none changes. The host's suites read host IR by name,
  so their queries and the shared cache's entries are main's; the RV32IM
  suite (recant-smt `tests/certs/target32*.rs`) is as before, with its 3
  undecided claims of a changed program listed in `UNDECIDED32`
  (`kernels::ops_signed` `lift`, `gaps::ops_divide` `lift-sim` and
  `lift`; the host's prove).
- **Left** (#525): the certificate and pipeline suites on RV32IM (as
  twins or moved); the host-only forms, which stay host tests: `urem i32`
  by a value (`gaps`' coverage of `Urem.i32.var`), the remainder copies
  of `trips_rem.rs` and `lift_trips`, `srem i64` (`two64_div`); the 3
  undecided RV32IM claims.

## A `zext` that is part of an access on RV32IM (#545)

Slice of #51 (an item of #525, found in #543). On x86-64 a table access
is `%i = zext i8 %b to i64`, then `getelementptr ..., i64 %i`: `memory`
reads the `zext` to `i64` as part of the access, the index is `%b`
(bounded below `2^8`, or by `%b`'s own bound), and the `zext` is no
instruction. On RV32IM the same access is `%i = zext i8 %b to i32`, then
`getelementptr ..., i32 %i`. Since #511 the index was the `i32` word, so
the `zext` stayed an instruction: one more word, one more ancilla, and
its uncompute.

- **The rule** (`index_zext`, called by `memory`). On a 32-bit target a
  `zext iK %b to i32` is read as part of the access when every use of it
  is an access index: each line of the function that names the value,
  but its definition, is a `getelementptr` that names it only as an
  index operand of the index type (`i32 %i`), never as the type or the
  base, and at least one line does. The index is then `%b`, of `K` bits,
  bounded below `2^K` or by `%b`'s own bound (`and`, `lshr` by a
  constant), as on x86-64. Any other use (a `phi`, a call such as a
  panic's argument, a store, an `icmp`, arithmetic) keeps the `zext` an
  instruction, bounded below `2^K` on its form alone. A value named in
  quotes is never read so. A `sext` is read as before. The checker reads
  the same rule apart (recant-smt `llvm_index_zext`).
- **The #540 special reading is gone.** `memory` kept the bound of a mask
  through a 32-bit `zext` (`zext i8 (and x, 15) to i32` at most 15), and
  the checker read the mask under the `zext`. After the rule no lifted
  line needs it: `count_lengths`' index is now the `and` itself, bounded
  at 15 by its mask on both readers, as on x86-64. A `zext` of a mask with
  another use stays an instruction bounded below `2^8` on both readers:
  an access into fewer than 256 words is refused by name
  (`target32_ir::count_lengths_second_use`).
- **The lifts that change** (10, of 151 on RV32IM; LLVM instructions,
  ancillas, compute statements, R-MIR instructions):

  | Function (crates) | Before | After | x86-64 |
  |---|---|---|---|
  | `crc32::update_block` (workloads, kernels, arrays) | 72, 40, 40, 97 | 72, 32, 32, 81 | 72, 32, 32, 81 |
  | `crc32::checksum_table` (workloads, kernels, arrays) | 21, 84, 92, 217 | 21, 76, 84, 201 | 57, 86, 91, 223 |
  | `aes128::sub_bytes_table` (workloads, arrays) | 96, 32, 16, 80 | 96, 16, 0, 48 | 96, 16, 0, 48 |
  | `huffman::count_lengths` (workloads, arrays) | 129, 48, 80, 272 | 129, 32, 64, 240 | 128, 32, 64, 240 |

  The R-MIR of `update_block`, `sub_bytes_table` and `count_lengths` is
  now the x86-64 lift's but for names and source spans. The other 141
  RV32IM lifts and all 146 x86-64 lifts are byte-identical; the lift
  counts stay 151 and 146.
- **What moved**: the crc32 table kernel on the core model
  (`TABLE_BLOCK_RUN` 5,490 → 4,422 PISA-T for 48 bytes, 92.1 per byte;
  `TABLE_BLOCK` and `restated_pins_crc32::BLOCKS`), each back to the
  x86-64 lift's value; one `energy.lock` row,
  `kernels::crc32::update_block` data 81 → 65 and fanouts 113 → 97 (the
  x86-64 lift's); `tests/default_target.rs`' table of differing
  functions, 18 → 16 rows (`update_block` and `sub_bytes_table` left it;
  `checksum_table` and `count_lengths` fell).
- **Tests** (`tests/target32.rs`, no solver): the 8 indexes of
  `update_block` are the `i8` values and no `zext` is left; the near
  misses, each a real line changed in one place (`target32_ir`): a second
  use of the first `zext` in an `icmp`, and as a panic's argument, keep it
  an instruction (its load at the `i32` word, the other 7 as before); a
  `sext` index is refused by its bound as before; the host's `zext` to
  `i32` is refused as before; `count_lengths`' index is its mask, and with
  a second use it is refused (bounded at 255). Mutants killed: the uses
  check dropped, the 32-bit check dropped, each bound `2^K - 1` one too
  high.

## Narrow `xor` straight-line updates in place (#682)

Bitwise `xor` has no carry across bit `w`, so when both operands are
zero-extended below `2^w` (and narrow constants are masked to `2^w - 1`),
32-bit `x ^= e` stays exact and below `2^w`. `straight` now accepts
`width < 32` `xor` updates (tried after `fold_pure` in `walk.rs`, so
single-use narrow XORs continue to fold to 0 statements), and the trusted
structural checker (`recant-smt` `lift_struct_update`) accepts the same
narrow `xor` rule and discharges it via `lift_rules::update_lemma`.

- **What moved**: `crc32::update_block` drops from 16 to 8 ancillas
  (72 LLVM instructions, 8 ancillas, 16 compute statements, 49 R-MIR
  instructions; 0 backend spills; core-model `TABLE_BLOCK_RUN`
  1,788 → 1,398 PISA-T, 29.12 per byte); `crc32::checksum_table` drops
  from 66/60 to 57/52 ancillas (x86-64/RV32IM); `energy.lock` has 0
  raises (`crc32::update_block` fanouts 65 → 49, `ops_narrow` fanouts
  47 → 45).

## Forward single-return read-only table loads (#683)

When a run-time `Op::Load` reads a non-written array (`shadow.is_none()`)
and its sole syntactic use is a single `Term::Ret` operand in the same
block, `Walk::fold_return_load` binds it to `Bind::Load { base, len, idx }`
and pins every variable read by `idx` through `Term::Ret` (`pin_pure_uses`).
`embed` emits `out ^= m[base + bounded(idx)]` directly in the copy block
without an ancilla or uncompute MXOR (1 MXOR total instead of 2).

The trusted structural checker (`recant-smt`: `lift_struct_path`,
`lift_struct_match`, `lift_struct_region`, `lift_store`,
`lift_struct_consume`, `lift_split`)
tracks `Loc::Load` independently, refuses written arrays (`shadow.is_some()`),
stale index variables (`was updated`), non-return reads, output-reading copy
addresses, and `Contract::Consume`, and proves every `lift_load` value and
bound lemma as before.

- **What moved**: `fft::quarter_cos_q15` drops to 2 R-MIR / 12 PISA-T
  instructions (flips to Tier A); `aes128::sub_bytes_table` drops from 32 to
  16 MXORs and 0 ancillas (81 → 49 R-MIR, 598 → 300 PISA-T); `arrays::lookup`
  drops from 2 to 1 MXOR (5 → 3 R-MIR).

## Pad constant global tables to power-of-2 slots (#695)

Constant global tables with `1 < len <= Array::MAX_PAD_SLOTS` (16,384 words,
such as `fft::QUARTER_COS_Q15` with 1,025 `i16` entries and
`deflate::LENGTH_BASE` with 29 `i16` entries; larger tables stay unpadded so
padding cannot push a table over the backend's 32,767-word `MAX_BASE` limit)
reserve `Array::slot_len() = len.checked_next_power_of_two()` data-memory
slots in both `recant-lift` (`memory`, `memory_layout`) and `recant-smt`
(`llvm_mem`) while keeping `Array::bytes`, `Array::init`, and `Kind::Load.len`
exact. Offset-0 loads from such tables pass `slot_len` to `bounded_address`
(and `smt_bounded_address`), emitting `base + (x & (slot_len - 1))` so
`recant-backend::flow::mem::proven` and `recant-smt::backend_terms::term_max`
prove the address below `msize` and elide the 15-instruction bounds guard.
Out-of-bounds accesses at exact index `len` (inside `slot_len`) remain
refused by the lifter and refuted by Z3 `bound`, `cfg load bound`, `lift`,
and `lift-sim` (`oob`).

- **What moved**: `fft::quarter_cos_q15` drops from 10 to 6 PISA-T steps
  (`msize` 1,025 → 2,048, 0 trap stubs, `Compile` 21 → 6);
  `deflate::length_index` elides its `LENGTH_BASE` bounds guard (`msize`
  29 → 32, 0 trap stubs).


## `sha256::compress` whole on RV32IM (#722)

Slice of #507 (an item of #525). RV32IM's `recant_workloads::sha256::compress`
keeps its two loops over the local message schedule `%w` (`[256 x i8]`,
zeroed by `llvm.memset`): `bb15` (48 trips, `w[16..64]`) and `bb28` (64
rounds, five blocks in all: `start, bb15, bb16, bb37, bb28`). It now lifts
whole: R-MIR 2,489 steps (1,200 forward, 1,192 uncompute, 96 memory, 1
control), PISA-T 18,660 (15,781 since #731 picks the resident count, 14,661
since #737 widens the pool), no word erased, equal to native Rust on FIPS
180-4's vectors forward and backward (recant-smt `tests/certs/sha256_rv32.rs`).

- **`llvm.bswap.i32`** (`gate_int`, `parse_inst`, `rules`, `ops_bytes`): the
  four bytes reversed as `(a << 24) | ((a & 0xff00) << 8) | ((a >> 8) &
  0xff00) | (a >> 24)` into a fresh ancilla; other widths are refused.
  `llvm.bitreverse`'s lowering moved to `ops_bytes` with it.
- **The trip fold, wider** (`trip_fold`, `trip_fold_text`): a self-loop `L`
  whose one other predecessor `E` ends `br label %L` and whose exit `X` has
  `L` as its one predecessor, in a function of any blocks, when `L` names a
  local array (#540's three-block loop with a store is the other case).
  A phi whose closure is constants and the loop is control (the counter that
  trails the exit's); every other phi is data: copy 0 reads its value from
  `E`, copy `j` what copy `j - 1` reads for its value from `L`. `E`, the
  copies and `X` become one block under `E`'s label; a later read of a value
  of `L` reads its last copy (a control value read after the loop is refused
  by name). The loops fold one at a time: `compress` becomes one block.
- **The pass order** (`parse_body`): the fold, then the local arrays' pass on
  the folded lines, so every access of `%w` is at a constant offset.
- **Words of a local array** (`local_word`): a fill `llvm.memset` of byte 0
  sets its words to 0 (another byte, a length not whole words, or bytes past
  the array refused by name); `getelementptr [inbounds nuw] i8|[S x i8]` at
  a constant index (negative without flags), inside the array or at its end;
  `store i32` sets a word and `load i32` reads it: the load's line goes and
  every later line reads the stored operand (a word not set refused by name).
  #503's narrower shapes (`gate_touched`) stay on a function whose local
  arrays no word store, load or fill touched (decided by the pass itself
  since #766, before it by the text holding no `llvm.memset`): every #503
  test is unchanged.
- **A word loaded again** (`memory_layout`): in a function the fold merged,
  a second load of a word before any store of it reads the first load's input
  word (`compress` loads `%h` before and after its rounds); elsewhere it is
  refused as before (`arrays::near_misses_of_the_memory_rules_are_refused`).
- **Near misses** (both readers, by name): a 16-bit byte swap, a fill of byte
  1, of 254 bytes, of 260 bytes, an offset before the array or not of a word,
  a byte stored into `%w`, a lifetime start before the first loop, `%h`
  reloaded after its store, 65 rounds, a `samesign` the constants violate, a
  `sext` step, the counter read after its loop.

## Same-module void calls inlined (#766)

`chacha20::block` calls `block_words`, which calls `rounds`: two `call
void` lines of functions the module defines. Both readers now inline them
(this crate's `inline`, recant-smt's `llvm_inline`, no code shared) and
write the same text byte for byte.

- **The production** (`gate_call`): `call void @f(P, ...) #N`, no `tail`,
  one argument or more, each `ptr noalias nofree noundef [readonly]
  [sret([N x i8])] [align A] [captures(none) | captures(address) |
  captures(address, read_provenance)] dereferenceable(N) %v` (the
  attributes in LLVM's order, each at most once) or `i32 noundef %v`. A
  constant argument, another width, `writeonly`, `byval`, `inalloca`,
  `preallocated`, a bundle and a result match none. `@f` must be a
  `define` of the module and `#N` `{ nounwind }` alone. Each argument's
  name is typed by its first token (`gate_names`).
- **The passes** (`parse_body`, five stages): (1) the gate with calls
  taken; (2) each callee gated whole (`gate::function`), at most 4 calls
  deep, no cycle, at most 16,384 lines in all, no `#dbg_` record, nothing
  the panic pass would drop, no `noreturn` group, `void`; (3) the inlining,
  numbered from the body's first line; (4) the gate again on the inlined
  text, in the module with the function's lines replaced, with no call
  taken (a call left is refused); (5) the fold, then the local arrays.
- **The inlining** (`inline`): innermost first, call sites in text order,
  each replacement site `s` numbered in the order made. The callee's lines
  are read on their gate tokens and printed again: a parameter is its
  argument, the entry label the caller's block, any other name or label
  `L` is `inl.<s>.L` (a clash refused). The entry block's lines take the
  call's place; with more blocks, the return block's `ret void` becomes
  the caller's lines after the call to its terminator, and a caller `phi`
  naming the caller's block names the return block. No label is made. One
  `ret void` exactly; each `alloca` in the callee's entry block, and a
  callee with one called only from the caller's entry block as written;
  arguments matching the parameters in number and first token. No callee
  attribute or metadata enters the caller.
- **Local arrays block by block** (`local`, `local_word`, `local_copy`): an
  array's pointers (constant offsets from its `alloca`) hold in every
  block, and every block label unsets its words, so a word is read only in
  the block that set it; a read across blocks is refused by name. The
  narrower shapes are decided by the pass (no word stored, loaded or
  filled), not by the text.
- **Tests**: recant-smt's `tests/certs/chacha20_block_rv32.rs` (the two
  inliners' text for `block` and `block_words` the same; RFC 8439 §2.4.2's
  keystream at counters 1 and 2 forward and backward on R-MIR and PISA-T;
  `lift-struct`, `lift-mem`, `lift-sim` under Z3) and
  `tests/certs/inline_near.rs` (each near miss refused by both inliners by
  name; a `phi` relabeled; a read across blocks refused). The scorecard
  profiles `chacha20::block` whole (recant-cli, 4/12).

## Pad read-only slices to power-of-two slots (#773)

Slice of #355. A read-only slice placed with a capacity (`Array::slice`,
set by `memory_layout` in lockstep with recant-smt's `llvm_mem`) of
`1 < cap <= Array::MAX_SLICE_PAD_SLOTS` (4,096 words) reserves
`cap.next_power_of_two()` slots, as a constant global table does
(#695). The smaller cap leaves room for several slices below the
backend's 32,767-word `MAX_BASE`; a function whose padded arrays
together pass it still fails with `TooMuchMemory`.

- **The mask** (`Memory::load_mask_len`): only a slice load at offset
  0 with a run-time index into a power-of-two `slot_len() > 1` masks
  by `slot_len - 1`. A constant-index load (an unrolled first pass),
  an offset load, cap 1, and an unpadded slice past 4,096 words that is
  not a power of two stay unmasked, bounded by the slice premise.
- **What stays exact**: `Array::len()`, `Kind::Load.len`, and the
  `pre_slice_*` and `pre_narrow_*` premises. A read at index `cap`
  (inside `slot_len`) is still refuted by the slice load bound lemma
  and by `lift-sim`.
- **What moved**: `crc32::checksum` at cap 43 (`msize` 43 → 64, 0
  guard stubs) drops from 4,602 to 4,186 PISA-T steps on the scorecard
  (control 958 → 542); its R-MIR steps (2,164) do not change. #777
  then drops it to 3,474 PISA-T (1,960 R-MIR, 52 memory steps): `kp`
  hoisted out of the loop, each byte loaded straight into the state.

## Fold 9-node bitwise trees under spill pressure (#779)

`fold_pure` (`pure.rs`) folds a single-use tree of up to 8 nodes into
its consumer. A tree of exactly 9 nodes folds too (`over_cap`) when all
three hold:

- it uses only literals, variables, shifts, `^`, `&`, and `|`
  (`is_bitwise_pure`; no compare, arithmetic, or boolean `!`);
- the walk already holds `>= 29` variables, inputs plus ancillas
  (`BITWISE_SPILL_VARS`, recant-backend's `regs::LAST_FREE`:
  `Layout::registers` needs `vars < 29`), so the scalar module spills
  and an ancilla costs memory traffic that a recomputed node does not;
- the instruction has no in-place narrow `xor` form
  (`straight(b, i, true)`), so a byte chain as in `aes128::sbox`
  keeps its update in place.

- **What moved**: only `sha256::compress`, whose 64 `Maj` trees,
  `((a ^ b) & c) ^ (a & b)`, fold. Per call R-MIR drops from 2,489 to
  2,361 steps and PISA-T from 9,751 to 9,495 (memory steps down, forward
  and uncompute up); on the scorecard's 3 blocks, 7,467 to 7,083 R-MIR
  and 29,253 to 28,485 PISA-T. `certs.lock` and `energy.lock` do not
  change. Tests: `tests/lift/pure_fold_bitwise.rs` and recant-smt
  `tests/certs/pure_fold_bitwise.rs`.

## `PidQ15::step` whole on the scorecard (#781)

No lifter change: `PidQ15::step` lifts as #637 states (`&mut PidQ15`
at a 16-bit slot stride, `msize` 16, 9 touched words, 4 stored). The
scorecard (recant-cli) now profiles it whole on Baseline A's `pid`
input.

- **Mixed-width words**: `Word::width` is each field's own width, and
  `Array::width` only the narrowest. recant-cli's `--store` now cuts
  each parameter word to its `Word::width` (an untouched slot keeps the
  `Array::width` cut). Before, every slot got the 16-bit cut, so a
  17-bit `kp` read as 0 and the integrator's words lost their high
  halves. A width past 32 is refused as a lifter bug.
- **The profile**: 32 calls, one per sample of the closed loop. The
  16 state words carry from each call into the next, and the plant
  runs natively between calls. At every sample, R-MIR and PISA-T give
  the same `u[n]` and state, and `u[n]` is the native output. The run
  ends at the native integrator. The totals are 5,664 R-MIR and
  43,648 PISA-T steps. Against the whole `pid` row (3,079 retired,
  an upper bound on the entry's own `N_CMOS`) PISA-T is Tier B. The
  scorecard lists 4 whole entries (crc32, sha256, chacha20, pid).
- **Under the entry contract** (#795): the scorecard now compiles
  each whole entry under its lifted contract (a slice length below the
  power of two above its capacity), and checks every call's store.
  `step` drops to 36,640 PISA-T steps (memory 18,496 -> 11,488), and
  is still Tier B. `crc32::checksum` is now Tier A against
  `crc32_table` (`M` 1.89-3.33x at η 0.9836).

## Count an erased slice loop down (#787)

An erased slice loop (`Form::SliceLen`, the closed-form erase above)
drops its counter `k`. The lifter walks the function once more (charged
once more) in the countdown form, and keeps it only if it is erased too:

```text
rem ^= len;
from i == 0 do rem -= 1; U loop skip until rem == 0
```

- `i` is the counter phi's ancilla: 0 on entry, the passes done by the
  back edge. `rem` (`Role::Down`) is `len - i` at the top, stated
  `Holds::Left(len)`; the header's counter is `i`, and no variable is
  stated `Count`.
- The exit tests a word for 0, so the backend branches on `rem` itself
  (no compare). `rem` leaves the loop 0, so the erase needs only
  `i -= len`.
- Only an erased slice loop changes. A slice loop that is not erased
  and every words-only loop (`ops_loops`, `qr_rounds_a`, `gcd`) keep
  `k`: `energy.lock` and the stored gcd trace do not change (the trace
  is frozen at 483b1ca since #798: `bank_traces.tsv` in recant-spice).
- `crc32::checksum` at cap 43: 3,354 → 3,146 PISA-T (control
  422 → 214); R-MIR stays 1,960 (1,782/12 → 1,784/10). `M` against
  `crc32_table` at η 0.9836 goes from 0.97-1.36x to 1.42-2.25x.

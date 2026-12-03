; Comments and directives
(comment) @comment
(doc_comment) @comment.documentation
(run_directive) @comment.note

; Literals
(number) @number
(string_literal) @string

; Types
(scalar_type) @type.builtin
(struct_definition
  name: (identifier) @type)
(struct_declaration
  type: (identifier) @type)

; Procedures and calls
(procedure
  name: (identifier) @function)
(call_statement
  callee: (identifier) @function.call)
(uncall_statement
  callee: (identifier) @function.call)

; Attributes
(attribute
  "#" @punctuation.special
  name: (identifier) @attribute)
(attribute_args
  (identifier) @constant)
(budget_limit
  class: (identifier) @property)

; Constants
(const_declaration
  name: (identifier) @constant)

; Top-level declarations
(program
  (variable_declaration
    name: (identifier) @variable))
(program
  (array_declaration
    name: (identifier) @variable))
(program
  (struct_declaration
    name: (identifier) @variable))

; Parameters
(parameter
  (variable_declaration
    name: (identifier) @variable.parameter))
(parameter
  (array_declaration
    name: (identifier) @variable.parameter))
(parameter
  (struct_declaration
    name: (identifier) @variable.parameter))

; Struct fields and field access
(field_declaration
  (variable_declaration
    name: (identifier) @property))
(field_declaration
  (array_declaration
    name: (identifier) @property))
(field_declaration
  (struct_declaration
    name: (identifier) @property))

(place
  base: (identifier) @variable)
(place
  field: (identifier) @property)

; Local bindings
(local_statement
  name: (identifier) @variable
  delocal_name: (identifier) @variable)
(for_statement
  variable: (identifier) @variable)
(let_statement
  name: (identifier) @variable)

; Constant words (shift amounts, array lengths, for bounds, budget limits)
(const_word
  (identifier) @constant)

; Builtin data memory
(memory_word
  "m" @variable.builtin)

; Keywords
(edition_declaration
  "edition" @keyword.import)
"import" @keyword.import

[
  "const"
  "struct"
  "array"
  "procedure"
  "local"
  "delocal"
  "let"
] @keyword

(secret_qualifier) @keyword.modifier

[
  "if"
  "then"
  "else"
  "fi"
] @keyword.conditional

[
  "from"
  "do"
  "loop"
  "until"
  "for"
  "to"
  "rof"
] @keyword.repeat

[
  "with"
  "end"
  "call"
  "uncall"
  "park"
  "parkz"
  "wake"
  "wakez"
  "burn"
  "in_exch"
  "out_commit"
  "assert"
  "requires"
  "ensures"
  "invariant"
  "decreases"
  "old"
  "declassify"
] @keyword

(skip_statement) @keyword

; Operators
[
  "+="
  "-="
  "^="
  "rotl="
  "rotr="
  "<=>"
  "="
  "||"
  "&&"
  "=="
  "!="
  "<"
  "<="
  ">"
  ">="
  "<$"
  "<=$"
  ">$"
  ">=$"
  "|"
  "^"
  "&"
  "<<"
  ">>"
  ">>$"
  "+"
  "-"
  "*"
  "/"
  "%"
  "/$"
  "%$"
  "!"
  "~"
] @operator

; Punctuation
[
  "("
  ")"
  "["
  "]"
  "{"
  "}"
] @punctuation.bracket

[
  ","
  ";"
  "."
  ":"
] @punctuation.delimiter

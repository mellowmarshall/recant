; Comments and directives
(comment) @comment
(doc_comment) @comment.documentation
(run_directive) @comment.note

; Literals
(number) @number
(string_literal) @string
(character_literal) @character
(byte_string_literal) @string

; Types
(scalar_type) @type.builtin
(struct_definition
  name: (identifier) @type)
(struct_declaration
  type: (identifier) @type)
(enum_definition
  name: (identifier) @type)
(enum_declaration
  type: (identifier) @type)
(enum_variant
  name: (identifier) @constant)
(variant_tag
  type: (identifier) @type
  variant: (identifier) @constant)

; Procedures and calls
(procedure
  name: (identifier) @function)
(call_statement
  callee: (identifier) @function.call)
(uncall_statement
  callee: (identifier) @function.call)
(modern_procedure
  name: (identifier) @function)
(cant_statement
  callee: (identifier) @function.call)
(recant_statement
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
(const_parameter
  name: (identifier) @constant)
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

(mutable_qualifier) @keyword.modifier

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
(parameter
  name: (identifier) @variable.parameter)
(modern_type
  (identifier) @type)
(typed_declaration
  name: (identifier) @variable)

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
(range_for_statement
  variable: (identifier) @variable)
(modern_local
  name: (identifier) @variable
  delocal_name: (identifier) @variable)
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
  "enum"
  "array"
  "procedure"
  "fn"
  "local"
  "delocal"
  "let"
] @keyword

(secret_qualifier) @keyword.modifier

[
  "if"
  "match"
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
  "in"
  "to"
  "rof"
] @keyword.repeat

[
  "with"
  "end"
  "call"
  "uncall"
  "cant"
  "recant"
  "park"
  "parkz"
  "wake"
  "wakez"
  "burn"
  "in_exch"
  "in_end"
  "out_commit"
  "assert"
  "requires"
  "ensures"
  "invariant"
  "decreases"
  "old"
  "declassify"
] @keyword

(byte_string_length "len" @function.builtin)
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
  "=>"
  ".."
  "..="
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
  "::"
] @punctuation.delimiter

(type_alias name: (identifier) @type)
(type_alias "type" @keyword)
(import_declaration "as" @keyword.import alias: (identifier) @module)
(qualified_name (identifier) @type)

(const_binary_expression operator: _ @operator)
(const_unary_expression operator: _ @operator)

"impl" @keyword
"self" @variable.builtin
(impl_block type: (identifier) @type)
(method_target (identifier) @function.method .)
(impl_block (modern_procedure name: (identifier) @function.method))
(modern_local type: (modern_type (identifier) @type))
(let_statement type: (modern_type (identifier) @type))

(type_const_arguments (const_word (identifier) @constant))
(associated_target (identifier) @function.call)

(associated_target (identifier) @constant)

(retag_statement "retag" @keyword)
(retag_statement "->" @operator)

(cast_expression "as" @keyword)
(cast_expression type: (qualified_name) @type)
(cast_expression type: (identifier) @type)
(const_cast_expression "as" @keyword)
(const_cast_expression type: (identifier) @type)
(const_cast_expression type: (qualified_name) @type)

(scalar_pattern_atom (identifier) @constant)
(scalar_pattern_range [".." "..="] @operator)

(tuple_index) @property

(const_function name: (identifier) @function)
(const_call callee: (identifier) @function.call)
"return" @keyword.return
(const_while "while" @keyword.repeat)
(const_break) @keyword.repeat
(const_continue) @keyword.repeat
(scalar_limit (identifier) @constant.builtin)
(const_method_suffix (identifier) @function.method)
(const_receiver . (identifier) @variable)
(const_receiver "." . (identifier) @property)
(const_field_receiver . (identifier) @variable)
(const_field_receiver "." . (identifier) @property)

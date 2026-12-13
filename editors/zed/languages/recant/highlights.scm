; Comments and directives
(comment) @comment
(doc_comment) @comment.doc
(run_directive) @comment.doc

; Literals
(number) @number
(string_literal) @string
(character_literal) @string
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
  name: (identifier) @variant)
(variant_tag
  type: (identifier) @type
  variant: (identifier) @variant)

; Procedures and calls
(procedure
  name: (identifier) @function)
(call_statement
  callee: (identifier) @function)
(uncall_statement
  callee: (identifier) @function)
(modern_procedure
  name: (identifier) @function)
(cant_statement
  callee: (identifier) @function)
(recant_statement
  callee: (identifier) @function)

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
(const_word
  (identifier) @constant)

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

(mutable_qualifier) @keyword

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

; Builtin data memory
(memory_word
  "m" @variable.special)

; Keywords
(edition_declaration
  "edition" @keyword)
[
  "import"
  "const"
  "struct"
  "enum"
  "array"
  "procedure"
  "fn"
  "impl"
  "if"
  "match"
  "then"
  "else"
  "fi"
  "from"
  "do"
  "loop"
  "until"
  "for"
  "in"
  "to"
  "rof"
  "local"
  "delocal"
  "with"
  "let"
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
  "return"
  "assert"
  "requires"
  "ensures"
  "invariant"
  "decreases"
  "old"
  "declassify"
] @keyword

(secret_qualifier) @keyword
(skip_statement) @keyword
(byte_string_length "len" @function)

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
(import_declaration "as" @keyword alias: (identifier) @variable.special)
(qualified_name (identifier) @type)

(const_binary_expression operator: _ @operator)
(const_unary_expression operator: _ @operator)

"self" @variable.special
(impl_block type: (identifier) @type)
(scalar_limit (identifier) @constant)
(method_target (identifier) @function .)
(impl_block (modern_procedure name: (identifier) @function))
(modern_local type: (modern_type (identifier) @type))
(let_statement type: (modern_type (identifier) @type))

(type_const_arguments (const_word (identifier) @constant))
(associated_target (identifier) @function)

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

(const_function name: (identifier) @function)
(const_call callee: (identifier) @function)
(const_while "while" @keyword)
(const_break) @keyword
(const_continue) @keyword
(const_method_suffix (identifier) @function)
(const_receiver . (identifier) @variable)
(const_receiver "." . (identifier) @property)
(const_field_receiver . (identifier) @variable)
(const_field_receiver "." . (identifier) @property)
(tuple_index) @property

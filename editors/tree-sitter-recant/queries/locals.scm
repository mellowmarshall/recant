; Scopes
[
  (program)
  (struct_definition)
  (procedure)
  (local_statement)
  (for_statement)
  (with_statement)
] @local.scope

; Definitions
(const_declaration
  name: (identifier) @local.definition)
(struct_definition
  name: (identifier) @local.definition)
(variable_declaration
  name: (identifier) @local.definition)
(array_declaration
  name: (identifier) @local.definition)
(struct_declaration
  name: (identifier) @local.definition)
(procedure
  name: (identifier) @local.definition)
(local_statement
  name: (identifier) @local.definition)
(for_statement
  variable: (identifier) @local.definition)
(let_statement
  name: (identifier) @local.definition)

; References
(place
  base: (identifier) @local.reference)
(const_word
  (identifier) @local.reference)
(call_statement
  callee: (identifier) @local.reference)
(uncall_statement
  callee: (identifier) @local.reference)
(struct_declaration
  type: (identifier) @local.reference)
(local_statement
  delocal_name: (identifier) @local.reference)

(const_function) @local.scope
(const_block) @local.scope
(const_comprehension) @local.scope
(const_function_parameter name: (identifier) @local.definition)
(const_let name: (identifier) @local.definition)
(const_for variable: (identifier) @local.definition)
(const_comprehension variable: (identifier) @local.definition)
(const_receiver . (identifier) @local.reference)
(const_field_receiver . (identifier) @local.reference)

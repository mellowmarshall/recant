'use strict';

const list = rule => seq(rule, repeat(seq(',', rule)), optional(','));
const optionalList = rule => optional(list(rule));

module.exports = {
  modern_edition: $ => seq('edition', field('version', alias('"2027"', $.string_literal))),

  _modern_declaration: $ => choice(
    $.const_assert,
    $.const_function,
    $.type_alias,
    alias($.modern_const_declaration, $.const_declaration),
    $.array_declaration,
    $.struct_declaration,
    $.enum_declaration,
    $.variable_declaration,
    $.typed_declaration,
    alias($.modern_struct_definition, $.struct_definition),
    alias($.modern_enum_definition, $.enum_definition),
  ),

  const_assert: $ => seq('const', 'assert', field('condition', $._expression), optional(seq(',', field('message', $.string_literal)))),
  modern_const_declaration: $ => seq('const', field('name', $.identifier), optional(seq(':', $.modern_type)), '=', field('value', $._const_value)),
  _const_value: $ => $._expression,
  const_record_literal: $ => seq(field('type', $._qualified_identifier), '{', optional(choice($.const_record_update, seq($.const_record_field, repeat(seq(',', $.const_record_field)), optional(seq(',', optional($.const_record_update)))))), '}'),
  const_record_field: $ => seq(field('name', $.identifier), optional(seq(':', $._const_value))),
  const_record_update: $ => seq('..', $._expression),
  const_tuple_literal: $ => seq('(', $._const_value, ',', $._const_value, repeat(seq(',', $._const_value)), optional(','), ')'),
  const_array_literal: $ => seq('[', choice($.const_comprehension, seq($._const_value, ';', $._expression), optionalList($._const_value)), ']'),

  type_alias: $ => seq('type', field('name', $.identifier), '=', field('type', $.modern_type)),
  _modern_array_type: $ => seq('[', choice($.tuple_type, $._modern_array_type, $.modern_scalar_type), ';', field('length', $.const_word), ']'),
  modern_scalar_type: $ => choice($.scalar_type, $._modern_named_type),
  _modern_named_type: $ => seq(optional(choice('struct', 'enum')), $._qualified_identifier, optional($.type_const_arguments)),
  modern_tuple_variant: $ => seq('(', list($.modern_scalar_type), ')'),
  modern_let: $ => seq('let', optional($.secret_qualifier), choice(
    seq(field('type', $.scalar_type), field('name', $.identifier)),
    seq(field('name', $.identifier), optional(seq(':', field('type', $.modern_type))))
  ), optional(seq('=', field('value', $._const_value)))),

  typed_declaration: $ => seq(
    optional($.secret_qualifier),
    field('name', $.identifier),
    ':',
    field('type', $.modern_type),
  ),

  tuple_type: $ => seq('(', $.modern_type, ',', $.modern_type, repeat(seq(',', $.modern_type)), optional(','), ')'),
  tuple_index: _ => /0|[1-9][0-9]*/,

  modern_type: $ => seq(
    optional($.secret_qualifier),
    choice(
      $.scalar_type,
      $._modern_named_type,
      $._modern_array_type,
      $.tuple_type,
    ),
  ),

  modern_struct_definition: $ => seq(
    'struct', field('name', $.identifier), optional($.const_parameters), '{',
    list(choice($.field_declaration, alias($.modern_field, $.field_declaration))),
    '}',
  ),
  modern_field: $ => $.typed_declaration,

  modern_enum_definition: $ => seq(
    'enum', field('name', $.identifier), optional($.const_parameters), '{',
    optionalList(alias($.modern_enum_variant, $.enum_variant)),
    '}',
  ),
  modern_enum_variant: $ => seq(
    field('name', $.identifier),
    optional(choice(alias($.modern_tuple_variant, $.tuple_variant), alias($.modern_record_variant, $.record_variant))),
  ),
  modern_record_variant: $ => seq(
    '{', list(choice($.variant_field, alias($.modern_variant_field, $.variant_field))), '}',
  ),
  modern_variant_field: $ => seq(field('name', $.identifier), ':', optional($.secret_qualifier), field('type', $.modern_scalar_type)),

  impl_block: $ => seq('impl', optional($.const_parameters), field('type', $._qualified_identifier), optional($.type_const_arguments), '{', repeat(choice(alias($.modern_const_declaration, $.const_declaration), $.const_function, $.modern_procedure)), '}'),
  receiver_parameter: $ => seq(optional($.secret_qualifier), optional($.borrow_qualifier), optional($.secret_qualifier), 'self'),

  modern_procedure: $ => seq(
    repeat($.attribute),
    'fn',
    field('name', $.identifier),
    optional($.const_parameters),
    alias($.modern_parameter_list, $.parameter_list),
    repeat($._contract_clause),
    field('body', $.block),
  ),
  const_parameters: $ => seq('<', $.const_parameter, repeat(seq(',', $.const_parameter)), '>'),
  const_parameter: $ => seq('const', field('name', $.identifier), ':', 'u32'),
  const_arguments: $ => seq('::', '<', field('value', $.const_word), repeat(seq(',', field('value', $.const_word))), '>'),
  modern_parameter_list: $ => seq(
    '(', optionalList(choice($.receiver_parameter, $.parameter, alias($.typed_parameter, $.parameter))), ')',
  ),
  typed_parameter: $ => seq(
    optional($.secret_qualifier),
    field('name', $.identifier),
    ':',
    optional($.borrow_qualifier),
    field('type', $.modern_type),
  ),

  block: $ => seq('{', repeat(seq($._modern_statement, repeat(';'))), '}'),

  _modern_statement: $ => choice(
    $.retag_statement, $.indexed_swap, $.skip_statement, $.memory_exchange, $.memory_xor, $.array_exchange, $.array_xor,
    $.array_update, $.update_statement, $.swap_statement, $.park_statement, $.wake_statement,
    $.burn_statement, $.in_exch_statement, $.in_end_statement, $.out_commit_statement, $.assert_statement,
    alias($.modern_let, $.let_statement), $.modern_if, $.modern_match, $.cant_statement, $.recant_statement,
    $.modern_loop, $.modern_local, $.range_for_statement, $.modern_with,
  ),

  retag_statement: $ => seq('retag', field('target', choice($.array_element, $.place)), ':', field('from', $.variant_tag), '->', field('to', $.variant_tag)),

  modern_if: $ => seq(
    choice($.if_let, $._modern_conditional),
    optional(seq('fi', field('exit_condition', $._expression))),
  ),
  _modern_conditional: $ => seq(
    'if', field('condition', $._expression), field('consequence', $.block),
    optional(seq('else', field('alternative', choice($.if_let, alias($._modern_conditional, $.modern_if), $.block)))),
  ),
  if_let: $ => seq('if', 'let', field('pattern', $.modern_match_pattern), '=', field('target', choice($.array_element, $.place)), field('consequence', $.block), optional(seq('else', field('alternative', choice($.if_let, alias($._modern_conditional, $.modern_if), $.block))))),
  modern_match: $ => seq(
    'match', field('target', $._expression), '{',
    optionalList(alias($.modern_match_arm, $.match_arm)),
    '}',
  ),
  modern_match_arm: $ => seq(field('pattern', alias($.modern_match_pattern, $.match_pattern)), optional(field('guard', alias($.const_match_guard, $.match_guard))), '=>', field('body', $.block)),
  modern_match_pattern: $ => seq($._modern_pattern_alternative, repeat(seq('|', $._modern_pattern_alternative))),
  _modern_pattern_alternative: $ => choice(prec.dynamic(2, seq($.variant_tag, optional(choice($.tuple_pattern, alias($.modern_record_pattern, $.record_pattern))))), $.identifier, $._scalar_pattern_value, $.scalar_pattern_range),
  _scalar_pattern_value: $ => choice($.const_call, $.scalar_limit, seq('-', $.number), $.number, $.character_literal),
  scalar_pattern_atom: $ => choice($._scalar_pattern_value, $.variant_tag, $.identifier),
  scalar_pattern_range: $ => seq($.scalar_pattern_atom, choice('..', '..='), $.scalar_pattern_atom),
  modern_record_pattern: $ => seq('{', choice('..', seq($.identifier, repeat(seq(',', $.identifier)), optional(seq(',', '..')))), '}'),
  method_target: $ => seq(choice($._qualified_identifier, seq($.place, '[', $._expression, ']')), '.', $.identifier, repeat(seq('.', $.identifier))),
  associated_target: $ => seq($._qualified_identifier, $.const_arguments, '::', $.identifier),
  cant_statement: $ => seq(choice('cant', 'call'), field('callee', choice($.method_target, $.associated_target, $._qualified_identifier)), optional($.const_arguments), alias($.modern_arguments, $.argument_list)),
  recant_statement: $ => seq(choice('recant', 'uncall'), field('callee', choice($.method_target, $.associated_target, $._qualified_identifier)), optional($.const_arguments), alias($.modern_arguments, $.argument_list)),
  modern_arguments: $ => seq('(', optionalList(choice($.array_element, $.place, $.borrow_argument)), ')'),
  modern_loop: $ => seq(
    'from', field('entry', $._expression), repeat($._loop_clause), field('body', $.block),
    optional(seq('loop', field('step', $.block))), 'until', field('exit', $._expression),
  ),
  modern_local: $ => seq(
    'local',
    optional($.secret_qualifier),
    choice(
      seq(field('type', $.scalar_type), field('name', $.identifier)),
      seq(field('name', $.identifier), optional(seq(':', field('type', $.modern_type)))),
    ),
    optional(seq('=', field('initial', $._const_value))), field('body', $.block),
    'delocal', field('delocal_name', $.identifier), optional(seq('=', field('final', $._const_value))),
  ),
  range_for_statement: $ => seq(
    'for', field('variable', $.identifier), 'in',
    $._range,
    field('body', $.block),
  ),
  _range: $ => choice(
    seq('(', field('start', $._expression), field('operator', choice('..=', '..')), field('end', $._expression), ')', $._range_modifiers),
    seq(field('start', $._expression), field('operator', choice('..=', '..')), field('end', $._expression)),
  ),
  _range_modifiers: $ => choice(seq($.step_by, optional($.reverse_range)), seq($.reverse_range, optional($.step_by))),
  step_by: $ => seq('.', 'step_by', '(', $._expression, ')'),
  reverse_range: $ => seq('.', 'rev', '(', ')'),
  modern_with: $ => seq('with', field('setup', $.block), optional('do'), field('body', $.block)),
};

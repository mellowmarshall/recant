'use strict';

module.exports = {
  const_function: $ => seq('const', 'fn', field('name', $.identifier), '(', optional(seq($.const_function_parameter, repeat(seq(',', $.const_function_parameter)), optional(','))), ')', '->', field('type', $.modern_type), $.const_block),
  const_function_parameter: $ => seq(field('name', $.identifier), ':', field('type', $.modern_type)),
  const_block: $ => seq('{', optional(seq($._const_statement, repeat(seq($._const_boundary, $._const_statement)), repeat($._const_boundary))), '}'),
  _const_boundary: _ => choice(';', /\r?\n/),
  _const_statement: $ => choice($.const_assert_statement, $.const_let, $.const_assignment, $.const_if, $.const_for, $.const_while, $.const_break, $.const_continue, $.const_match, $.const_return, $._expression),
  const_let: $ => seq('let', optional('mut'), field('name', $.identifier), optional(seq(':', field('type', $.modern_type))), '=', $._expression),
  const_assignment: $ => seq(field('name', choice($.array_element, $.place)), choice('=', '+=', '-=', '^='), $._expression),
  const_if: $ => prec.right(seq('if', $._expression, $.const_block, optional(seq('else', choice($.const_if, $.const_block))))),
  const_match: $ => seq('match', $._expression, '{', optional(seq($.const_match_arm, repeat(seq(',', $.const_match_arm)), optional(','))), '}'),
  const_match_arm: $ => seq($.modern_match_pattern, '=>', $.const_block),
  const_for: $ => seq('for', field('variable', $.identifier), 'in', $._range, $.const_block),
  const_while: $ => seq('while', $._expression, $.const_block),
  const_break: _ => 'break',
  const_continue: _ => 'continue',
  const_assert_statement: $ => seq('assert', field('condition', $._expression), optional(seq(',', field('message', $.string_literal)))),
  const_return: $ => seq('return', $._expression),
  const_call: $ => seq(field('callee', $._qualified_identifier), '(', optional(seq($._expression, repeat(seq(',', $._expression)), optional(','))), ')', repeat(choice(seq('[', $._expression, ']'), seq('.', choice($.identifier, $.tuple_index))))),
  const_comprehension: $ => seq($._const_value, 'for', field('variable', $.identifier), 'in', $._range),
};

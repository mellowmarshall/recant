'use strict';

module.exports = {
  const_function: $ => seq('const', 'fn', field('name', $.identifier), '(', optional(seq($.const_function_parameter, repeat(seq(',', $.const_function_parameter)), optional(','))), ')', '->', field('type', $.modern_scalar_type), $.const_block),
  const_function_parameter: $ => seq(field('name', $.identifier), ':', field('type', $.modern_scalar_type)),
  const_block: $ => seq('{', optional(seq($._const_statement, repeat(seq($._const_boundary, $._const_statement)), repeat($._const_boundary))), '}'),
  _const_boundary: _ => choice(';', /\r?\n/),
  _const_statement: $ => choice($.const_let, $.const_assignment, $.const_if, $.const_for, $.const_return, $._expression),
  const_let: $ => seq('let', optional('mut'), field('name', $.identifier), optional(seq(':', field('type', $.modern_scalar_type))), '=', $._expression),
  const_assignment: $ => seq(field('name', $.identifier), choice('=', '+=', '-=', '^='), $._expression),
  const_if: $ => prec.right(seq('if', $._expression, $.const_block, optional(seq('else', choice($.const_if, $.const_block))))),
  const_for: $ => seq('for', field('variable', $.identifier), 'in', $._expression, choice('..', '..='), $._expression, $.const_block),
  const_return: $ => seq('return', $._expression),
  const_call: $ => seq(field('callee', $._qualified_identifier), '(', optional(seq($._expression, repeat(seq(',', $._expression)), optional(','))), ')'),
  const_comprehension: $ => seq(choice($.const_array_literal, $._expression), 'for', field('variable', $.identifier), 'in', $._expression, choice('..', '..='), $._expression),
};

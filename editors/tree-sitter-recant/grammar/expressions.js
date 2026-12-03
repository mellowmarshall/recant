'use strict';

module.exports = {
  _expression: $ => choice(
    alias($._logical_or, $.binary_expression),
    $._conjunction,
  ),

  _logical_or: $ => seq(
    field('left', $._expression),
    field('operator', '||'),
    field('right', $._conjunction),
  ),

  _conjunction: $ => choice(
    alias($._logical_and, $.binary_expression),
    $._comparison,
  ),

  _logical_and: $ => seq(
    field('left', $._conjunction),
    field('operator', '&&'),
    field('right', $._comparison),
  ),

  _comparison: $ => choice(
    $.comparison_expression,
    $._bit_or,
  ),

  comparison_expression: $ => seq(
    field('left', $._bit_or),
    field('operator', choice(
      '==', '!=', '<', '<=', '>', '>=', '<$', '<=$', '>$', '>=$',
    )),
    field('right', $._bit_or),
  ),

  _bit_or: $ => choice(
    alias($._bit_or_expr, $.binary_expression),
    $._bit_xor,
  ),

  _bit_or_expr: $ => seq(
    field('left', $._bit_or),
    field('operator', '|'),
    field('right', $._bit_xor),
  ),

  _bit_xor: $ => choice(
    alias($._bit_xor_expr, $.binary_expression),
    $._bit_and,
  ),

  _bit_xor_expr: $ => seq(
    field('left', $._bit_xor),
    field('operator', '^'),
    field('right', $._bit_and),
  ),

  _bit_and: $ => choice(
    alias($._bit_and_expr, $.binary_expression),
    $._shift,
  ),

  _bit_and_expr: $ => seq(
    field('left', $._bit_and),
    field('operator', '&'),
    field('right', $._shift),
  ),

  _shift: $ => choice(
    $.shift_expression,
    $._sum,
  ),

  shift_expression: $ => seq(
    field('left', $._shift),
    field('operator', choice('<<', '>>', '>>$')),
    field('right', $._sum),
  ),

  _sum: $ => choice(
    alias($._sum_expr, $.binary_expression),
    $._product,
  ),

  _sum_expr: $ => seq(
    field('left', $._sum),
    field('operator', choice('+', '-')),
    field('right', $._product),
  ),

  _product: $ => choice(
    alias($._product_expr, $.binary_expression),
    $._unary,
  ),

  _product_expr: $ => seq(
    field('left', $._product),
    field('operator', choice('*', '/', '%', '/$', '%$')),
    field('right', $._unary),
  ),

  _unary: $ => choice(
    $.unary_expression,
    $._primary,
  ),

  unary_expression: $ => seq(
    field('operator', choice('!', '~', '-')),
    field('operand', $._unary),
  ),

  _primary: $ => choice(
    $.number,
    $.old_expression,
    $.declassify_expression,
    $.memory_word,
    $.array_element,
    $.place,
    $.parenthesized_expression,
  ),

  old_expression: $ => seq(
    'old',
    '(',
    field('target', choice($.array_element, $.place)),
    ')',
  ),

  declassify_expression: $ => seq(
    'declassify',
    '(',
    field('value', $._expression),
    ')',
  ),

  parenthesized_expression: $ => seq(
    '(',
    $._expression,
    ')',
  ),
};

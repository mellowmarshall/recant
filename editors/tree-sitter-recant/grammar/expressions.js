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
    $._cast,
  ),

  _product_expr: $ => seq(
    field('left', $._product),
    field('operator', choice('*', '/', '%', '/$', '%$')),
    field('right', $._cast),
  ),

  _cast: $ => choice($.cast_expression, $._unary),

  cast_expression: $ => prec.left(1, seq(
    field('value', $._cast),
    'as',
    field('type', choice($.scalar_type, $._qualified_identifier)),
  )),

  _unary: $ => choice(
    $.unary_expression,
    $._primary,
  ),

  unary_expression: $ => seq(
    field('operator', choice('!', '~', '-')),
    field('operand', $._unary),
  ),

  scalar_limit: $ => seq($.scalar_type, "::", $.identifier),

  _primary: $ => choice(
    $.const_if_expression,
    $.const_match_expression,
    $.const_call,
    $.const_postfix,
    $.const_array_literal,
    $.const_record_literal,
    $.const_tuple_literal,
    $.scalar_limit,
    $.associated_target,
    $.number,
    $.character_literal,
    $.byte_string_literal,
    $.byte_string_index,
    $.byte_string_length,
    $.variant_tag,
    $.old_expression,
    $.declassify_expression,
    $.memory_word,
    $.array_element,
    $.place,
    $.parenthesized_expression,
  ),

  const_postfix: $ => prec.dynamic(-1, prec.left(seq(
    field('receiver', choice(
      $.number,
      $.scalar_limit,
      $.byte_string_literal,
      $.byte_string_index,
      $.const_array_literal,
      $.const_record_literal,
      $.const_tuple_literal,
      $.parenthesized_expression,
      $.const_postfix,
    )),
    choice(
      $.const_method_suffix,
      seq('[', field('index', $._expression), ']'),
      seq('.', field('field', choice($.identifier, $.tuple_index))),
    ),
  ))),

  character_literal: _ => token(/'(?:[\x00-\x09\x0B\x0C\x0E-\x26\x28-\x5B\x5D-\x7F]|\\(?:[nrt0\\']|x[0-9A-Fa-f]{2}))'/),

  byte_string_literal: _ => token(/b"(?:[\x00-\x09\x0B\x0C\x0E-\x21\x23-\x5B\x5D-\x7F]|\\(?:[nrt0\\"]|x[0-9A-Fa-f]{2}))*"/),

  byte_string_index: $ => prec(3, seq(
    field('string', $.byte_string_literal),
    '[',
    field('index', $._expression),
    ']',
  )),

  byte_string_length: $ => seq(
    'len',
    '(',
    field('string', choice($.byte_string_literal, $.const_call, $.array_element, $.associated_target, $.place, $.qualified_name)),
    ')',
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

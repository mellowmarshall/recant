'use strict';

const commaSep1 = rule => seq(rule, repeat(seq(',', rule)));
const commaList = rule => optional(seq(commaSep1(rule), optional(',')));

module.exports = {
  enum_definition: $ => seq(
    'enum',
    field('name', $.identifier),
    '{',
    commaList($.enum_variant),
    '}',
  ),

  enum_declaration: $ => seq(
    optional($.secret_qualifier),
    'enum',
    field('type', $._qualified_identifier),
    field('name', $.identifier),
  ),

  enum_variant: $ => seq(
    field('name', $.identifier),
    optional(choice($.tuple_variant, $.record_variant)),
  ),

  tuple_variant: $ => seq('(', commaSep1($.scalar_type), ')'),

  record_variant: $ => seq('{', commaSep1($.variant_field), '}'),

  variant_field: $ => seq(
    field('type', $.scalar_type),
    field('name', $.identifier),
  ),

  variant_tag: $ => seq(
    field('type', $.identifier),
    '::',
    field('variant', $.identifier),
    repeat(seq('::', field('variant', $.identifier))),
  ),

  match_statement: $ => seq(
    'match',
    field('target', $.place),
    '{',
    commaList($.match_arm),
    '}',
  ),

  match_arm: $ => seq(
    field('pattern', $.match_pattern),
    '=>',
    '{',
    field('body', $.statements),
    '}',
  ),

  match_pattern: $ => choice(
    seq($.variant_tag, optional(choice($.tuple_pattern, $.record_pattern))),
    $.identifier,
  ),

  tuple_pattern: $ => seq('(', commaSep1($.identifier), ')'),

  record_pattern: $ => seq('{', commaSep1($.identifier), '}'),
};

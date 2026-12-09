/**
 * @file Tree-sitter grammar for Recant, synced with spec/lang/grammar.ebnf.
 * @license MIT
 */

/// <reference types="tree-sitter-cli/dsl" />

const tagged = require("./grammar/tagged");
const expressions = require('./grammar/expressions');
const modern = require('./grammar/ed2027');
const constFn = require('./grammar/const_fn');
const statements = require('./grammar/statements');

module.exports = grammar({
  name: 'recant',

  word: $ => $._identifier,

  extras: $ => [
    /[ \t\r\n]/,
    $.doc_comment,
    $.run_directive,
    $.comment,
  ],

  inline: $ => [
    $._update_operator,
    $.modern_scalar_type,
  ],

  conflicts: $ => [
    [$.array_element, $.method_target],
    [$.const_match_arm, $.const_match_expr_arm],
    [$.byte_string_length, $.identifier],
    [$.qualified_name, $._qualified_identifier, $.variant_tag],
    [$._qualified_identifier, $.place],
    [$.memory_xor, $._primary],
    [$.array_xor, $._primary],
    [$.borrow_qualifier],
    [$.import_declaration],
    [$.type_alias, $.identifier],
    [$.qualified_name, $.variant_tag],
    [$.qualified_name, $._qualified_identifier],
    [$.qualified_name],
    [$.place],
    [$.const_call],
    [$.array_element],
    [$._primary, $.const_postfix],
    [$._qualified_identifier, $.array_element],
    [$.const_receiver],
    [$.method_target, $.const_receiver, $.const_field_receiver],
    [$.const_receiver, $.const_field_receiver],
  ],

  rules: {
    program: $ => choice(
      seq(
        optional($.edition_declaration),
        repeat($.import_declaration),
        repeat($._declaration),
        repeat($.procedure),
      ),
      seq(
        alias($.modern_edition, $.edition_declaration),
        repeat(';'),
        repeat(seq($.import_declaration, repeat(';'))),
        repeat(seq($._modern_declaration, repeat(';'))),
        repeat(choice($.impl_block, $.modern_procedure)),
      ),
    ),

    edition_declaration: $ => seq(
      'edition',
      field('version', $.string_literal),
    ),

    import_declaration: $ => prec.right(1, seq(
      'import',
      field('path', $.string_literal),
      optional(seq('as', field('alias', $.identifier))),
    )),

    _declaration: $ => choice(
      $.const_declaration,
      $.struct_definition,
      $.enum_definition,
      $.enum_declaration,
      $.struct_declaration,
      $.array_declaration,
      $.variable_declaration,
    ),

    const_declaration: $ => seq(
      'const',
      field('name', $.identifier),
      '=',
      field('value', $._expression),
    ),

    qualified_name: $ => seq($.identifier, repeat1(seq('::', $.identifier))),
    _qualified_identifier: $ => choice($.identifier, $.qualified_name),

    type_const_arguments: $ => seq('<', $.const_word, repeat(seq(',', $.const_word)), '>'),
    const_word: $ => choice(
      $.const_call,
      $.const_postfix,
      $.scalar_limit,
      $.byte_string_length, $.associated_target,
      $.number,
      $.character_literal,
      $._qualified_identifier,
      $.const_binary_expression,
      $.const_unary_expression,
      $.const_cast_expression,
      $.parenthesized_expression,
    ),
    const_binary_expression: $ => choice(
      ...[['|', 1], ['^', 2], ['&', 3], ['+', 4], ['-', 4], ['*', 5], ['/', 5], ['%', 5]].map(([op, rank]) =>
        prec.left(rank, seq(field('left', $.const_word), field('operator', op), field('right', $.const_word))))),
    const_cast_expression: $ => prec.left(6, seq(field('value', $.const_word), 'as', field('type', choice($.scalar_type, $._qualified_identifier)))),
    const_unary_expression: $ => prec(7, seq(field('operator', choice('-', '~')), $.const_word)),

    struct_definition: $ => seq(
      'struct',
      field('name', $.identifier),
      '{',
      commaSep1($.field_declaration),
      '}',
    ),

    field_declaration: $ => choice(
      $.array_declaration,
      $.enum_declaration,
      $.struct_declaration,
      $.variable_declaration,
    ),

    struct_declaration: $ => seq(
      optional($.secret_qualifier),
      'struct',
      field('type', $._qualified_identifier),
      field('name', $.identifier),
    ),

    array_declaration: $ => seq(
      optional($.secret_qualifier),
      'array',
      optional(field('type', $.scalar_type)),
      field('name', $.identifier),
      '[',
      field('length', $.const_word),
      ']',
    ),

    variable_declaration: $ => seq(
      optional($.secret_qualifier),
      optional(field('type', $.scalar_type)),
      field('name', $.identifier),
    ),

    secret_qualifier: _ => 'secret',

    scalar_type: _ => choice(
      'bool',
      'i8',
      'u8',
      'i16',
      'u16',
      'i32',
      'u32',
      'i64',
      'u64',
    ),

    procedure: $ => seq(
      repeat($.attribute),
      'procedure',
      field('name', $.identifier),
      optional($.parameter_list),
      repeat($._contract_clause),
      field('body', $.statements),
    ),

    attribute: $ => seq(
      '#',
      '[',
      field('name', $.identifier),
      '(',
      field('arguments', $.attribute_args),
      ')',
      ']',
    ),

    attribute_args: $ => choice(
      commaSep1($.budget_limit),
      $.identifier,
    ),

    budget_limit: $ => seq(
      field('class', $.identifier),
      '<=',
      field('limit', $.const_word),
    ),

    parameter_list: $ => seq(
      '(',
      commaSep1($.parameter),
      ')',
    ),

    parameter: $ => seq(
      optional(choice(
        $.borrow_qualifier,
        seq($.secret_qualifier, $.borrow_qualifier),
      )),
      choice(
        $.array_declaration,
        $.enum_declaration,
        $.struct_declaration,
        $.variable_declaration,
      ),
    ),

    borrow_qualifier: $ => seq('&', optional($.mutable_qualifier)),

    mutable_qualifier: _ => 'mut',

    _contract_clause: $ => choice(
      $.requires_clause,
      $.ensures_clause,
    ),

    requires_clause: $ => seq(
      'requires',
      field('condition', $._contract_condition),
    ),

    ensures_clause: $ => seq(
      'ensures',
      field('condition', $._contract_condition),
    ),

    _contract_condition: $ => choice(
      $.update_statement,
      $.swap_statement,
      $.contract_assignment,
      $._expression,
    ),

    contract_assignment: $ => seq(
      field('target', $.place),
      '=',
      field('value', $._expression),
    ),

    ...statements,
    ...expressions,
    ...tagged,
    ...modern,
    ...constFn,

    identifier: $ => choice(
      'type', 'as',
      $._identifier,
      'mut',
      'edition',
      'len',
    ),

    _identifier: _ => /[A-Za-z_][A-Za-z0-9_]*/,

    string_literal: _ => token(/"[^"\r\n]*"/),

    number: _ => token(choice(
      /0[xX][0-9a-fA-F](_?[0-9a-fA-F])*/,
      /0[bB][01](_?[01])*/,
      /[0-9](_?[0-9])*/,
    )),

    doc_comment: _ => token(prec(2, seq('///', /[^\r\n]*/))),

    run_directive: _ => token(prec(2, seq('// run:', /[^\r\n]*/))),

    comment: _ => token(prec(1, seq('//', /[^\r\n]*/))),
  },
});

function commaSep1(rule) {
  return seq(rule, repeat(seq(',', rule)));
}

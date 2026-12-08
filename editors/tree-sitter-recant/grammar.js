/**
 * @file Tree-sitter grammar for Recant, synced with spec/lang/grammar.ebnf.
 * @license MIT
 */

/// <reference types="tree-sitter-cli/dsl" />

const tagged = require("./grammar/tagged");
const expressions = require('./grammar/expressions');
const modern = require('./grammar/ed2027');
const constFn = require('./grammar/const_fn');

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

    statements: $ => seq(
      $._statement,
      repeat(seq(';', $._statement)),
    ),

    _statement: $ => choice(
      $.skip_statement,
      $.memory_exchange,
      $.memory_xor,
      $.array_exchange,
      $.array_xor,
      $.array_update,
      $.update_statement,
      $.swap_statement,
      $.park_statement,
      $.wake_statement,
      $.burn_statement,
      $.in_exch_statement,
      $.out_commit_statement,
      $.assert_statement,
      $.if_statement,
      $.match_statement,
      $.call_statement,
      $.uncall_statement,
      $.loop_statement,
      $.local_statement,
      $.for_statement,
      $.with_statement,
      $.let_statement,
    ),

    skip_statement: _ => 'skip',

    place: $ => seq(
      field('base', $.identifier),
      repeat(seq('.', field('field', choice($.identifier, $.tuple_index)))),
    ),

    update_statement: $ => prec.dynamic(1, seq(
      field('target', $.place),
      field('operator', $._update_operator),
      field('value', $._expression),
    )),

    _update_operator: _ => choice(
      '+=',
      '-=',
      '^=',
      'rotl=',
      'rotr=',
    ),

    swap_statement: $ => seq(
      field('left', $.place),
      '<=>',
      field('right', $.place),
    ),

    memory_exchange: $ => seq(
      field('target', $.place),
      '<=>',
      field('memory', $.memory_word),
    ),

    memory_xor: $ => prec.dynamic(2, seq(
      field('target', $.place),
      '^=',
      field('memory', $.memory_word),
    )),

    memory_word: $ => seq(
      'm',
      '[',
      field('index', $._expression),
      ']',
    ),

    indexed_swap: $ => seq($.array_element, '<=>', choice($.array_element, $.place)),

    array_exchange: $ => seq(
      field('target', $.place),
      '<=>',
      field('element', $.array_element),
    ),

    array_xor: $ => prec.dynamic(2, seq(
      field('target', $.place),
      '^=',
      field('element', $.array_element),
    )),

    array_update: $ => seq(
      field('target', $.array_element),
      field('operator', $._update_operator),
      field('value', $._expression),
    ),

    array_element: $ => seq(
      field('array', choice($.associated_target, $.place, $.qualified_name)),
      '[',
      field('index', $._expression),
      ']',
      repeat(seq('[', field('index', $._expression), ']')),
      repeat(seq('.', field('field', choice($.identifier, $.tuple_index)))),
    ),

    park_statement: $ => seq(
      field('operator', choice('park', 'parkz')),
      field('target', $.place),
    ),

    wake_statement: $ => seq(
      field('operator', choice('wake', 'wakez')),
      field('target', $.place),
    ),

    in_exch_statement: $ => seq('in_exch', field('target', $.place)),
    out_commit_statement: $ => seq('out_commit', field('target', $.place)),

    burn_statement: $ => seq(
      'burn',
      field('target', $.place),
    ),

    assert_statement: $ => seq(
      'assert',
      field('condition', $._expression),
    ),

    if_statement: $ => seq(
      'if',
      field('condition', $._expression),
      'then',
      field('consequence', $.statements),
      optional(seq('else', field('alternative', $.statements))),
      'fi',
      optional(field('exit_condition', $._expression)),
    ),

    call_statement: $ => seq(
      'call',
      field('callee', $._qualified_identifier),
      optional($.argument_list),
    ),

    uncall_statement: $ => seq(
      'uncall',
      field('callee', $._qualified_identifier),
      optional($.argument_list),
    ),

    argument_list: $ => seq(
      '(',
      commaSep1(choice($.place, $.borrow_argument)),
      ')',
    ),

    borrow_argument: $ => seq($.borrow_qualifier, choice($.array_element, $.place)),

    loop_statement: $ => seq(
      'from',
      field('entry', $._expression),
      repeat($._loop_clause),
      'do',
      field('body', $.statements),
      optional(seq('loop', field('step', $.statements))),
      'until',
      field('exit', $._expression),
    ),

    _loop_clause: $ => choice(
      $.invariant_clause,
      $.decreases_clause,
    ),

    invariant_clause: $ => seq(
      'invariant',
      field('condition', $._contract_condition),
    ),

    decreases_clause: $ => seq(
      'decreases',
      field('measure', $._contract_condition),
    ),

    local_statement: $ => seq(
      'local',
      optional($.secret_qualifier),
      optional(field('type', $.scalar_type)),
      field('name', $.identifier),
      '=',
      field('initial', $._expression),
      'do',
      field('body', $.statements),
      'delocal',
      field('delocal_name', $.identifier),
      '=',
      field('final', $._expression),
    ),

    for_statement: $ => seq(
      'for',
      field('variable', $.identifier),
      '=',
      field('start', $.const_word),
      'to',
      field('end', $.const_word),
      'do',
      field('body', $.statements),
      'rof',
    ),

    with_statement: $ => seq(
      'with',
      field('setup', $.statements),
      'do',
      field('body', $.statements),
      'end',
    ),

    let_statement: $ => seq(
      'let',
      optional($.secret_qualifier),
      choice(
        seq(field('type', $.scalar_type), field('name', $.identifier)),
        seq(field('name', $.identifier), optional(seq(':', field('type', $.scalar_type)))),
      ),
      '=',
      field('value', $._expression),
    ),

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

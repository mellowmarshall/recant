'use strict';

module.exports = {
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
    $.in_end_statement,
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
  in_end_statement: $ => seq('in_end', field('target', $.place)),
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
    choice($.place, $.borrow_argument),
    repeat(seq(',', choice($.place, $.borrow_argument))),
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
};

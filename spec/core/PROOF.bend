# Recant core: proofs of the laws in LAWS.bend.

import Base
import ./core.bend as C
import ./LAWS.bend as Laws

# a type picked by a Bool: a rewrite through it refutes True{} == False{}
def BD(b: Bool, t: Type, f: Type) -> Type:
  match b:
    case True{}:
      t
    case False{}:
      f

# Word lemmas (every width n)
# ---------------------------

# an add with carry-in c is undone by a subtract with carry-in (not c)
def add_sub_go(n: Nat, a: Word(n), +b: Word(n), c: Bool) ->
  {Word.adc(n, Word.adc(n, a, b, False{}, c), b, True{}, Bool.not(c)) == a : Word(n)}:
  match n:
    case 0n:
      match a b:
        case WNil{} WNil{}:
          {==}
    case 1n+p:
      match a b c:
        case WCon{False{}, at} WCon{False{}, bt} False{}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{False{}, w},
            Word.adc(p, Word.adc(p, at, bt, False{}, False{}), bt, True{}, True{}), at,
            add_sub_go(p, at, bt, False{}))
        case WCon{False{}, at} WCon{False{}, bt} True{}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{False{}, w},
            Word.adc(p, Word.adc(p, at, bt, False{}, False{}), bt, True{}, True{}), at,
            add_sub_go(p, at, bt, False{}))
        case WCon{False{}, at} WCon{True{}, bt} False{}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{False{}, w},
            Word.adc(p, Word.adc(p, at, bt, False{}, False{}), bt, True{}, True{}), at,
            add_sub_go(p, at, bt, False{}))
        case WCon{False{}, at} WCon{True{}, bt} True{}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{False{}, w},
            Word.adc(p, Word.adc(p, at, bt, False{}, True{}), bt, True{}, False{}), at,
            add_sub_go(p, at, bt, True{}))
        case WCon{True{}, at} WCon{False{}, bt} False{}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{True{}, w},
            Word.adc(p, Word.adc(p, at, bt, False{}, False{}), bt, True{}, True{}), at,
            add_sub_go(p, at, bt, False{}))
        case WCon{True{}, at} WCon{False{}, bt} True{}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{True{}, w},
            Word.adc(p, Word.adc(p, at, bt, False{}, True{}), bt, True{}, False{}), at,
            add_sub_go(p, at, bt, True{}))
        case WCon{True{}, at} WCon{True{}, bt} False{}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{True{}, w},
            Word.adc(p, Word.adc(p, at, bt, False{}, True{}), bt, True{}, False{}), at,
            add_sub_go(p, at, bt, True{}))
        case WCon{True{}, at} WCon{True{}, bt} True{}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{True{}, w},
            Word.adc(p, Word.adc(p, at, bt, False{}, True{}), bt, True{}, False{}), at,
            add_sub_go(p, at, bt, True{}))

# a subtract with carry-in c is undone by an add with carry-in (not c)
def sub_add_go(n: Nat, a: Word(n), +b: Word(n), c: Bool) ->
  {Word.adc(n, Word.adc(n, a, b, True{}, c), b, False{}, Bool.not(c)) == a : Word(n)}:
  match n:
    case 0n:
      match a b:
        case WNil{} WNil{}:
          {==}
    case 1n+p:
      match a b c:
        case WCon{False{}, at} WCon{False{}, bt} False{}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{False{}, w},
            Word.adc(p, Word.adc(p, at, bt, True{}, False{}), bt, False{}, True{}), at,
            sub_add_go(p, at, bt, False{}))
        case WCon{False{}, at} WCon{False{}, bt} True{}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{False{}, w},
            Word.adc(p, Word.adc(p, at, bt, True{}, True{}), bt, False{}, False{}), at,
            sub_add_go(p, at, bt, True{}))
        case WCon{False{}, at} WCon{True{}, bt} False{}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{False{}, w},
            Word.adc(p, Word.adc(p, at, bt, True{}, False{}), bt, False{}, True{}), at,
            sub_add_go(p, at, bt, False{}))
        case WCon{False{}, at} WCon{True{}, bt} True{}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{False{}, w},
            Word.adc(p, Word.adc(p, at, bt, True{}, False{}), bt, False{}, True{}), at,
            sub_add_go(p, at, bt, False{}))
        case WCon{True{}, at} WCon{False{}, bt} False{}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{True{}, w},
            Word.adc(p, Word.adc(p, at, bt, True{}, True{}), bt, False{}, False{}), at,
            sub_add_go(p, at, bt, True{}))
        case WCon{True{}, at} WCon{False{}, bt} True{}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{True{}, w},
            Word.adc(p, Word.adc(p, at, bt, True{}, True{}), bt, False{}, False{}), at,
            sub_add_go(p, at, bt, True{}))
        case WCon{True{}, at} WCon{True{}, bt} False{}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{True{}, w},
            Word.adc(p, Word.adc(p, at, bt, True{}, False{}), bt, False{}, True{}), at,
            sub_add_go(p, at, bt, False{}))
        case WCon{True{}, at} WCon{True{}, bt} True{}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{True{}, w},
            Word.adc(p, Word.adc(p, at, bt, True{}, True{}), bt, False{}, False{}), at,
            sub_add_go(p, at, bt, True{}))

def xor_cancel(n: Nat, a: Word(n), +b: Word(n)) -> {Word.xor(n, Word.xor(n, a, b), b) == a : Word(n)}:
  match n:
    case 0n:
      match a b:
        case WNil{} WNil{}:
          {==}
    case 1n+p:
      match a b:
        case WCon{False{}, at} WCon{False{}, bt}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{False{}, w},
            Word.xor(p, Word.xor(p, at, bt), bt), at, xor_cancel(p, at, bt))
        case WCon{False{}, at} WCon{True{}, bt}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{False{}, w},
            Word.xor(p, Word.xor(p, at, bt), bt), at, xor_cancel(p, at, bt))
        case WCon{True{}, at} WCon{False{}, bt}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{True{}, w},
            Word.xor(p, Word.xor(p, at, bt), bt), at, xor_cancel(p, at, bt))
        case WCon{True{}, at} WCon{True{}, bt}:
          Equal.cong(Word(p), Word(1n+p), w => WCon{True{}, w},
            Word.xor(p, Word.xor(p, at, bt), bt), at, xor_cancel(p, at, bt))

# Bool lemmas
# -----------

def not_true(b: Bool, +h: {Bool.not(b) == True{} : Bool}) -> {b == False{} : Bool}:
  match b:
    case False{}:
      {==}
    case True{}:
      %h : BD(_, {True{} == False{} : Bool}, Unit)
      Unit{}

def and_true_l(a: Bool, -b: Bool, +h: {Bool.and(a, b) == True{} : Bool}) -> {a == True{} : Bool}:
  match a:
    case True{}:
      {==}
    case False{}:
      %h : BD(_, {False{} == True{} : Bool}, Unit)
      Unit{}

def and_true_r(a: Bool, -b: Bool, +h: {Bool.and(a, b) == True{} : Bool}) -> {b == True{} : Bool}:
  match a:
    case True{}:
      h
    case False{}:
      %h : BD(_, {b == True{} : Bool}, Unit)
      Unit{}

def or_false_l(a: Bool, -b: Bool, +h: {Bool.or(a, b) == False{} : Bool}) -> {a == False{} : Bool}:
  match a:
    case False{}:
      {==}
    case True{}:
      %h : BD(_, Unit, {True{} == False{} : Bool})
      Unit{}

def and_true_id(b: Bool) -> {Bool.and(b, True{}) == b : Bool}:
  match b:
    case True{}:
      {==}
    case False{}:
      {==}

def same_refl(+x: Nat) -> {C.same(x, x) == True{} : Bool}:
  match x:
    case 0n:
      {==}
    case 1n+p:
      same_refl(p)

def same_eq(a: Nat, b: Nat, +h: {C.same(a, b) == True{} : Bool}) -> {a == b : Nat}:
  match a b:
    case 0n 0n:
      {==}
    case 0n 1n+q:
      %h : BD(_, {0n == 1n+q : Nat}, Unit)
      Unit{}
    case 1n+p 0n:
      %h : BD(_, {1n+p == 0n : Nat}, Unit)
      Unit{}
    case 1n+p 1n+q:
      Equal.cong(Nat, Nat, m => 1n+m, p, q, same_eq(p, q, h))

def or_false_r(a: Bool, -b: Bool, +h: {Bool.or(a, b) == False{} : Bool}) -> {b == False{} : Bool}:
  match a:
    case False{}:
      h
    case True{}:
      %h : BD(_, Unit, {b == False{} : Bool})
      Unit{}

# Store lemmas
# ------------

def apply_cancel(op: C.Op, h: Word(32n), +k: Word(32n)) ->
  {C.apply(C.op_inv(op), C.apply(op, h, k), k) == h : Word(32n)}:
  match op:
    case C.OAdd{}:
      add_sub_go(32n, h, k, False{})
    case C.OSub{}:
      sub_add_go(32n, h, k, True{})
    case C.OXor{}:
      xor_cancel(32n, h, k)

def upd_cancel(+op: C.Op, s: C.Store, x: Nat, +k: Word(32n)) ->
  {C.upd(C.op_inv(op), C.upd(op, s, x, k), x, k) == s : C.Store}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x:
        case 0n:
          Equal.cong(Word(32n), C.Store, w => C.StCon{w, t},
            C.apply(C.op_inv(op), C.apply(op, h, k), k), h, apply_cancel(op, h, k))
        case 1n+p:
          Equal.cong(C.Store, C.Store, r => C.StCon{h, r},
            C.upd(C.op_inv(op), C.upd(op, t, p, k), p, k), t, upd_cancel(op, t, p, k))

def get_upd_other(+op: C.Op, s: C.Store, x: Nat, y: Nat, +k: Word(32n), +ne: {C.same(x, y) == False{} : Bool}) ->
  {C.get(C.upd(op, s, x, k), y) == C.get(s, y) : Word(32n)}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x y:
        case 0n 0n:
          %ne : BD(_, Unit, {C.get(C.upd(op, C.StCon{h, t}, 0n, k), 0n) == C.get(C.StCon{h, t}, 0n) : Word(32n)})
          Unit{}
        case 0n 1n+q:
          {==}
        case 1n+p 0n:
          {==}
        case 1n+p 1n+q:
          get_upd_other(op, t, p, q, k, ne)

def len_upd(+op: C.Op, s: C.Store, x: Nat, +k: Word(32n)) -> {C.len(C.upd(op, s, x, k)) == C.len(s) : Nat}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(Nat, Nat, m => 1n+m, C.len(C.upd(op, t, p, k)), C.len(t), len_upd(op, t, p, k))

# updating x does not change an expression in which x does not occur
def eval_upd(+op: C.Op, +e: C.Exp, +s: C.Store, +x: Nat, +k: Word(32n), +no: {C.occurs(x, e) == False{} : Bool}) ->
  {C.eval(e, C.upd(op, s, x, k)) == C.eval(e, s) : Word(32n)}:
  match e:
    case C.ELit{v}:
      {==}
    case C.EVar{y}:
      get_upd_other(op, s, x, y, k, no)
    case C.ENot{a}:
      %eval_upd(op, a, s, x, k, no) :
        {C.b2w(Bool.not(C.truth(C.eval(a, C.upd(op, s, x, k))))) == C.b2w(Bool.not(C.truth(_))) : Word(32n)}
      {==}
    case C.EAdd{a, b}:
      %eval_upd(op, b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.add(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.add(32n, C.eval(a, s), _) : Word(32n)}
      %eval_upd(op, a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.add(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.add(32n, _, C.eval(b, C.upd(op, s, x, k))) : Word(32n)}
      {==}
    case C.ESub{a, b}:
      %eval_upd(op, b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.sub(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.sub(32n, C.eval(a, s), _) : Word(32n)}
      %eval_upd(op, a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.sub(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.sub(32n, _, C.eval(b, C.upd(op, s, x, k))) : Word(32n)}
      {==}
    case C.EXor{a, b}:
      %eval_upd(op, b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.xor(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.xor(32n, C.eval(a, s), _) : Word(32n)}
      %eval_upd(op, a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.xor(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.xor(32n, _, C.eval(b, C.upd(op, s, x, k))) : Word(32n)}
      {==}
    case C.EAnd{a, b}:
      %eval_upd(op, b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.and(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.and(32n, C.eval(a, s), _) : Word(32n)}
      %eval_upd(op, a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.and(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.and(32n, _, C.eval(b, C.upd(op, s, x, k))) : Word(32n)}
      {==}
    case C.EOr{a, b}:
      %eval_upd(op, b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.or(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.or(32n, C.eval(a, s), _) : Word(32n)}
      %eval_upd(op, a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.or(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.or(32n, _, C.eval(b, C.upd(op, s, x, k))) : Word(32n)}
      {==}
    case C.EEq{a, b}:
      %eval_upd(op, b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.b2w(Cmp.is_eq(Word.cmp(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))))) == C.b2w(Cmp.is_eq(Word.cmp(32n, C.eval(a, s), _))) : Word(32n)}
      %eval_upd(op, a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.b2w(Cmp.is_eq(Word.cmp(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))))) == C.b2w(Cmp.is_eq(Word.cmp(32n, _, C.eval(b, C.upd(op, s, x, k))))) : Word(32n)}
      {==}
    case C.ELt{a, b}:
      %eval_upd(op, b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.b2w(Cmp.is_lt(Word.cmp(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))))) == C.b2w(Cmp.is_lt(Word.cmp(32n, C.eval(a, s), _))) : Word(32n)}
      %eval_upd(op, a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.b2w(Cmp.is_lt(Word.cmp(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))))) == C.b2w(Cmp.is_lt(Word.cmp(32n, _, C.eval(b, C.upd(op, s, x, k))))) : Word(32n)}
      {==}

# the run-time check of an update does not change when the store is updated
def upd_ok_upd(+x: Nat, +e: C.Exp, +op: C.Op, +s: C.Store, +y: Nat, +k: Word(32n)) ->
  {C.upd_ok(x, e, C.upd(op, s, y, k)) == C.upd_ok(x, e, s) : Bool}:
  %Equal.sym(Nat, C.len(C.upd(op, s, y, k)), C.len(s), len_upd(op, s, y, k)) :
    {Bool.and(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, _), C.vars_in(_, e))) == C.upd_ok(x, e, s) : Bool}
  {==}

# Stop lemmas
# -----------

# a stopped state stays stopped
def stop_stays(+ps: C.Procs, +k: Nat, +c: C.Stmt, +w: C.Stop) -> {C.exec(ps, k, c, C.RStop{w}) == C.RStop{w} : C.Outcome}:
  match k:
    case 0n:
      {==}
    case 1n+j:
      match c:
        case C.SSkip{}:
          {==}
        case C.SUpd{op, x, e}:
          {==}
        case C.SSeq{a, b}:
          %Equal.sym(C.Outcome, C.exec(ps, 1n+j, a, C.RStop{w}), C.RStop{w}, stop_stays(ps, 1n+j, a, w)) :
            {C.exec(ps, 1n+j, b, _) == C.RStop{w} : C.Outcome}
          stop_stays(ps, 1n+j, b, w)
        case C.SIf{c, t, f, d}:
          {==}
        case C.SCall{p}:
          {==}
        case C.SUncall{p}:
          {==}

# an inverse run commutes with the success check of a later statement
def push(+ps: C.Procs, +k: Nat, +a: C.Stmt, r: C.Outcome, +x: C.Outcome) ->
  {C.exec(ps, k, C.inv(a), Laws.restored(r, x)) == Laws.restored(r, C.exec(ps, k, C.inv(a), x)) : C.Outcome}:
  match r:
    case C.ROk{m}:
      {==}
    case C.RStop{w}:
      stop_stays(ps, k, C.inv(a), w)

# if a sequence finished, its first part finished
def collapse(+ps: C.Procs, +k: Nat, +b: C.Stmt, x: C.Outcome, +st: C.Outcome) ->
  {Laws.restored(C.exec(ps, k, b, x), Laws.restored(x, st)) == Laws.restored(C.exec(ps, k, b, x), st) : C.Outcome}:
  match x:
    case C.ROk{m}:
      {==}
    case C.RStop{w}:
      %Equal.sym(C.Outcome, C.exec(ps, k, b, C.RStop{w}), C.RStop{w}, stop_stays(ps, k, b, w)) :
        {Laws.restored(_, C.RStop{w}) == Laws.restored(_, st) : C.Outcome}
      {==}

# Inverse lemmas
# --------------

def op_inv_inv(op: C.Op) -> {C.op_inv(C.op_inv(op)) == op : C.Op}:
  match op:
    case C.OAdd{}:
      {==}
    case C.OSub{}:
      {==}
    case C.OXor{}:
      {==}

def inv_inv_lem(+c: C.Stmt) -> {C.inv(C.inv(c)) == c : C.Stmt}:
  match c:
    case C.SSkip{}:
      {==}
    case C.SUpd{op, x, e}:
      Equal.cong(C.Op, C.Stmt, o => C.SUpd{o, x, e}, C.op_inv(C.op_inv(op)), op, op_inv_inv(op))
    case C.SSeq{a, b}:
      %Equal.sym(C.Stmt, C.inv(C.inv(a)), a, inv_inv_lem(a)) :
        {C.SSeq{_, C.inv(C.inv(b))} == C.SSeq{a, b} : C.Stmt}
      %Equal.sym(C.Stmt, C.inv(C.inv(b)), b, inv_inv_lem(b)) :
        {C.SSeq{a, _} == C.SSeq{a, b} : C.Stmt}
      {==}
    case C.SIf{c, t, f, d}:
      %Equal.sym(C.Stmt, C.inv(C.inv(t)), t, inv_inv_lem(t)) :
        {C.SIf{c, _, C.inv(C.inv(f)), d} == C.SIf{c, t, f, d} : C.Stmt}
      %Equal.sym(C.Stmt, C.inv(C.inv(f)), f, inv_inv_lem(f)) :
        {C.SIf{c, t, _, d} == C.SIf{c, t, f, d} : C.Stmt}
      {==}
    case C.SCall{p}:
      {==}
    case C.SUncall{p}:
      {==}


# Update lemma for L1
# -------------------

# b is the update's run-time check on s
def upd_rev(+ps: C.Procs, +j: Nat, +op: C.Op, +x: Nat, +e: C.Exp, +s: C.Store, b: Bool, +eq: {C.upd_ok(x, e, s) == b : Bool}) ->
  {C.exec(ps, 1n+j, C.SUpd{C.op_inv(op), x, e}, C.upsel(b, op, s, x, e)) == Laws.restored(C.upsel(b, op, s, x, e), C.ROk{s}) : C.Outcome}:
  match b:
    case False{}:
      {==}
    case True{}:
      %Equal.sym(Bool, C.upd_ok(x, e, C.upd(op, s, x, C.eval(e, s))), C.upd_ok(x, e, s),
        upd_ok_upd(x, e, op, s, x, C.eval(e, s))) :
        {C.upsel(_, C.op_inv(op), C.upd(op, s, x, C.eval(e, s)), x, e) == C.ROk{s} : C.Outcome}
      %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, eq) :
        {C.upsel(_, C.op_inv(op), C.upd(op, s, x, C.eval(e, s)), x, e) == C.ROk{s} : C.Outcome}
      %Equal.sym(Word(32n), C.eval(e, C.upd(op, s, x, C.eval(e, s))), C.eval(e, s),
        eval_upd(op, e, s, x, C.eval(e, s),
          not_true(C.occurs(x, e), and_true_l(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, C.len(s)), C.vars_in(C.len(s), e)), eq)))) :
        {C.ROk{C.upd(C.op_inv(op), C.upd(op, s, x, C.eval(e, s)), x, _)} == C.ROk{s} : C.Outcome}
      Equal.cong(C.Store, C.Outcome, r => C.ROk{r},
        C.upd(C.op_inv(op), C.upd(op, s, x, C.eval(e, s)), x, C.eval(e, s)), s,
        upd_cancel(op, s, x, C.eval(e, s)))

# Conditional lemmas for L1
# -------------------------

# the then-branch finished with s1; bv and bd are the exit assertion's read
# check and value on s1
def if_true_ok(+ps: C.Procs, +j: Nat, +c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, +s1: C.Store, bv: Bool, bd: Bool,
  +eqvc: {C.vars_in(C.len(s), c) == True{} : Bool},
  +eqc: {C.truth(C.eval(c, s)) == True{} : Bool},
  +eqvd: {C.vars_in(C.len(s1), d) == bv : Bool},
  +eqd: {C.truth(C.eval(d, s1)) == bd : Bool},
  +ih: {C.exec(ps, 1n+j, C.inv(t), C.ROk{s1}) == C.ROk{s} : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SIf{d, C.inv(t), C.inv(f), c}, C.chk(bv, C.keep(C.beq(bd, True{}), s1))) == Laws.restored(C.chk(bv, C.keep(C.beq(bd, True{}), s1)), C.ROk{s}) : C.Outcome}:
  match bv:
    case False{}:
      {==}
    case True{}:
      match bd:
        case True{}:
          %Equal.sym(Bool, C.vars_in(C.len(s1), d), True{}, eqvd) :
            {C.chk(_, C.ifsel(C.truth(C.eval(d, s1)), c, C.exec(ps, 1n+j, C.inv(t), C.ROk{s1}), C.exec(ps, 1n+j, C.inv(f), C.ROk{s1}))) == C.ROk{s} : C.Outcome}
          %Equal.sym(Bool, C.truth(C.eval(d, s1)), True{}, eqd) :
            {C.chk(True{}, C.ifsel(_, c, C.exec(ps, 1n+j, C.inv(t), C.ROk{s1}), C.exec(ps, 1n+j, C.inv(f), C.ROk{s1}))) == C.ROk{s} : C.Outcome}
          %Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.inv(t), C.ROk{s1}), C.ROk{s}, ih) :
            {C.exit(True{}, c, _) == C.ROk{s} : C.Outcome}
          %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, eqvc) :
            {C.chk(_, C.keep(C.beq(C.truth(C.eval(c, s)), True{}), s)) == C.ROk{s} : C.Outcome}
          %Equal.sym(Bool, C.truth(C.eval(c, s)), True{}, eqc) :
            {C.chk(True{}, C.keep(C.beq(_, True{}), s)) == C.ROk{s} : C.Outcome}
          {==}
        case False{}:
          {==}

def if_false_ok(+ps: C.Procs, +j: Nat, +c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, +s1: C.Store, bv: Bool, bd: Bool,
  +eqvc: {C.vars_in(C.len(s), c) == True{} : Bool},
  +eqc: {C.truth(C.eval(c, s)) == False{} : Bool},
  +eqvd: {C.vars_in(C.len(s1), d) == bv : Bool},
  +eqd: {C.truth(C.eval(d, s1)) == bd : Bool},
  +ih: {C.exec(ps, 1n+j, C.inv(f), C.ROk{s1}) == C.ROk{s} : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SIf{d, C.inv(t), C.inv(f), c}, C.chk(bv, C.keep(C.beq(bd, False{}), s1))) == Laws.restored(C.chk(bv, C.keep(C.beq(bd, False{}), s1)), C.ROk{s}) : C.Outcome}:
  match bv:
    case False{}:
      {==}
    case True{}:
      match bd:
        case False{}:
          %Equal.sym(Bool, C.vars_in(C.len(s1), d), True{}, eqvd) :
            {C.chk(_, C.ifsel(C.truth(C.eval(d, s1)), c, C.exec(ps, 1n+j, C.inv(t), C.ROk{s1}), C.exec(ps, 1n+j, C.inv(f), C.ROk{s1}))) == C.ROk{s} : C.Outcome}
          %Equal.sym(Bool, C.truth(C.eval(d, s1)), False{}, eqd) :
            {C.chk(True{}, C.ifsel(_, c, C.exec(ps, 1n+j, C.inv(t), C.ROk{s1}), C.exec(ps, 1n+j, C.inv(f), C.ROk{s1}))) == C.ROk{s} : C.Outcome}
          %Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.inv(f), C.ROk{s1}), C.ROk{s}, ih) :
            {C.exit(False{}, c, _) == C.ROk{s} : C.Outcome}
          %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, eqvc) :
            {C.chk(_, C.keep(C.beq(C.truth(C.eval(c, s)), False{}), s)) == C.ROk{s} : C.Outcome}
          %Equal.sym(Bool, C.truth(C.eval(c, s)), False{}, eqc) :
            {C.chk(True{}, C.keep(C.beq(_, False{}), s)) == C.ROk{s} : C.Outcome}
          {==}
        case True{}:
          {==}

def if_branch_true(+ps: C.Procs, +j: Nat, +c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, +r1: C.Outcome,
  +eqvc: {C.vars_in(C.len(s), c) == True{} : Bool},
  +eqc: {C.truth(C.eval(c, s)) == True{} : Bool},
  +ih: {C.exec(ps, 1n+j, C.inv(t), r1) == Laws.restored(r1, C.ROk{s}) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SIf{d, C.inv(t), C.inv(f), c}, C.exit(True{}, d, r1)) == Laws.restored(C.exit(True{}, d, r1), C.ROk{s}) : C.Outcome}:
  match r1:
    case C.ROk{s1}:
      if_true_ok(ps, j, c, d, t, f, s, s1, C.vars_in(C.len(s1), d), C.truth(C.eval(d, s1)), eqvc, eqc, {==}, {==}, ih)
    case C.RStop{w}:
      {==}

def if_branch_false(+ps: C.Procs, +j: Nat, +c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, +r2: C.Outcome,
  +eqvc: {C.vars_in(C.len(s), c) == True{} : Bool},
  +eqc: {C.truth(C.eval(c, s)) == False{} : Bool},
  +ih: {C.exec(ps, 1n+j, C.inv(f), r2) == Laws.restored(r2, C.ROk{s}) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SIf{d, C.inv(t), C.inv(f), c}, C.exit(False{}, d, r2)) == Laws.restored(C.exit(False{}, d, r2), C.ROk{s}) : C.Outcome}:
  match r2:
    case C.ROk{s1}:
      if_false_ok(ps, j, c, d, t, f, s, s1, C.vars_in(C.len(s1), d), C.truth(C.eval(d, s1)), eqvc, eqc, {==}, {==}, ih)
    case C.RStop{w}:
      {==}

def if_case(+ps: C.Procs, +j: Nat, +c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, bc: Bool, +r1: C.Outcome, +r2: C.Outcome,
  +eqvc: {C.vars_in(C.len(s), c) == True{} : Bool},
  +eqc: {C.truth(C.eval(c, s)) == bc : Bool},
  +iht: {C.exec(ps, 1n+j, C.inv(t), r1) == Laws.restored(r1, C.ROk{s}) : C.Outcome},
  +ihf: {C.exec(ps, 1n+j, C.inv(f), r2) == Laws.restored(r2, C.ROk{s}) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SIf{d, C.inv(t), C.inv(f), c}, C.ifsel(bc, d, r1, r2)) == Laws.restored(C.ifsel(bc, d, r1, r2), C.ROk{s}) : C.Outcome}:
  match bc:
    case True{}:
      if_branch_true(ps, j, c, d, t, f, s, r1, eqvc, eqc, iht)
    case False{}:
      if_branch_false(ps, j, c, d, t, f, s, r2, eqvc, eqc, ihf)

# vc is the entry condition's read check on s
def if_entry(+ps: C.Procs, +j: Nat, +c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, vc: Bool,
  +eqvc: {C.vars_in(C.len(s), c) == vc : Bool},
  +iht: {C.exec(ps, 1n+j, C.inv(t), C.exec(ps, 1n+j, t, C.ROk{s})) == Laws.restored(C.exec(ps, 1n+j, t, C.ROk{s}), C.ROk{s}) : C.Outcome},
  +ihf: {C.exec(ps, 1n+j, C.inv(f), C.exec(ps, 1n+j, f, C.ROk{s})) == Laws.restored(C.exec(ps, 1n+j, f, C.ROk{s}), C.ROk{s}) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SIf{d, C.inv(t), C.inv(f), c}, C.chk(vc, C.ifsel(C.truth(C.eval(c, s)), d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))))
    == Laws.restored(C.chk(vc, C.ifsel(C.truth(C.eval(c, s)), d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))), C.ROk{s}) : C.Outcome}:
  match vc:
    case False{}:
      {==}
    case True{}:
      if_case(ps, j, c, d, t, f, s, C.truth(C.eval(c, s)), C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}), eqvc, {==}, iht, ihf)

# Call lemmas for L1
# ------------------

# the call's body run gave r; undoing it with uncall
def call_back(+ps: C.Procs, +j: Nat, +p: Nat, +s: C.Store, +r: C.Outcome,
  +eqp: {C.lt(p, C.plen(ps)) == True{} : Bool},
  +ih: {C.exec(ps, j, C.inv(C.lookup(ps, p)), r) == Laws.restored(r, C.ROk{s}) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SUncall{p}, r) == Laws.restored(r, C.ROk{s}) : C.Outcome}:
  match r:
    case C.ROk{s1}:
      %Equal.sym(Bool, C.lt(p, C.plen(ps)), True{}, eqp) :
        {C.chk(_, C.exec(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s1})) == C.ROk{s} : C.Outcome}
      ih
    case C.RStop{w}:
      {==}

def call_case(+ps: C.Procs, +j: Nat, +p: Nat, +s: C.Store, b: Bool,
  +eqp: {C.lt(p, C.plen(ps)) == b : Bool},
  +ih: {C.exec(ps, j, C.inv(C.lookup(ps, p)), C.exec(ps, j, C.lookup(ps, p), C.ROk{s})) == Laws.restored(C.exec(ps, j, C.lookup(ps, p), C.ROk{s}), C.ROk{s}) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SUncall{p}, C.chk(b, C.exec(ps, j, C.lookup(ps, p), C.ROk{s}))) == Laws.restored(C.chk(b, C.exec(ps, j, C.lookup(ps, p), C.ROk{s})), C.ROk{s}) : C.Outcome}:
  match b:
    case False{}:
      {==}
    case True{}:
      call_back(ps, j, p, s, C.exec(ps, j, C.lookup(ps, p), C.ROk{s}), eqp, ih)

# the uncall's inverse-body run gave r; undoing it with call
def uncall_back(+ps: C.Procs, +j: Nat, +p: Nat, +s: C.Store, +r: C.Outcome,
  +eqp: {C.lt(p, C.plen(ps)) == True{} : Bool},
  +ih: {C.exec(ps, j, C.lookup(ps, p), r) == Laws.restored(r, C.ROk{s}) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SCall{p}, r) == Laws.restored(r, C.ROk{s}) : C.Outcome}:
  match r:
    case C.ROk{s1}:
      %Equal.sym(Bool, C.lt(p, C.plen(ps)), True{}, eqp) :
        {C.chk(_, C.exec(ps, j, C.lookup(ps, p), C.ROk{s1})) == C.ROk{s} : C.Outcome}
      ih
    case C.RStop{w}:
      {==}

def uncall_case(+ps: C.Procs, +j: Nat, +p: Nat, +s: C.Store, b: Bool,
  +eqp: {C.lt(p, C.plen(ps)) == b : Bool},
  +ih: {C.exec(ps, j, C.lookup(ps, p), C.exec(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s})) == Laws.restored(C.exec(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s}), C.ROk{s}) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SCall{p}, C.chk(b, C.exec(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s}))) == Laws.restored(C.chk(b, C.exec(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s})), C.ROk{s}) : C.Outcome}:
  match b:
    case False{}:
      {==}
    case True{}:
      uncall_back(ps, j, p, s, C.exec(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s}), eqp, ih)

# L1 Reversibility
# ----------------

def Laws.reversible(ps, k, c, st):
  match k:
    case 0n:
      match st:
        case C.ROk{s}:
          {==}
        case C.RStop{w}:
          {==}
    case 1n+j:
      match c:
        case C.SSkip{}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}
        case C.SUpd{op, x, e}:
          match st:
            case C.ROk{s}:
              upd_rev(ps, j, op, x, e, s, C.upd_ok(x, e, s), {==})
            case C.RStop{w}:
              {==}
        case C.SSeq{a, b}:
          %Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.inv(b), C.exec(ps, 1n+j, b, C.exec(ps, 1n+j, a, st))),
            Laws.restored(C.exec(ps, 1n+j, b, C.exec(ps, 1n+j, a, st)), C.exec(ps, 1n+j, a, st)),
            Laws.reversible(ps, 1n+j, b, C.exec(ps, 1n+j, a, st))) :
            {C.exec(ps, 1n+j, C.inv(a), _) == Laws.restored(C.exec(ps, 1n+j, b, C.exec(ps, 1n+j, a, st)), st) : C.Outcome}
          %Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.inv(a), Laws.restored(C.exec(ps, 1n+j, b, C.exec(ps, 1n+j, a, st)), C.exec(ps, 1n+j, a, st))),
            Laws.restored(C.exec(ps, 1n+j, b, C.exec(ps, 1n+j, a, st)), C.exec(ps, 1n+j, C.inv(a), C.exec(ps, 1n+j, a, st))),
            push(ps, 1n+j, a, C.exec(ps, 1n+j, b, C.exec(ps, 1n+j, a, st)), C.exec(ps, 1n+j, a, st))) :
            {_ == Laws.restored(C.exec(ps, 1n+j, b, C.exec(ps, 1n+j, a, st)), st) : C.Outcome}
          %Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.inv(a), C.exec(ps, 1n+j, a, st)), Laws.restored(C.exec(ps, 1n+j, a, st), st),
            Laws.reversible(ps, 1n+j, a, st)) :
            {Laws.restored(C.exec(ps, 1n+j, b, C.exec(ps, 1n+j, a, st)), _) == Laws.restored(C.exec(ps, 1n+j, b, C.exec(ps, 1n+j, a, st)), st) : C.Outcome}
          collapse(ps, 1n+j, b, C.exec(ps, 1n+j, a, st), st)
        case C.SIf{c, t, f, d}:
          match st:
            case C.ROk{s}:
              if_entry(ps, j, c, d, t, f, s, C.vars_in(C.len(s), c), {==},
                Laws.reversible(ps, 1n+j, t, C.ROk{s}), Laws.reversible(ps, 1n+j, f, C.ROk{s}))
            case C.RStop{w}:
              {==}
        case C.SCall{p}:
          match st:
            case C.ROk{s}:
              call_case(ps, j, p, s, C.lt(p, C.plen(ps)), {==}, Laws.reversible(ps, j, C.lookup(ps, p), C.ROk{s}))
            case C.RStop{w}:
              {==}
        case C.SUncall{p}:
          match st:
            case C.ROk{s}:
              uncall_case(ps, j, p, s, C.lt(p, C.plen(ps)), {==},
                %inv_inv_lem(C.lookup(ps, p)) :
                  {C.exec(ps, j, _, C.exec(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s})) == Laws.restored(C.exec(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s}), C.ROk{s}) : C.Outcome}
                Laws.reversible(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s}))
            case C.RStop{w}:
              {==}

# Inverse laws (used by L3)
# -------------------------

def Laws.inv_inv(c):
  inv_inv_lem(c)

def Laws.wf_inv(n, np, c, w):
  match c:
    case C.SSkip{}:
      {==}
    case C.SUpd{op, x, e}:
      w
    case C.SSeq{a, b}:
      %Equal.sym(Bool, C.wf(n, np, C.inv(b)), True{}, Laws.wf_inv(n, np, b, and_true_r(C.wf(n, np, a), C.wf(n, np, b), w))) :
        {Bool.and(_, C.wf(n, np, C.inv(a))) == True{} : Bool}
      %Equal.sym(Bool, C.wf(n, np, C.inv(a)), True{}, Laws.wf_inv(n, np, a, and_true_l(C.wf(n, np, a), C.wf(n, np, b), w))) :
        {Bool.and(True{}, _) == True{} : Bool}
      {==}
    case C.SIf{c, t, f, d}:
      %Equal.sym(Bool, C.vars_in(n, d), True{},
        and_true_r(C.vars_in(n, c), C.vars_in(n, d), and_true_l(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, np, t), C.wf(n, np, f)), w))) :
        {Bool.and(Bool.and(_, C.vars_in(n, c)), Bool.and(C.wf(n, np, C.inv(t)), C.wf(n, np, C.inv(f)))) == True{} : Bool}
      %Equal.sym(Bool, C.vars_in(n, c), True{},
        and_true_l(C.vars_in(n, c), C.vars_in(n, d), and_true_l(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, np, t), C.wf(n, np, f)), w))) :
        {Bool.and(Bool.and(True{}, _), Bool.and(C.wf(n, np, C.inv(t)), C.wf(n, np, C.inv(f)))) == True{} : Bool}
      %Equal.sym(Bool, C.wf(n, np, C.inv(t)), True{},
        Laws.wf_inv(n, np, t, and_true_l(C.wf(n, np, t), C.wf(n, np, f), and_true_r(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, np, t), C.wf(n, np, f)), w)))) :
        {Bool.and(Bool.and(True{}, True{}), Bool.and(_, C.wf(n, np, C.inv(f)))) == True{} : Bool}
      %Equal.sym(Bool, C.wf(n, np, C.inv(f)), True{},
        Laws.wf_inv(n, np, f, and_true_r(C.wf(n, np, t), C.wf(n, np, f), and_true_r(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, np, t), C.wf(n, np, f)), w)))) :
        {Bool.and(Bool.and(True{}, True{}), Bool.and(True{}, _)) == True{} : Bool}
      {==}
    case C.SCall{p}:
      w
    case C.SUncall{p}:
      w

# L3 No check stop
# ----------------

# every body of a wf procedure table is wf (a missing one is skip)
def wf_lookup(+n: Nat, +np: Nat, ps: C.Procs, p: Nat, +wp: {C.wf_procs(n, np, ps) == True{} : Bool}) ->
  {C.wf(n, np, C.lookup(ps, p)) == True{} : Bool}:
  match ps:
    case C.PNil{}:
      {==}
    case C.PCon{h, t}:
      match p:
        case 0n:
          and_true_l(C.wf(n, np, h), C.wf_procs(n, np, t), wp)
        case 1n+q:
          wf_lookup(n, np, t, q, and_true_r(C.wf(n, np, h), C.wf_procs(n, np, t), wp))

# a wf update on a store of n variables passes its run-time check
def upd_ok_wf(+n: Nat, +x: Nat, +e: C.Exp, +s: C.Store, +ok: {C.len(s) == n : Nat},
  +w: {Bool.and(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, n), C.vars_in(n, e))) == True{} : Bool}) ->
  {C.upd_ok(x, e, s) == True{} : Bool}:
  %Equal.sym(Nat, C.len(s), n, ok) :
    {Bool.and(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, _), C.vars_in(_, e))) == True{} : Bool}
  w

def nc_upd(+n: Nat, +op: C.Op, +x: Nat, +e: C.Exp, +s: C.Store, +ok: {C.same(C.len(s), n) == True{} : Bool},
  +w: {Bool.and(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, n), C.vars_in(n, e))) == True{} : Bool}) ->
  {Laws.nocheck(n, C.upsel(C.upd_ok(x, e, s), op, s, x, e)) == True{} : Bool}:
  %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, upd_ok_wf(n, x, e, s, same_eq(C.len(s), n, ok), w)) :
    {Laws.nocheck(n, C.upsel(_, op, s, x, e)) == True{} : Bool}
  %Equal.sym(Nat, C.len(C.upd(op, s, x, C.eval(e, s))), C.len(s), len_upd(op, s, x, C.eval(e, s))) :
    {C.same(_, n) == True{} : Bool}
  ok

def nc_keep(-n: Nat, b: Bool, +s1: C.Store, +h: {C.same(C.len(s1), n) == True{} : Bool}) ->
  {Laws.nocheck(n, C.keep(b, s1)) == True{} : Bool}:
  match b:
    case True{}:
      h
    case False{}:
      {==}

def nc_exit(+n: Nat, expect: Bool, +d: C.Exp, +r: C.Outcome, +vd: {C.vars_in(n, d) == True{} : Bool},
  +h: {Laws.nocheck(n, r) == True{} : Bool}) ->
  {Laws.nocheck(n, C.exit(expect, d, r)) == True{} : Bool}:
  match r:
    case C.ROk{s1}:
      %Equal.sym(Nat, C.len(s1), n, same_eq(C.len(s1), n, h)) : {Laws.nocheck(n, C.chk(C.vars_in(_, d), C.keep(C.beq(C.truth(C.eval(d, s1)), expect), s1))) == True{} : Bool}
      %Equal.sym(Bool, C.vars_in(n, d), True{}, vd) :
        {Laws.nocheck(n, C.chk(_, C.keep(C.beq(C.truth(C.eval(d, s1)), expect), s1))) == True{} : Bool}
      nc_keep(n, C.beq(C.truth(C.eval(d, s1)), expect), s1, h)
    case C.RStop{w}:
      h

def nc_ifsel(+n: Nat, bc: Bool, +d: C.Exp, +rt: C.Outcome, +rf: C.Outcome, +vd: {C.vars_in(n, d) == True{} : Bool},
  +ht: {Laws.nocheck(n, rt) == True{} : Bool}, +hf: {Laws.nocheck(n, rf) == True{} : Bool}) ->
  {Laws.nocheck(n, C.ifsel(bc, d, rt, rf)) == True{} : Bool}:
  match bc:
    case True{}:
      nc_exit(n, True{}, d, rt, vd, ht)
    case False{}:
      nc_exit(n, False{}, d, rf, vd, hf)

def nc_if(+n: Nat, +c: C.Exp, +d: C.Exp, +s: C.Store, +rt: C.Outcome, +rf: C.Outcome,
  +ok: {C.same(C.len(s), n) == True{} : Bool},
  +vc: {C.vars_in(n, c) == True{} : Bool}, +vd: {C.vars_in(n, d) == True{} : Bool},
  +ht: {Laws.nocheck(n, rt) == True{} : Bool}, +hf: {Laws.nocheck(n, rf) == True{} : Bool}) ->
  {Laws.nocheck(n, C.chk(C.vars_in(C.len(s), c), C.ifsel(C.truth(C.eval(c, s)), d, rt, rf))) == True{} : Bool}:
  %Equal.sym(Nat, C.len(s), n, same_eq(C.len(s), n, ok)) : {Laws.nocheck(n, C.chk(C.vars_in(_, c), C.ifsel(C.truth(C.eval(c, s)), d, rt, rf))) == True{} : Bool}
  %Equal.sym(Bool, C.vars_in(n, c), True{}, vc) :
    {Laws.nocheck(n, C.chk(_, C.ifsel(C.truth(C.eval(c, s)), d, rt, rf))) == True{} : Bool}
  nc_ifsel(n, C.truth(C.eval(c, s)), d, rt, rf, vd, ht, hf)

def nc_call(+n: Nat, +r: C.Outcome, b: Bool, +eq: {b == True{} : Bool}, +h: {Laws.nocheck(n, r) == True{} : Bool}) ->
  {Laws.nocheck(n, C.chk(b, r)) == True{} : Bool}:
  match b:
    case True{}:
      h
    case False{}:
      %eq : BD(_, {Laws.nocheck(n, C.chk(False{}, r)) == True{} : Bool}, Unit)
      Unit{}

def Laws.no_check_stop(n, ps, k, c, st, w, wp, ok):
  match k:
    case 0n:
      match st:
        case C.ROk{s}:
          {==}
        case C.RStop{why}:
          ok
    case 1n+j:
      match c:
        case C.SSkip{}:
          ok
        case C.SUpd{op, x, e}:
          match st:
            case C.ROk{s}:
              nc_upd(n, op, x, e, s, ok, w)
            case C.RStop{why}:
              ok
        case C.SSeq{a, b}:
          Laws.no_check_stop(n, ps, 1n+j, b, C.exec(ps, 1n+j, a, st), and_true_r(C.wf(n, C.plen(ps), a), C.wf(n, C.plen(ps), b), w), wp,
            Laws.no_check_stop(n, ps, 1n+j, a, st, and_true_l(C.wf(n, C.plen(ps), a), C.wf(n, C.plen(ps), b), w), wp, ok))
        case C.SIf{c, t, f, d}:
          match st:
            case C.ROk{s}:
              nc_if(n, c, d, s, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}), ok,
                and_true_l(C.vars_in(n, c), C.vars_in(n, d), and_true_l(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, C.plen(ps), t), C.wf(n, C.plen(ps), f)), w)),
                and_true_r(C.vars_in(n, c), C.vars_in(n, d), and_true_l(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, C.plen(ps), t), C.wf(n, C.plen(ps), f)), w)),
                Laws.no_check_stop(n, ps, 1n+j, t, C.ROk{s},
                  and_true_l(C.wf(n, C.plen(ps), t), C.wf(n, C.plen(ps), f), and_true_r(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, C.plen(ps), t), C.wf(n, C.plen(ps), f)), w)), wp, ok),
                Laws.no_check_stop(n, ps, 1n+j, f, C.ROk{s},
                  and_true_r(C.wf(n, C.plen(ps), t), C.wf(n, C.plen(ps), f), and_true_r(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, C.plen(ps), t), C.wf(n, C.plen(ps), f)), w)), wp, ok))
            case C.RStop{why}:
              ok
        case C.SCall{p}:
          match st:
            case C.ROk{s}:
              nc_call(n, C.exec(ps, j, C.lookup(ps, p), C.ROk{s}), C.lt(p, C.plen(ps)), w,
                Laws.no_check_stop(n, ps, j, C.lookup(ps, p), C.ROk{s}, wf_lookup(n, C.plen(ps), ps, p, wp), wp, ok))
            case C.RStop{why}:
              ok
        case C.SUncall{p}:
          match st:
            case C.ROk{s}:
              nc_call(n, C.exec(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s}), C.lt(p, C.plen(ps)), w,
                Laws.no_check_stop(n, ps, j, C.inv(C.lookup(ps, p)), C.ROk{s},
                  Laws.wf_inv(n, C.plen(ps), C.lookup(ps, p), wf_lookup(n, C.plen(ps), ps, p, wp)), wp, ok))
            case C.RStop{why}:
              ok

# L3 Progress
# -----------

def progress_upd(+n: Nat, +op: C.Op, +x: Nat, +e: C.Exp, +s: C.Store, +ok: {C.len(s) == n : Nat},
  +w: {Bool.and(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, n), C.vars_in(n, e))) == True{} : Bool}) ->
  Laws.LenOk(n, C.upsel(C.upd_ok(x, e, s), op, s, x, e)):
  %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, upd_ok_wf(n, x, e, s, ok, w)) :
    Laws.LenOk(n, C.upsel(_, op, s, x, e))
  Equal.trans(Nat, C.len(C.upd(op, s, x, C.eval(e, s))), C.len(s), n, len_upd(op, s, x, C.eval(e, s)), ok)

def Laws.progress(n, np, ps, j, c, st, w, sl, ok):
  match c:
    case C.SSkip{}:
      ok
    case C.SUpd{op, x, e}:
      match st:
        case C.ROk{s}:
          progress_upd(n, op, x, e, s, ok, w)
        case C.RStop{why}:
          match ok:
    case C.SSeq{a, b}:
      (sa, sb) = sl
      Laws.progress(n, np, ps, j, b, C.exec(ps, 1n+j, a, st), and_true_r(C.wf(n, np, a), C.wf(n, np, b), w), sb,
        Laws.progress(n, np, ps, j, a, st, and_true_l(C.wf(n, np, a), C.wf(n, np, b), w), sa, ok))
    case C.SIf{c, t, f, d}:
      match sl:
    case C.SCall{p}:
      match sl:
    case C.SUncall{p}:
      match sl:

# Fuel monotonicity
# -----------------

# if b did not run out of fuel from r, then r was not out of fuel
def fuel_prefix(+ps: C.Procs, +k: Nat, +b: C.Stmt, +r: C.Outcome, +h: {Laws.out_of_fuel(C.exec(ps, k, b, r)) == False{} : Bool}) ->
  {Laws.out_of_fuel(r) == False{} : Bool}:
  match r:
    case C.ROk{s}:
      {==}
    case C.RStop{w}:
      match w:
        case C.SCheck{}:
          {==}
        case C.SAssert{}:
          {==}
        case C.SFuel{}:
          %stop_stays(ps, k, b, C.SFuel{}) : {Laws.out_of_fuel(_) == False{} : Bool}
          h

def exit_fuel(expect: Bool, +d: C.Exp, +r: C.Outcome, +h: {Laws.out_of_fuel(C.exit(expect, d, r)) == False{} : Bool}) ->
  {Laws.out_of_fuel(r) == False{} : Bool}:
  match r:
    case C.ROk{s1}:
      {==}
    case C.RStop{w}:
      h

# vc and bc are the entry check and condition; r1, r2 the branches at the
# lower fuel and q1, q2 at the higher
def if_mono(vc: Bool, bc: Bool, +d: C.Exp, +q1: C.Outcome, +q2: C.Outcome, +r1: C.Outcome, +r2: C.Outcome,
  +nf: {Laws.out_of_fuel(C.chk(vc, C.ifsel(bc, d, r1, r2))) == False{} : Bool},
  iht: @h:{Laws.out_of_fuel(r1) == False{} : Bool} -> {q1 == r1 : C.Outcome},
  ihf: @h:{Laws.out_of_fuel(r2) == False{} : Bool} -> {q2 == r2 : C.Outcome}) ->
  {C.chk(vc, C.ifsel(bc, d, q1, q2)) == C.chk(vc, C.ifsel(bc, d, r1, r2)) : C.Outcome}:
  match vc:
    case False{}:
      {==}
    case True{}:
      match bc:
        case True{}:
          %Equal.sym(C.Outcome, q1, r1, iht(exit_fuel(True{}, d, r1, nf))) : {C.exit(True{}, d, _) == C.exit(True{}, d, r1) : C.Outcome}
          {==}
        case False{}:
          %Equal.sym(C.Outcome, q2, r2, ihf(exit_fuel(False{}, d, r2, nf))) : {C.exit(False{}, d, _) == C.exit(False{}, d, r2) : C.Outcome}
          {==}

def call_mono(b: Bool, +q: C.Outcome, +r: C.Outcome,
  +nf: {Laws.out_of_fuel(C.chk(b, r)) == False{} : Bool},
  ih: @h:{Laws.out_of_fuel(r) == False{} : Bool} -> {q == r : C.Outcome}) ->
  {C.chk(b, q) == C.chk(b, r) : C.Outcome}:
  match b:
    case False{}:
      {==}
    case True{}:
      ih(nf)

def Laws.fuel_mono(ps, k, c, st, nf):
  match k:
    case 0n:
      match st:
        case C.ROk{s}:
          %nf : BD(_, Unit, {C.exec(ps, 1n, c, C.ROk{s}) == C.exec(ps, 0n, c, C.ROk{s}) : C.Outcome})
          Unit{}
        case C.RStop{w}:
          stop_stays(ps, 1n, c, w)
    case 1n+j:
      match c:
        case C.SSkip{}:
          {==}
        case C.SUpd{op, x, e}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}
        case C.SSeq{a, b}:
          %Equal.sym(C.Outcome, C.exec(ps, 2n+j, a, st), C.exec(ps, 1n+j, a, st), Laws.fuel_mono(ps, 1n+j, a, st, fuel_prefix(ps, 1n+j, b, C.exec(ps, 1n+j, a, st), nf))) :
            {C.exec(ps, 2n+j, b, _) == C.exec(ps, 1n+j, b, C.exec(ps, 1n+j, a, st)) : C.Outcome}
          Laws.fuel_mono(ps, 1n+j, b, C.exec(ps, 1n+j, a, st), nf)
        case C.SIf{c, t, f, d}:
          match st:
            case C.ROk{s}:
              if_mono(C.vars_in(C.len(s), c), C.truth(C.eval(c, s)), d,
                C.exec(ps, 2n+j, t, C.ROk{s}), C.exec(ps, 2n+j, f, C.ROk{s}),
                C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}), nf,
                h => Laws.fuel_mono(ps, 1n+j, t, C.ROk{s}, h), h => Laws.fuel_mono(ps, 1n+j, f, C.ROk{s}, h))
            case C.RStop{w}:
              {==}
        case C.SCall{p}:
          match st:
            case C.ROk{s}:
              call_mono(C.lt(p, C.plen(ps)), C.exec(ps, 1n+j, C.lookup(ps, p), C.ROk{s}), C.exec(ps, j, C.lookup(ps, p), C.ROk{s}), nf,
                h => Laws.fuel_mono(ps, j, C.lookup(ps, p), C.ROk{s}, h))
            case C.RStop{w}:
              {==}
        case C.SUncall{p}:
          match st:
            case C.ROk{s}:
              call_mono(C.lt(p, C.plen(ps)), C.exec(ps, 1n+j, C.inv(C.lookup(ps, p)), C.ROk{s}), C.exec(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s}), nf,
                h => Laws.fuel_mono(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s}, h))
            case C.RStop{w}:
              {==}

# Step and pin laws
# -----------------

def Laws.stop_kept(ps, k, c, w):
  stop_stays(ps, k, c, w)

def Laws.fuel_out(ps, c, s):
  {==}

def Laws.skip_step(ps, j, st):
  {==}

def Laws.upd_step(ps, j, op, x, e, s, h):
  %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, h) :
    {C.upsel(_, op, s, x, e) == C.ROk{C.upd(op, s, x, C.eval(e, s))} : C.Outcome}
  {==}

def Laws.upd_trap(ps, j, op, x, e, s, h):
  %Equal.sym(Bool, C.upd_ok(x, e, s), False{}, h) :
    {C.upsel(_, op, s, x, e) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

def Laws.upd_ok_alias(x, s):
  %Equal.sym(Bool, C.same(x, x), True{}, same_refl(x)) :
    {Bool.and(Bool.not(_), Bool.and(C.lt(x, C.len(s)), C.lt(x, C.len(s)))) == False{} : Bool}
  {==}

def Laws.upd_ok_lit(x, v, s):
  and_true_id(C.lt(x, C.len(s)))

def Laws.seq_step(ps, j, a, b, st):
  {==}

def Laws.if_step_true(ps, j, c, t, f, d, s, s1, vc, hc, ht, vd, hd):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.ifsel(C.truth(C.eval(c, s)), d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), True{}, hc) :
    {C.chk(True{}, C.ifsel(_, d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.ROk{s1} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, t, C.ROk{s}), C.ROk{s1}, ht) :
    {C.exit(True{}, d, _) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(s1), d), True{}, vd) :
    {C.chk(_, C.keep(C.beq(C.truth(C.eval(d, s1)), True{}), s1)) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(d, s1)), True{}, hd) :
    {C.chk(True{}, C.keep(C.beq(_, True{}), s1)) == C.ROk{s1} : C.Outcome}
  {==}

def Laws.if_step_false(ps, j, c, t, f, d, s, s1, vc, hc, hf, vd, hd):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.ifsel(C.truth(C.eval(c, s)), d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), False{}, hc) :
    {C.chk(True{}, C.ifsel(_, d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.ROk{s1} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, f, C.ROk{s}), C.ROk{s1}, hf) :
    {C.exit(False{}, d, _) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(s1), d), True{}, vd) :
    {C.chk(_, C.keep(C.beq(C.truth(C.eval(d, s1)), False{}), s1)) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(d, s1)), False{}, hd) :
    {C.chk(True{}, C.keep(C.beq(_, False{}), s1)) == C.ROk{s1} : C.Outcome}
  {==}

def Laws.if_assert_fail_true(ps, j, c, t, f, d, s, s1, vc, hc, ht, vd, hd):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.ifsel(C.truth(C.eval(c, s)), d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), True{}, hc) :
    {C.chk(True{}, C.ifsel(_, d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, t, C.ROk{s}), C.ROk{s1}, ht) :
    {C.exit(True{}, d, _) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(s1), d), True{}, vd) :
    {C.chk(_, C.keep(C.beq(C.truth(C.eval(d, s1)), True{}), s1)) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(d, s1)), False{}, hd) :
    {C.chk(True{}, C.keep(C.beq(_, True{}), s1)) == C.RStop{C.SAssert{}} : C.Outcome}
  {==}

def Laws.if_stop_true(ps, j, c, t, f, d, s, w, vc, hc, ht):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.ifsel(C.truth(C.eval(c, s)), d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.RStop{w} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), True{}, hc) :
    {C.chk(True{}, C.ifsel(_, d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.RStop{w} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, t, C.ROk{s}), C.RStop{w}, ht) :
    {C.exit(True{}, d, _) == C.RStop{w} : C.Outcome}
  {==}

def Laws.if_assert_fail_false(ps, j, c, t, f, d, s, s1, vc, hc, hf, vd, hd):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.ifsel(C.truth(C.eval(c, s)), d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), False{}, hc) :
    {C.chk(True{}, C.ifsel(_, d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, f, C.ROk{s}), C.ROk{s1}, hf) :
    {C.exit(False{}, d, _) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(s1), d), True{}, vd) :
    {C.chk(_, C.keep(C.beq(C.truth(C.eval(d, s1)), False{}), s1)) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(d, s1)), True{}, hd) :
    {C.chk(True{}, C.keep(C.beq(_, False{}), s1)) == C.RStop{C.SAssert{}} : C.Outcome}
  {==}

def Laws.if_stop_false(ps, j, c, t, f, d, s, w, vc, hc, hf):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.ifsel(C.truth(C.eval(c, s)), d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.RStop{w} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), False{}, hc) :
    {C.chk(True{}, C.ifsel(_, d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.RStop{w} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, f, C.ROk{s}), C.RStop{w}, hf) :
    {C.exit(False{}, d, _) == C.RStop{w} : C.Outcome}
  {==}

def Laws.if_check(ps, j, c, t, f, d, s, vc):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), False{}, vc) :
    {C.chk(_, C.ifsel(C.truth(C.eval(c, s)), d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

def Laws.if_exit_check_true(ps, j, c, t, f, d, s, s1, vc, hc, ht, vd):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.ifsel(C.truth(C.eval(c, s)), d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.RStop{C.SCheck{}} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), True{}, hc) :
    {C.chk(True{}, C.ifsel(_, d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.RStop{C.SCheck{}} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, t, C.ROk{s}), C.ROk{s1}, ht) :
    {C.exit(True{}, d, _) == C.RStop{C.SCheck{}} : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(s1), d), False{}, vd) :
    {C.chk(_, C.keep(C.beq(C.truth(C.eval(d, s1)), True{}), s1)) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

def Laws.if_exit_check_false(ps, j, c, t, f, d, s, s1, vc, hc, hf, vd):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.ifsel(C.truth(C.eval(c, s)), d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.RStop{C.SCheck{}} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), False{}, hc) :
    {C.chk(True{}, C.ifsel(_, d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}))) == C.RStop{C.SCheck{}} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, f, C.ROk{s}), C.ROk{s1}, hf) :
    {C.exit(False{}, d, _) == C.RStop{C.SCheck{}} : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(s1), d), False{}, vd) :
    {C.chk(_, C.keep(C.beq(C.truth(C.eval(d, s1)), False{}), s1)) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

def Laws.uncall_missing(ps, j, p, s, h):
  %Equal.sym(Bool, C.lt(p, C.plen(ps)), False{}, h) :
    {C.chk(_, C.exec(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s})) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

# Definition laws
# ---------------

def Laws.lit_def(w):
  {==}

def Laws.swap_def(x, y):
  {==}

def Laws.example_def():
  ({==}, {==}, {==})

def Laws.truth_def(w, b, p, t):
  ({==}, {==}, {==})

def Laws.b2w_def():
  ({==}, {==})

def Laws.lt_def(p, q):
  ({==}, {==}, {==}, {==})

def Laws.same_def(p, q):
  ({==}, {==}, {==}, {==})

def Laws.get_def(h, t, p, x):
  ({==}, {==}, {==})

def Laws.len_def(h, t):
  ({==}, {==})

def Laws.apply_def(h, k):
  ({==}, {==}, {==})

def Laws.op_inv_def():
  ({==}, {==}, {==})

def Laws.upd_def(op, h, t, p, x, k):
  ({==}, {==}, {==})

def Laws.eval_def(v, x, a, b, s):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Laws.occurs_def(x, v, y, a, b):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Laws.vars_in_def(n, v, y, a, b):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Laws.upd_ok_def(x, e, s):
  {==}

def Laws.plen_def(h, t):
  ({==}, {==})

def Laws.lookup_def(h, t, p, q):
  ({==}, {==}, {==})

def Laws.wf_def(n, np, op, x, p, e, c, d, a, b):
  ({==}, {==}, {==}, {==}, {==}, {==})

def Laws.wf_procs_def(n, np, h, t):
  ({==}, {==})

def Laws.inv_def(op, x, p, e, c, d, a, b):
  ({==}, {==}, {==}, {==}, {==}, {==})

def Laws.call_step(ps, j, p, s, h):
  %Equal.sym(Bool, C.lt(p, C.plen(ps)), True{}, h) :
    {C.chk(_, C.exec(ps, j, C.lookup(ps, p), C.ROk{s})) == C.exec(ps, j, C.lookup(ps, p), C.ROk{s}) : C.Outcome}
  {==}

def Laws.call_missing(ps, j, p, s, h):
  %Equal.sym(Bool, C.lt(p, C.plen(ps)), False{}, h) :
    {C.chk(_, C.exec(ps, j, C.lookup(ps, p), C.ROk{s})) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

def Laws.uncall_step(ps, j, p, s, h):
  %Equal.sym(Bool, C.lt(p, C.plen(ps)), True{}, h) :
    {C.chk(_, C.exec(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s})) == C.exec(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s}) : C.Outcome}
  {==}

def Laws.example_wf():
  {==}

def Laws.example_runs():
  {==}

# Store laws
# ----------

def Laws.upd_effect(op, s, x, k, b):
  match s:
    case C.StNil{}:
      match x:
        case 0n:
          %b : BD(_, {C.get(C.upd(op, C.StNil{}, 0n, k), 0n) == C.apply(op, C.get(C.StNil{}, 0n), k) : Word(32n)}, Unit)
          Unit{}
        case 1n+p:
          %b : BD(_, {C.get(C.upd(op, C.StNil{}, 1n+p, k), 1n+p) == C.apply(op, C.get(C.StNil{}, 1n+p), k) : Word(32n)}, Unit)
          Unit{}
    case C.StCon{h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Laws.upd_effect(op, t, p, k, b)

def Laws.upd_frame(op, s, x, y, k, ne):
  get_upd_other(op, s, x, y, k, ne)

# Length
# ------

def chk_len(b: Bool, +r: C.Outcome, +l: Nat, +h: {Laws.olen(r, l) == l : Nat}) -> {Laws.olen(C.chk(b, r), l) == l : Nat}:
  match b:
    case True{}:
      h
    case False{}:
      {==}

def keep_len(ok: Bool, -s1: C.Store, -l: Nat, +h: {C.len(s1) == l : Nat}) -> {Laws.olen(C.keep(ok, s1), l) == l : Nat}:
  match ok:
    case True{}:
      h
    case False{}:
      {==}

def exit_len(+expect: Bool, +d: C.Exp, +r: C.Outcome, +l: Nat, +h: {Laws.olen(r, l) == l : Nat}) ->
  {Laws.olen(C.exit(expect, d, r), l) == l : Nat}:
  match r:
    case C.ROk{s1}:
      chk_len(C.vars_in(C.len(s1), d), C.keep(C.beq(C.truth(C.eval(d, s1)), expect), s1), l,
        keep_len(C.beq(C.truth(C.eval(d, s1)), expect), s1, l, h))
    case C.RStop{w}:
      {==}

def if_len(bc: Bool, +d: C.Exp, +rt: C.Outcome, +rf: C.Outcome, +l: Nat,
  +ht: {Laws.olen(rt, l) == l : Nat}, +hf: {Laws.olen(rf, l) == l : Nat}) ->
  {Laws.olen(C.ifsel(bc, d, rt, rf), l) == l : Nat}:
  match bc:
    case True{}:
      exit_len(True{}, d, rt, l, ht)
    case False{}:
      exit_len(False{}, d, rf, l, hf)

def upsel_len(b: Bool, +op: C.Op, +s: C.Store, +x: Nat, +e: C.Exp) ->
  {Laws.olen(C.upsel(b, op, s, x, e), C.len(s)) == C.len(s) : Nat}:
  match b:
    case True{}:
      len_upd(op, s, x, C.eval(e, s))
    case False{}:
      {==}

def seq_len(+ps: C.Procs, +k: Nat, +b: C.Stmt, r: C.Outcome, +l: Nat,
  +hb: {Laws.olen(C.exec(ps, k, b, r), Laws.olen(r, 0n)) == Laws.olen(r, 0n) : Nat},
  +ha: {Laws.olen(r, l) == l : Nat}) ->
  {Laws.olen(C.exec(ps, k, b, r), l) == l : Nat}:
  match r:
    case C.ROk{m}:
      %ha : {Laws.olen(C.exec(ps, k, b, C.ROk{m}), _) == _ : Nat}
      hb
    case C.RStop{w}:
      %Equal.sym(C.Outcome, C.exec(ps, k, b, C.RStop{w}), C.RStop{w}, stop_stays(ps, k, b, w)) :
        {Laws.olen(_, l) == l : Nat}
      {==}

def Laws.length_kept(ps, k, c, st):
  match k:
    case 0n:
      match st:
        case C.ROk{s}:
          {==}
        case C.RStop{w}:
          {==}
    case 1n+j:
      match c:
        case C.SSkip{}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}
        case C.SUpd{op, x, e}:
          match st:
            case C.ROk{s}:
              upsel_len(C.upd_ok(x, e, s), op, s, x, e)
            case C.RStop{w}:
              {==}
        case C.SSeq{a, b}:
          seq_len(ps, 1n+j, b, C.exec(ps, 1n+j, a, st), Laws.olen(st, 0n),
            Laws.length_kept(ps, 1n+j, b, C.exec(ps, 1n+j, a, st)), Laws.length_kept(ps, 1n+j, a, st))
        case C.SIf{c, t, f, d}:
          match st:
            case C.ROk{s}:
              chk_len(C.vars_in(C.len(s), c), C.ifsel(C.truth(C.eval(c, s)), d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s})), C.len(s),
                if_len(C.truth(C.eval(c, s)), d, C.exec(ps, 1n+j, t, C.ROk{s}), C.exec(ps, 1n+j, f, C.ROk{s}), C.len(s),
                  Laws.length_kept(ps, 1n+j, t, C.ROk{s}), Laws.length_kept(ps, 1n+j, f, C.ROk{s})))
            case C.RStop{w}:
              {==}
        case C.SCall{p}:
          match st:
            case C.ROk{s}:
              chk_len(C.lt(p, C.plen(ps)), C.exec(ps, j, C.lookup(ps, p), C.ROk{s}), C.len(s), Laws.length_kept(ps, j, C.lookup(ps, p), C.ROk{s}))
            case C.RStop{w}:
              {==}
        case C.SUncall{p}:
          match st:
            case C.ROk{s}:
              chk_len(C.lt(p, C.plen(ps)), C.exec(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s}), C.len(s), Laws.length_kept(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s}))
            case C.RStop{w}:
              {==}

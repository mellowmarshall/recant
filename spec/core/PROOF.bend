# Recant core v0a: proofs of the laws in LAWS.bend.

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

# Store lemmas
# ------------

# applying op and then op_inv with the same word restores the word
def apply_cancel(op: C.Op, h: Word(32n), +k: Word(32n)) ->
  {C.apply(C.op_inv(op), C.apply(op, h, k), k) == h : Word(32n)}:
  match op:
    case C.OAdd{}:
      add_sub_go(32n, h, k, False{})
    case C.OSub{}:
      sub_add_go(32n, h, k, True{})
    case C.OXor{}:
      xor_cancel(32n, h, k)

# updating x with op and then with op_inv and the same word restores the store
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

# updating x does not change any other variable
def get_upd_other(+op: C.Op, s: C.Store, x: Nat, y: Nat, +k: Word(32n), ne: {C.same(x, y) == False{} : Bool}) ->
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

# updating x does not change an expression in which x does not occur
def eval_upd(+op: C.Op, e: C.Exp, +s: C.Store, +x: Nat, +k: Word(32n), no: C.NotIn(x, e)) ->
  {C.eval(e, C.upd(op, s, x, k)) == C.eval(e, s) : Word(32n)}:
  match e:
    case C.ELit{v}:
      {==}
    case C.EVar{y}:
      get_upd_other(op, s, x, y, k, no)
    case C.EAdd{a, b}:
      (na, nb) = no
      %eval_upd(op, b, s, x, k, nb) :
        {Word.add(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.add(32n, C.eval(a, s), _) : Word(32n)}
      %eval_upd(op, a, s, x, k, na) :
        {Word.add(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.add(32n, _, C.eval(b, C.upd(op, s, x, k))) : Word(32n)}
      {==}
    case C.ESub{a, b}:
      (na, nb) = no
      %eval_upd(op, b, s, x, k, nb) :
        {Word.sub(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.sub(32n, C.eval(a, s), _) : Word(32n)}
      %eval_upd(op, a, s, x, k, na) :
        {Word.sub(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.sub(32n, _, C.eval(b, C.upd(op, s, x, k))) : Word(32n)}
      {==}
    case C.EXor{a, b}:
      (na, nb) = no
      %eval_upd(op, b, s, x, k, nb) :
        {Word.xor(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.xor(32n, C.eval(a, s), _) : Word(32n)}
      %eval_upd(op, a, s, x, k, na) :
        {Word.xor(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.xor(32n, _, C.eval(b, C.upd(op, s, x, k))) : Word(32n)}
      {==}
    case C.EAnd{a, b}:
      (na, nb) = no
      %eval_upd(op, b, s, x, k, nb) :
        {Word.and(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.and(32n, C.eval(a, s), _) : Word(32n)}
      %eval_upd(op, a, s, x, k, na) :
        {Word.and(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.and(32n, _, C.eval(b, C.upd(op, s, x, k))) : Word(32n)}
      {==}
    case C.EOr{a, b}:
      (na, nb) = no
      %eval_upd(op, b, s, x, k, nb) :
        {Word.or(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.or(32n, C.eval(a, s), _) : Word(32n)}
      %eval_upd(op, a, s, x, k, na) :
        {Word.or(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.or(32n, _, C.eval(b, C.upd(op, s, x, k))) : Word(32n)}
      {==}
    case C.ENot{a}:
      %eval_upd(op, a, s, x, k, no) :
        {C.b2w(Bool.not(C.truth(C.eval(a, C.upd(op, s, x, k))))) == C.b2w(Bool.not(C.truth(_))) : Word(32n)}
      {==}
    case C.EEq{a, b}:
      (na, nb) = no
      %eval_upd(op, b, s, x, k, nb) :
        {C.b2w(Cmp.is_eq(Word.cmp(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))))) == C.b2w(Cmp.is_eq(Word.cmp(32n, C.eval(a, s), _))) : Word(32n)}
      %eval_upd(op, a, s, x, k, na) :
        {C.b2w(Cmp.is_eq(Word.cmp(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))))) == C.b2w(Cmp.is_eq(Word.cmp(32n, _, C.eval(b, C.upd(op, s, x, k))))) : Word(32n)}
      {==}
    case C.ELt{a, b}:
      (na, nb) = no
      %eval_upd(op, b, s, x, k, nb) :
        {C.b2w(Cmp.is_lt(Word.cmp(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))))) == C.b2w(Cmp.is_lt(Word.cmp(32n, C.eval(a, s), _))) : Word(32n)}
      %eval_upd(op, a, s, x, k, na) :
        {C.b2w(Cmp.is_lt(Word.cmp(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))))) == C.b2w(Cmp.is_lt(Word.cmp(32n, _, C.eval(b, C.upd(op, s, x, k))))) : Word(32n)}
      {==}

# Trap lemmas
# -----------

# a trapped state stays trapped
def trap_stays(c: C.Stmt) -> {C.exec(c, C.RTrap{}) == C.RTrap{} : C.Outcome}:
  match c:
    case C.SSkip{}:
      {==}
    case C.SUpd{op, x, e}:
      {==}
    case C.SSeq{a, b}:
      %Equal.sym(C.Outcome, C.exec(a, C.RTrap{}), C.RTrap{}, trap_stays(a)) :
        {C.exec(b, _) == C.RTrap{} : C.Outcome}
      trap_stays(b)
    case C.SIf{c, t, f, d}:
      {==}

# an inverse run commutes with the success check of a later statement
def push(+a: C.Stmt, r: C.Outcome, +x: C.Outcome) ->
  {C.exec(C.inv(a), C.restored(r, x)) == C.restored(r, C.exec(C.inv(a), x)) : C.Outcome}:
  match r:
    case C.ROk{m}:
      {==}
    case C.RTrap{}:
      trap_stays(C.inv(a))

# if a sequence succeeded, its first part succeeded
def collapse(+b: C.Stmt, x: C.Outcome, +st: C.Outcome) ->
  {C.restored(C.exec(b, x), C.restored(x, st)) == C.restored(C.exec(b, x), st) : C.Outcome}:
  match x:
    case C.ROk{m}:
      {==}
    case C.RTrap{}:
      %Equal.sym(C.Outcome, C.exec(b, C.RTrap{}), C.RTrap{}, trap_stays(b)) :
        {C.restored(_, C.RTrap{}) == C.restored(_, st) : C.Outcome}
      {==}

# Conditional lemmas
# ------------------

# then-branch succeeded with state s1; bd is the exit assertion's value on s1
def if_true_ok(+c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, +s1: C.Store, bd: Bool,
  eqc: {C.truth(C.eval(c, s)) == True{} : Bool},
  eqd: {C.truth(C.eval(d, s1)) == bd : Bool},
  ih: {C.exec(C.inv(t), C.ROk{s1}) == C.ROk{s} : C.Outcome}) ->
  {C.exec(C.SIf{d, C.inv(t), C.inv(f), c}, C.keep(C.beq(bd, True{}), s1)) == C.restored(C.keep(C.beq(bd, True{}), s1), C.ROk{s}) : C.Outcome}:
  match bd:
    case True{}:
      %Equal.sym(Bool, C.truth(C.eval(d, s1)), True{}, eqd) :
        {C.ifsel(_, c, C.exec(C.inv(t), C.ROk{s1}), C.exec(C.inv(f), C.ROk{s1})) == C.ROk{s} : C.Outcome}
      %Equal.sym(C.Outcome, C.exec(C.inv(t), C.ROk{s1}), C.ROk{s}, ih) :
        {C.exit(True{}, c, _) == C.ROk{s} : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(c, s)), True{}, eqc) :
        {C.keep(C.beq(_, True{}), s) == C.ROk{s} : C.Outcome}
      {==}
    case False{}:
      {==}

# else-branch succeeded with state s1; bd is the exit assertion's value on s1
def if_false_ok(+c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, +s1: C.Store, bd: Bool,
  eqc: {C.truth(C.eval(c, s)) == False{} : Bool},
  eqd: {C.truth(C.eval(d, s1)) == bd : Bool},
  ih: {C.exec(C.inv(f), C.ROk{s1}) == C.ROk{s} : C.Outcome}) ->
  {C.exec(C.SIf{d, C.inv(t), C.inv(f), c}, C.keep(C.beq(bd, False{}), s1)) == C.restored(C.keep(C.beq(bd, False{}), s1), C.ROk{s}) : C.Outcome}:
  match bd:
    case False{}:
      %Equal.sym(Bool, C.truth(C.eval(d, s1)), False{}, eqd) :
        {C.ifsel(_, c, C.exec(C.inv(t), C.ROk{s1}), C.exec(C.inv(f), C.ROk{s1})) == C.ROk{s} : C.Outcome}
      %Equal.sym(C.Outcome, C.exec(C.inv(f), C.ROk{s1}), C.ROk{s}, ih) :
        {C.exit(False{}, c, _) == C.ROk{s} : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(c, s)), False{}, eqc) :
        {C.keep(C.beq(_, False{}), s) == C.ROk{s} : C.Outcome}
      {==}
    case True{}:
      {==}

def if_branch_true(+c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, +r1: C.Outcome,
  eqc: {C.truth(C.eval(c, s)) == True{} : Bool},
  ih: {C.exec(C.inv(t), r1) == C.restored(r1, C.ROk{s}) : C.Outcome}) ->
  {C.exec(C.SIf{d, C.inv(t), C.inv(f), c}, C.exit(True{}, d, r1)) == C.restored(C.exit(True{}, d, r1), C.ROk{s}) : C.Outcome}:
  match r1:
    case C.ROk{s1}:
      if_true_ok(c, d, t, f, s, s1, C.truth(C.eval(d, s1)), eqc, {==}, ih)
    case C.RTrap{}:
      {==}

def if_branch_false(+c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, +r2: C.Outcome,
  eqc: {C.truth(C.eval(c, s)) == False{} : Bool},
  ih: {C.exec(C.inv(f), r2) == C.restored(r2, C.ROk{s}) : C.Outcome}) ->
  {C.exec(C.SIf{d, C.inv(t), C.inv(f), c}, C.exit(False{}, d, r2)) == C.restored(C.exit(False{}, d, r2), C.ROk{s}) : C.Outcome}:
  match r2:
    case C.ROk{s1}:
      if_false_ok(c, d, t, f, s, s1, C.truth(C.eval(d, s1)), eqc, {==}, ih)
    case C.RTrap{}:
      {==}

# bc is the entry condition's value; r1 and r2 are the two branch results
def if_case(+c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, bc: Bool, r1: C.Outcome, r2: C.Outcome,
  eqc: {C.truth(C.eval(c, s)) == bc : Bool},
  iht: {C.exec(C.inv(t), r1) == C.restored(r1, C.ROk{s}) : C.Outcome},
  ihf: {C.exec(C.inv(f), r2) == C.restored(r2, C.ROk{s}) : C.Outcome}) ->
  {C.exec(C.SIf{d, C.inv(t), C.inv(f), c}, C.ifsel(bc, d, r1, r2)) == C.restored(C.ifsel(bc, d, r1, r2), C.ROk{s}) : C.Outcome}:
  match bc:
    case True{}:
      if_branch_true(c, d, t, f, s, r1, eqc, iht)
    case False{}:
      if_branch_false(c, d, t, f, s, r2, eqc, ihf)

# L1 Reversibility
# ----------------

def Laws.reversible(n, c, st, w):
  match c:
    case C.SSkip{}:
      match st:
        case C.ROk{s}:
          {==}
        case C.RTrap{}:
          {==}
    case C.SUpd{op, x, e}:
      match st:
        case C.ROk{s}:
          (no, bnd) = w
          %Equal.sym(Word(32n), C.eval(e, C.upd(op, s, x, C.eval(e, s))), C.eval(e, s),
            eval_upd(op, e, s, x, C.eval(e, s), no)) :
            {C.ROk{C.upd(C.op_inv(op), C.upd(op, s, x, C.eval(e, s)), x, _)} == C.ROk{s} : C.Outcome}
          Equal.cong(C.Store, C.Outcome, r => C.ROk{r},
            C.upd(C.op_inv(op), C.upd(op, s, x, C.eval(e, s)), x, C.eval(e, s)), s,
            upd_cancel(op, s, x, C.eval(e, s)))
        case C.RTrap{}:
          {==}
    case C.SSeq{a, b}:
      (wa, wb) = w
      %Equal.sym(C.Outcome, C.exec(C.inv(b), C.exec(b, C.exec(a, st))), C.restored(C.exec(b, C.exec(a, st)), C.exec(a, st)),
        Laws.reversible(n, b, C.exec(a, st), wb)) :
        {C.exec(C.inv(a), _) == C.restored(C.exec(b, C.exec(a, st)), st) : C.Outcome}
      %Equal.sym(C.Outcome, C.exec(C.inv(a), C.restored(C.exec(b, C.exec(a, st)), C.exec(a, st))),
        C.restored(C.exec(b, C.exec(a, st)), C.exec(C.inv(a), C.exec(a, st))),
        push(a, C.exec(b, C.exec(a, st)), C.exec(a, st))) :
        {_ == C.restored(C.exec(b, C.exec(a, st)), st) : C.Outcome}
      %Equal.sym(C.Outcome, C.exec(C.inv(a), C.exec(a, st)), C.restored(C.exec(a, st), st),
        Laws.reversible(n, a, st, wa)) :
        {C.restored(C.exec(b, C.exec(a, st)), _) == C.restored(C.exec(b, C.exec(a, st)), st) : C.Outcome}
      collapse(b, C.exec(a, st), st)
    case C.SIf{c, t, f, d}:
      match st:
        case C.ROk{s}:
          (vc, w1) = w
          (vd, w2) = w1
          (wt, wf) = w2
          if_case(c, d, t, f, s, C.truth(C.eval(c, s)), C.exec(t, C.ROk{s}), C.exec(f, C.ROk{s}), {==},
            Laws.reversible(n, t, C.ROk{s}, wt), Laws.reversible(n, f, C.ROk{s}, wf))
        case C.RTrap{}:
          {==}

# L3 Progress
# -----------

def Laws.progress(c, st, w, ok):
  match c:
    case C.SSkip{}:
      ok
    case C.SUpd{op, x, e}:
      match st:
        case C.ROk{s}:
          Unit{}
        case C.RTrap{}:
          match ok:
    case C.SSeq{a, b}:
      (wa, wb) = w
      Laws.progress(b, C.exec(a, st), wb, Laws.progress(a, st, wa, ok))
    case C.SIf{c, t, f, d}:
      match w:

# Step laws
# ---------

def Laws.skip_step(st):
  {==}

def Laws.upd_step(op, x, e, s):
  {==}

def Laws.seq_step(a, b, st):
  {==}

def Laws.if_step_true(c, t, f, d, s, s1, hc, ht, hd):
  %Equal.sym(Bool, C.truth(C.eval(c, s)), True{}, hc) :
    {C.ifsel(_, d, C.exec(t, C.ROk{s}), C.exec(f, C.ROk{s})) == C.ROk{s1} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(t, C.ROk{s}), C.ROk{s1}, ht) :
    {C.exit(True{}, d, _) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(d, s1)), True{}, hd) :
    {C.keep(C.beq(_, True{}), s1) == C.ROk{s1} : C.Outcome}
  {==}

def Laws.if_step_false(c, t, f, d, s, s1, hc, hf, hd):
  %Equal.sym(Bool, C.truth(C.eval(c, s)), False{}, hc) :
    {C.ifsel(_, d, C.exec(t, C.ROk{s}), C.exec(f, C.ROk{s})) == C.ROk{s1} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(f, C.ROk{s}), C.ROk{s1}, hf) :
    {C.exit(False{}, d, _) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(d, s1)), False{}, hd) :
    {C.keep(C.beq(_, False{}), s1) == C.ROk{s1} : C.Outcome}
  {==}

# Update effect and frame
# -----------------------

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

def keep_len(ok: Bool, -s1: C.Store, -l: Nat, h: {C.len(s1) == l : Nat}) -> {C.olen(C.keep(ok, s1), l) == l : Nat}:
  match ok:
    case True{}:
      h
    case False{}:
      {==}

def exit_len(expect: Bool, +d: C.Exp, +r: C.Outcome, +l: Nat, h: {C.olen(r, l) == l : Nat}) ->
  {C.olen(C.exit(expect, d, r), l) == l : Nat}:
  match r:
    case C.ROk{s1}:
      keep_len(C.beq(C.truth(C.eval(d, s1)), expect), s1, l, h)
    case C.RTrap{}:
      {==}

def if_len(bc: Bool, +d: C.Exp, +rt: C.Outcome, +rf: C.Outcome, +l: Nat,
  ht: {C.olen(rt, l) == l : Nat}, hf: {C.olen(rf, l) == l : Nat}) ->
  {C.olen(C.ifsel(bc, d, rt, rf), l) == l : Nat}:
  match bc:
    case True{}:
      exit_len(True{}, d, rt, l, ht)
    case False{}:
      exit_len(False{}, d, rf, l, hf)

def seq_len(+b: C.Stmt, r: C.Outcome, +l: Nat,
  hb: {C.olen(C.exec(b, r), C.olen(r, 0n)) == C.olen(r, 0n) : Nat},
  ha: {C.olen(r, l) == l : Nat}) ->
  {C.olen(C.exec(b, r), l) == l : Nat}:
  match r:
    case C.ROk{m}:
      %ha : {C.olen(C.exec(b, C.ROk{m}), _) == _ : Nat}
      hb
    case C.RTrap{}:
      %Equal.sym(C.Outcome, C.exec(b, C.RTrap{}), C.RTrap{}, trap_stays(b)) :
        {C.olen(_, l) == l : Nat}
      {==}

def Laws.length_kept(c, st):
  match c:
    case C.SSkip{}:
      match st:
        case C.ROk{s}:
          {==}
        case C.RTrap{}:
          {==}
    case C.SUpd{op, x, e}:
      match st:
        case C.ROk{s}:
          len_upd(op, s, x, C.eval(e, s))
        case C.RTrap{}:
          {==}
    case C.SSeq{a, b}:
      seq_len(b, C.exec(a, st), C.olen(st, 0n), Laws.length_kept(b, C.exec(a, st)), Laws.length_kept(a, st))
    case C.SIf{c, t, f, d}:
      match st:
        case C.ROk{s}:
          if_len(C.truth(C.eval(c, s)), d, C.exec(t, C.ROk{s}), C.exec(f, C.ROk{s}), C.len(s),
            Laws.length_kept(t, C.ROk{s}), Laws.length_kept(f, C.ROk{s}))
        case C.RTrap{}:
          {==}

# Inverse
# -------

def op_inv_inv(op: C.Op) -> {C.op_inv(C.op_inv(op)) == op : C.Op}:
  match op:
    case C.OAdd{}:
      {==}
    case C.OSub{}:
      {==}
    case C.OXor{}:
      {==}

def Laws.inv_inv(c):
  match c:
    case C.SSkip{}:
      {==}
    case C.SUpd{op, x, e}:
      Equal.cong(C.Op, C.Stmt, o => C.SUpd{o, x, e}, C.op_inv(C.op_inv(op)), op, op_inv_inv(op))
    case C.SSeq{a, b}:
      %Equal.sym(C.Stmt, C.inv(C.inv(a)), a, Laws.inv_inv(a)) :
        {C.SSeq{_, C.inv(C.inv(b))} == C.SSeq{a, b} : C.Stmt}
      %Equal.sym(C.Stmt, C.inv(C.inv(b)), b, Laws.inv_inv(b)) :
        {C.SSeq{a, _} == C.SSeq{a, b} : C.Stmt}
      {==}
    case C.SIf{c, t, f, d}:
      %Equal.sym(C.Stmt, C.inv(C.inv(t)), t, Laws.inv_inv(t)) :
        {C.SIf{c, _, C.inv(C.inv(f)), d} == C.SIf{c, t, f, d} : C.Stmt}
      %Equal.sym(C.Stmt, C.inv(C.inv(f)), f, Laws.inv_inv(f)) :
        {C.SIf{c, t, _, d} == C.SIf{c, t, f, d} : C.Stmt}
      {==}

def Laws.wf_inv(n, c, w):
  match c:
    case C.SSkip{}:
      Unit{}
    case C.SUpd{op, x, e}:
      w
    case C.SSeq{a, b}:
      (wa, wb) = w
      (Laws.wf_inv(n, b, wb), Laws.wf_inv(n, a, wa))
    case C.SIf{c, t, f, d}:
      (vc, w1) = w
      (vd, w2) = w1
      (wt, wf) = w2
      (vd, (vc, (Laws.wf_inv(n, t, wt), Laws.wf_inv(n, f, wf))))

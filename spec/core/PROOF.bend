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

# Rotations: rotating right undoes rotating left, and back (the proofs of
# spec/isa/PROOF.bend, on core.bend's copy of the definitions)
# --------------------------------------------------------------------------

def snoc_init_last(+n: Nat, +w: Word(1n+n)) -> {C.wsnoc(n, C.winit(n, w), C.wlast(n, w)) == w : Word(1n+n)}:
  match n:
    case 0n:
      match w:
        case WCon{b, t}:
          match t:
            case WNil{}:
              {==}
    case 1n+p:
      match w:
        case WCon{b, t}:
          Equal.cong(Word(1n+p), Word(2n+p), x => WCon{b, x}, C.wsnoc(p, C.winit(p, t), C.wlast(p, t)), t, snoc_init_last(p, t))

def last_snoc(+n: Nat, +t: Word(n), +b: Bool) -> {C.wlast(n, C.wsnoc(n, t, b)) == b : Bool}:
  match n:
    case 0n:
      match t:
        case WNil{}:
          {==}
    case 1n+p:
      match t:
        case WCon{h, r}:
          last_snoc(p, r, b)

def init_snoc(+n: Nat, +t: Word(n), +b: Bool) -> {C.winit(n, C.wsnoc(n, t, b)) == t : Word(n)}:
  match n:
    case 0n:
      match t:
        case WNil{}:
          {==}
    case 1n+p:
      match t:
        case WCon{h, r}:
          Equal.cong(Word(p), Word(1n+p), x => WCon{h, x}, C.winit(p, C.wsnoc(p, r, b)), r, init_snoc(p, r, b))

def rotr1_rotl1(+w: Word(32n)) -> {C.rotr1(C.rotl1(w)) == w : Word(32n)}:
  snoc_init_last(31n, w)

def rotl1_rotr1(+w: Word(32n)) -> {C.rotl1(C.rotr1(w)) == w : Word(32n)}:
  match w:
    case WCon{b, t}:
      %Equal.sym(Bool, C.wlast(31n, C.wsnoc(31n, t, b)), b, last_snoc(31n, t, b)) : {WCon{_, C.winit(31n, C.wsnoc(31n, t, b))} == WCon{b, t} : Word(32n)}
      %Equal.sym(Word(31n), C.winit(31n, C.wsnoc(31n, t, b)), t, init_snoc(31n, t, b)) : {WCon{b, _} == WCon{b, t} : Word(32n)}
      {==}

def rotr_rotl(+k: Nat, +w: Word(32n)) -> {C.rotrk(k, C.rotlk(k, w)) == w : Word(32n)}:
  match k:
    case 0n:
      {==}
    case 1n+p:
      %Equal.sym(Word(32n), C.rotr1(C.rotl1(C.rotlk(p, w))), C.rotlk(p, w), rotr1_rotl1(C.rotlk(p, w))) : {C.rotrk(p, _) == w : Word(32n)}
      rotr_rotl(p, w)

def rotl_rotr(+k: Nat, +w: Word(32n)) -> {C.rotlk(k, C.rotrk(k, w)) == w : Word(32n)}:
  match k:
    case 0n:
      {==}
    case 1n+p:
      %Equal.sym(Word(32n), C.rotlk(p, C.rotrk(p, C.rotr1(w))), C.rotr1(w), rotl_rotr(p, C.rotr1(w))) : {C.rotl1(_) == w : Word(32n)}
      rotl1_rotr1(w)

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
    case C.ORotl{}:
      rotr_rotl(C.amt(k), h)
    case C.ORotr{}:
      rotl_rotr(C.amt(k), h)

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
    case C.StPark{z, h, t}:
      match x:
        case 0n:
          Equal.cong(Word(32n), C.Store, w => C.StPark{z, w, t},
            C.apply(C.op_inv(op), C.apply(op, h, k), k), h, apply_cancel(op, h, k))
        case 1n+p:
          Equal.cong(C.Store, C.Store, r => C.StPark{z, h, r},
            C.upd(C.op_inv(op), C.upd(op, t, p, k), p, k), t, upd_cancel(op, t, p, k))
    case C.StMem{m}:
      {==}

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
    case C.StPark{z, h, t}:
      match x y:
        case 0n 0n:
          %ne : BD(_, Unit, {C.get(C.upd(op, C.StPark{z, h, t}, 0n, k), 0n) == C.get(C.StPark{z, h, t}, 0n) : Word(32n)})
          Unit{}
        case 0n 1n+q:
          {==}
        case 1n+p 0n:
          {==}
        case 1n+p 1n+q:
          get_upd_other(op, t, p, q, k, ne)
    case C.StMem{m}:
      {==}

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
    case C.StPark{z, h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(Nat, Nat, m => 1n+m, C.len(C.upd(op, t, p, k)), C.len(t), len_upd(op, t, p, k))
    case C.StMem{m}:
      {==}

# Data memory lemmas (v0d)
# ------------------------

def mread_mwrite(m: C.Mem, +w: Word(32n), nz: Bool, +v: Word(32n), +ha: {C.mfits(m, w, nz) == True{} : Bool}) -> {C.mread(C.mwrite(m, w, nz, v), w, nz) == v : Word(32n)}:
  match m:
    case C.MNil{}:
      %ha : BD(_, {C.mread(C.mwrite(C.MNil{}, w, nz, v), w, nz) == v : Word(32n)}, Unit)
      Unit{}
    case C.MCon{h, t}:
      match nz:
        case False{}:
          {==}
        case True{}:
          mread_mwrite(t, C.dec(w), C.truth(C.dec(w)), v, ha)

def mwrite_mwrite(m: C.Mem, +w: Word(32n), nz: Bool, +v: Word(32n), +u: Word(32n)) -> {C.mwrite(C.mwrite(m, w, nz, v), w, nz, u) == C.mwrite(m, w, nz, u) : C.Mem}:
  match m:
    case C.MNil{}:
      {==}
    case C.MCon{h, t}:
      match nz:
        case False{}:
          {==}
        case True{}:
          Equal.cong(C.Mem, C.Mem, r => C.MCon{h, r}, C.mwrite(C.mwrite(t, C.dec(w), C.truth(C.dec(w)), v), C.dec(w), C.truth(C.dec(w)), u), C.mwrite(t, C.dec(w), C.truth(C.dec(w)), u), mwrite_mwrite(t, C.dec(w), C.truth(C.dec(w)), v, u))

def mwrite_mread(m: C.Mem, +w: Word(32n), nz: Bool) -> {C.mwrite(m, w, nz, C.mread(m, w, nz)) == m : C.Mem}:
  match m:
    case C.MNil{}:
      {==}
    case C.MCon{h, t}:
      match nz:
        case False{}:
          {==}
        case True{}:
          Equal.cong(C.Mem, C.Mem, r => C.MCon{h, r}, C.mwrite(t, C.dec(w), C.truth(C.dec(w)), C.mread(t, C.dec(w), C.truth(C.dec(w)))), t, mwrite_mread(t, C.dec(w), C.truth(C.dec(w))))

# a write keeps the bounds of every address
def mfits_mwrite(m: C.Mem, +w: Word(32n), nz: Bool, +v: Word(32n), +a: Word(32n), na: Bool) -> {C.mfits(C.mwrite(m, w, nz, v), a, na) == C.mfits(m, a, na) : Bool}:
  match m:
    case C.MNil{}:
      {==}
    case C.MCon{h, t}:
      match nz na:
        case False{} False{}:
          {==}
        case False{} True{}:
          {==}
        case True{} False{}:
          {==}
        case True{} True{}:
          mfits_mwrite(t, C.dec(w), C.truth(C.dec(w)), v, C.dec(a), C.truth(C.dec(a)))

def len_mset(s: C.Store, +a: Word(32n), +w: Word(32n)) -> {C.len(C.mset(s, a, w)) == C.len(s) : Nat}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      Equal.cong(Nat, Nat, q => 1n+q, C.len(C.mset(t, a, w)), C.len(t), len_mset(t, a, w))
    case C.StPark{z, h, t}:
      Equal.cong(Nat, Nat, q => 1n+q, C.len(C.mset(t, a, w)), C.len(t), len_mset(t, a, w))
    case C.StMem{m}:
      {==}

def pf_mset(s: C.Store, +a: Word(32n), +w: Word(32n)) -> {C.pf(C.mset(s, a, w)) == C.pf(s) : C.Flags}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      Equal.cong(C.Flags, C.Flags, q => C.FCon{False{}, q}, C.pf(C.mset(t, a, w)), C.pf(t), pf_mset(t, a, w))
    case C.StPark{z, h, t}:
      Equal.cong(C.Flags, C.Flags, q => C.FCon{True{}, q}, C.pf(C.mset(t, a, w)), C.pf(t), pf_mset(t, a, w))
    case C.StMem{m}:
      {==}

def inmem_mset(s: C.Store, +a: Word(32n), +w: Word(32n), +b: Word(32n)) -> {C.inmem(C.mset(s, a, w), b) == C.inmem(s, b) : Bool}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      inmem_mset(t, a, w, b)
    case C.StPark{z, h, t}:
      inmem_mset(t, a, w, b)
    case C.StMem{m}:
      mfits_mwrite(m, a, C.truth(a), w, b, C.truth(b))

def get_mset(s: C.Store, +a: Word(32n), +w: Word(32n), y: Nat) -> {C.get(C.mset(s, a, w), y) == C.get(s, y) : Word(32n)}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match y:
        case 0n:
          {==}
        case 1n+q:
          get_mset(t, a, w, q)
    case C.StPark{z, h, t}:
      match y:
        case 0n:
          {==}
        case 1n+q:
          get_mset(t, a, w, q)
    case C.StMem{m}:
      {==}

def mget_mset_same(s: C.Store, +a: Word(32n), +w: Word(32n), +ha: {C.inmem(s, a) == True{} : Bool}) -> {C.mget(C.mset(s, a, w), a) == w : Word(32n)}:
  match s:
    case C.StNil{}:
      %ha : BD(_, {C.mget(C.mset(C.StNil{}, a, w), a) == w : Word(32n)}, Unit)
      Unit{}
    case C.StCon{h, t}:
      mget_mset_same(t, a, w, ha)
    case C.StPark{z, h, t}:
      mget_mset_same(t, a, w, ha)
    case C.StMem{m}:
      mread_mwrite(m, a, C.truth(a), w, ha)

def mset_mset(s: C.Store, +a: Word(32n), +v: Word(32n), +w: Word(32n)) -> {C.mset(C.mset(s, a, v), a, w) == C.mset(s, a, w) : C.Store}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      Equal.cong(C.Store, C.Store, r => C.StCon{h, r}, C.mset(C.mset(t, a, v), a, w), C.mset(t, a, w), mset_mset(t, a, v, w))
    case C.StPark{z, h, t}:
      Equal.cong(C.Store, C.Store, r => C.StPark{z, h, r}, C.mset(C.mset(t, a, v), a, w), C.mset(t, a, w), mset_mset(t, a, v, w))
    case C.StMem{m}:
      Equal.cong(C.Mem, C.Store, r => C.StMem{r}, C.mwrite(C.mwrite(m, a, C.truth(a), v), a, C.truth(a), w), C.mwrite(m, a, C.truth(a), w), mwrite_mwrite(m, a, C.truth(a), v, w))

def mset_mget(s: C.Store, +a: Word(32n)) -> {C.mset(s, a, C.mget(s, a)) == s : C.Store}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      Equal.cong(C.Store, C.Store, r => C.StCon{h, r}, C.mset(t, a, C.mget(t, a)), t, mset_mget(t, a))
    case C.StPark{z, h, t}:
      Equal.cong(C.Store, C.Store, r => C.StPark{z, h, r}, C.mset(t, a, C.mget(t, a)), t, mset_mget(t, a))
    case C.StMem{m}:
      Equal.cong(C.Mem, C.Store, r => C.StMem{r}, C.mwrite(m, a, C.truth(a), C.mread(m, a, C.truth(a))), m, mwrite_mread(m, a, C.truth(a)))

# Variable write lemmas (v0d)
# ---------------------------

def len_vset(s: C.Store, x: Nat, +w: Word(32n)) -> {C.len(C.vset(s, x, w)) == C.len(s) : Nat}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(Nat, Nat, q => 1n+q, C.len(C.vset(t, p, w)), C.len(t), len_vset(t, p, w))
    case C.StPark{z, h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(Nat, Nat, q => 1n+q, C.len(C.vset(t, p, w)), C.len(t), len_vset(t, p, w))
    case C.StMem{m}:
      {==}

def mget_vset(s: C.Store, x: Nat, +w: Word(32n), +a: Word(32n)) -> {C.mget(C.vset(s, x, w), a) == C.mget(s, a) : Word(32n)}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          mget_vset(t, p, w, a)
    case C.StPark{z, h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          mget_vset(t, p, w, a)
    case C.StMem{m}:
      {==}

def get_vset_same(s: C.Store, x: Nat, +w: Word(32n), +hx: {C.lt(x, C.len(s)) == True{} : Bool}) -> {C.get(C.vset(s, x, w), x) == w : Word(32n)}:
  match s:
    case C.StNil{}:
      match x:
        case 0n:
          %hx : BD(_, {C.get(C.vset(C.StNil{}, 0n, w), 0n) == w : Word(32n)}, Unit)
          Unit{}
        case 1n+p:
          %hx : BD(_, {C.get(C.vset(C.StNil{}, 1n+p, w), 1n+p) == w : Word(32n)}, Unit)
          Unit{}
    case C.StCon{h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          get_vset_same(t, p, w, hx)
    case C.StPark{z, h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          get_vset_same(t, p, w, hx)
    case C.StMem{m}:
      match x:
        case 0n:
          %hx : BD(_, {C.get(C.vset(C.StMem{m}, 0n, w), 0n) == w : Word(32n)}, Unit)
          Unit{}
        case 1n+p:
          %hx : BD(_, {C.get(C.vset(C.StMem{m}, 1n+p, w), 1n+p) == w : Word(32n)}, Unit)
          Unit{}

def get_vset_other(s: C.Store, x: Nat, y: Nat, +w: Word(32n), +ne: {C.same(x, y) == False{} : Bool}) ->
  {C.get(C.vset(s, x, w), y) == C.get(s, y) : Word(32n)}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x y:
        case 0n 0n:
          %ne : BD(_, Unit, {C.get(C.vset(C.StCon{h, t}, 0n, w), 0n) == C.get(C.StCon{h, t}, 0n) : Word(32n)})
          Unit{}
        case 0n 1n+q:
          {==}
        case 1n+p 0n:
          {==}
        case 1n+p 1n+q:
          get_vset_other(t, p, q, w, ne)
    case C.StPark{z, h, t}:
      match x y:
        case 0n 0n:
          %ne : BD(_, Unit, {C.get(C.vset(C.StPark{z, h, t}, 0n, w), 0n) == C.get(C.StPark{z, h, t}, 0n) : Word(32n)})
          Unit{}
        case 0n 1n+q:
          {==}
        case 1n+p 0n:
          {==}
        case 1n+p 1n+q:
          get_vset_other(t, p, q, w, ne)
    case C.StMem{m}:
      {==}

def vset_vset(s: C.Store, x: Nat, +v: Word(32n), +w: Word(32n)) -> {C.vset(C.vset(s, x, v), x, w) == C.vset(s, x, w) : C.Store}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(C.Store, C.Store, r => C.StCon{h, r}, C.vset(C.vset(t, p, v), p, w), C.vset(t, p, w), vset_vset(t, p, v, w))
    case C.StPark{z, h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(C.Store, C.Store, r => C.StPark{z, h, r}, C.vset(C.vset(t, p, v), p, w), C.vset(t, p, w), vset_vset(t, p, v, w))
    case C.StMem{m}:
      {==}

def vset_get(s: C.Store, x: Nat) -> {C.vset(s, x, C.get(s, x)) == s : C.Store}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(C.Store, C.Store, r => C.StCon{h, r}, C.vset(t, p, C.get(t, p)), t, vset_get(t, p))
    case C.StPark{z, h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(C.Store, C.Store, r => C.StPark{z, h, r}, C.vset(t, p, C.get(t, p)), t, vset_get(t, p))
    case C.StMem{m}:
      {==}

def vset_mset(s: C.Store, x: Nat, +w: Word(32n), +a: Word(32n), +v: Word(32n)) -> {C.vset(C.mset(s, a, v), x, w) == C.mset(C.vset(s, x, w), a, v) : C.Store}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(C.Store, C.Store, r => C.StCon{h, r}, C.vset(C.mset(t, a, v), p, w), C.mset(C.vset(t, p, w), a, v), vset_mset(t, p, w, a, v))
    case C.StPark{z, h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(C.Store, C.Store, r => C.StPark{z, h, r}, C.vset(C.mset(t, a, v), p, w), C.mset(C.vset(t, p, w), a, v), vset_mset(t, p, w, a, v))
    case C.StMem{m}:
      {==}

def pf_vset(s: C.Store, x: Nat, +w: Word(32n)) -> {C.pf(C.vset(s, x, w)) == C.pf(s) : C.Flags}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(C.Flags, C.Flags, q => C.FCon{False{}, q}, C.pf(C.vset(t, p, w)), C.pf(t), pf_vset(t, p, w))
    case C.StPark{z, h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(C.Flags, C.Flags, q => C.FCon{True{}, q}, C.pf(C.vset(t, p, w)), C.pf(t), pf_vset(t, p, w))
    case C.StMem{m}:
      {==}

def inmem_vset(s: C.Store, x: Nat, +w: Word(32n), +a: Word(32n)) -> {C.inmem(C.vset(s, x, w), a) == C.inmem(s, a) : Bool}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          inmem_vset(t, p, w, a)
    case C.StPark{z, h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          inmem_vset(t, p, w, a)
    case C.StMem{m}:
      {==}

# An update keeps the data memory and the park flags (v0d)
# --------------------------------------------------------

def inmem_upd(+op: C.Op, s: C.Store, x: Nat, +k: Word(32n), +a: Word(32n)) -> {C.inmem(C.upd(op, s, x, k), a) == C.inmem(s, a) : Bool}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          inmem_upd(op, t, p, k, a)
    case C.StPark{z, h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          inmem_upd(op, t, p, k, a)
    case C.StMem{m}:
      {==}

def mget_upd(+op: C.Op, s: C.Store, x: Nat, +k: Word(32n), +a: Word(32n)) -> {C.mget(C.upd(op, s, x, k), a) == C.mget(s, a) : Word(32n)}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          mget_upd(op, t, p, k, a)
    case C.StPark{z, h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          mget_upd(op, t, p, k, a)
    case C.StMem{m}:
      {==}

def pf_upd(+op: C.Op, s: C.Store, x: Nat, +k: Word(32n)) -> {C.pf(C.upd(op, s, x, k)) == C.pf(s) : C.Flags}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(C.Flags, C.Flags, q => C.FCon{False{}, q}, C.pf(C.upd(op, t, p, k)), C.pf(t), pf_upd(op, t, p, k))
    case C.StPark{z, h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(C.Flags, C.Flags, q => C.FCon{True{}, q}, C.pf(C.upd(op, t, p, k)), C.pf(t), pf_upd(op, t, p, k))
    case C.StMem{m}:
      {==}

# Park lemmas (v0d)
# -----------------

def len_park(+z: Bool, s: C.Store, x: Nat) -> {C.len(C.park(z, s, x)) == C.len(s) : Nat}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(Nat, Nat, q => 1n+q, C.len(C.park(z, t, p)), C.len(t), len_park(z, t, p))
    case C.StPark{y, h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(Nat, Nat, q => 1n+q, C.len(C.park(z, t, p)), C.len(t), len_park(z, t, p))
    case C.StMem{m}:
      {==}

def len_wake(+z: Bool, s: C.Store, x: Nat) -> {C.len(C.wake(z, s, x)) == C.len(s) : Nat}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(Nat, Nat, q => 1n+q, C.len(C.wake(z, t, p)), C.len(t), len_wake(z, t, p))
    case C.StPark{y, h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(Nat, Nat, q => 1n+q, C.len(C.wake(z, t, p)), C.len(t), len_wake(z, t, p))
    case C.StMem{m}:
      {==}

# park and wake keep every word
def get_park(+z: Bool, s: C.Store, x: Nat, y: Nat) -> {C.get(C.park(z, s, x), y) == C.get(s, y) : Word(32n)}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x y:
        case 0n 0n:
          {==}
        case 0n 1n+q:
          {==}
        case 1n+p 0n:
          {==}
        case 1n+p 1n+q:
          get_park(z, t, p, q)
    case C.StPark{w, h, t}:
      match x y:
        case 0n 0n:
          {==}
        case 0n 1n+q:
          {==}
        case 1n+p 0n:
          {==}
        case 1n+p 1n+q:
          get_park(z, t, p, q)
    case C.StMem{m}:
      {==}

def get_wake(+z: Bool, s: C.Store, x: Nat, y: Nat) -> {C.get(C.wake(z, s, x), y) == C.get(s, y) : Word(32n)}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{h, t}:
      match x y:
        case 0n 0n:
          {==}
        case 0n 1n+q:
          {==}
        case 1n+p 0n:
          {==}
        case 1n+p 1n+q:
          get_wake(z, t, p, q)
    case C.StPark{w, h, t}:
      match x y:
        case 0n 0n:
          {==}
        case 0n 1n+q:
          {==}
        case 1n+p 0n:
          {==}
        case 1n+p 1n+q:
          get_wake(z, t, p, q)
    case C.StMem{m}:
      {==}

def beq_eq(+t: Bool, +f: Bool, +h: {C.beq(t, f) == True{} : Bool}) -> {t == f : Bool}:
  match t f:
    case True{} True{}:
      {==}
    case True{} False{}:
      %h : BD(_, {True{} == False{} : Bool}, Unit)
      Unit{}
    case False{} True{}:
      %h : BD(_, {False{} == True{} : Bool}, Unit)
      Unit{}
    case False{} False{}:
      {==}

def beq_refl(z: Bool) -> {C.beq(z, z) == True{} : Bool}:
  match z:
    case True{}:
      {==}
    case False{}:
      {==}

# a park of an existing, unparked x can be woken in the same mode, and the
# wake undoes it
def wflag_park(+z: Bool, s: C.Store, x: Nat, +hx: {C.lt(x, C.len(s)) == True{} : Bool}, +hl: {Bool.not(C.fparked(C.pf(s), x)) == True{} : Bool}) ->
  {C.wflag(z, C.park(z, s, x), x) == True{} : Bool}:
  match s:
    case C.StNil{}:
      match x:
        case 0n:
          %hx : BD(_, {C.wflag(z, C.park(z, C.StNil{}, 0n), 0n) == True{} : Bool}, Unit)
          Unit{}
        case 1n+p:
          %hx : BD(_, {C.wflag(z, C.park(z, C.StNil{}, 1n+p), 1n+p) == True{} : Bool}, Unit)
          Unit{}
    case C.StCon{w, t}:
      match x:
        case 0n:
          beq_refl(z)
        case 1n+p:
          wflag_park(z, t, p, hx, hl)
    case C.StPark{y, w, t}:
      match x:
        case 0n:
          %hl : BD(_, {C.wflag(z, C.park(z, C.StPark{y, w, t}, 0n), 0n) == True{} : Bool}, Unit)
          Unit{}
        case 1n+p:
          wflag_park(z, t, p, hx, hl)
    case C.StMem{m}:
      match x:
        case 0n:
          %hx : BD(_, {C.wflag(z, C.park(z, C.StMem{m}, 0n), 0n) == True{} : Bool}, Unit)
          Unit{}
        case 1n+p:
          %hx : BD(_, {C.wflag(z, C.park(z, C.StMem{m}, 1n+p), 1n+p) == True{} : Bool}, Unit)
          Unit{}

def wake_park(+z: Bool, s: C.Store, x: Nat, +hl: {Bool.not(C.fparked(C.pf(s), x)) == True{} : Bool}) -> {C.wake(z, C.park(z, s, x), x) == s : C.Store}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{w, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(C.Store, C.Store, r => C.StCon{w, r}, C.wake(z, C.park(z, t, p), p), t, wake_park(z, t, p, hl))
    case C.StPark{y, w, t}:
      match x:
        case 0n:
          %hl : BD(_, {C.wake(z, C.park(z, C.StPark{y, w, t}, 0n), 0n) == C.StPark{y, w, t} : C.Store}, Unit)
          Unit{}
        case 1n+p:
          Equal.cong(C.Store, C.Store, r => C.StPark{y, w, r}, C.wake(z, C.park(z, t, p), p), t, wake_park(z, t, p, hl))
    case C.StMem{m}:
      {==}

# a wake that passed its mode check leaves x unparked, and a park undoes it
def live_wake(+z: Bool, s: C.Store, x: Nat, +hw: {C.wflag(z, s, x) == True{} : Bool}) -> {Bool.not(C.fparked(C.pf(C.wake(z, s, x)), x)) == True{} : Bool}:
  match s:
    case C.StNil{}:
      %hw : BD(_, {Bool.not(C.fparked(C.pf(C.wake(z, C.StNil{}, x)), x)) == True{} : Bool}, Unit)
      Unit{}
    case C.StCon{w, t}:
      match x:
        case 0n:
          %hw : BD(_, {Bool.not(C.fparked(C.pf(C.wake(z, C.StCon{w, t}, 0n)), 0n)) == True{} : Bool}, Unit)
          Unit{}
        case 1n+p:
          live_wake(z, t, p, hw)
    case C.StPark{y, w, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          live_wake(z, t, p, hw)
    case C.StMem{m}:
      %hw : BD(_, {Bool.not(C.fparked(C.pf(C.wake(z, C.StMem{m}, x)), x)) == True{} : Bool}, Unit)
      Unit{}

def park_wake0(+z: Bool, +y: Bool, +w: Word(32n), +t: C.Store, +h: {C.beq(y, z) == True{} : Bool}) ->
  {C.park(z, C.wake(z, C.StPark{y, w, t}, 0n), 0n) == C.StPark{y, w, t} : C.Store}:
  Equal.cong(Bool, C.Store, b => C.StPark{b, w, t}, z, y, Equal.sym(Bool, y, z, beq_eq(y, z, h)))

def park_wake(+z: Bool, s: C.Store, x: Nat, +hw: {C.wflag(z, s, x) == True{} : Bool}) -> {C.park(z, C.wake(z, s, x), x) == s : C.Store}:
  match s:
    case C.StNil{}:
      {==}
    case C.StCon{w, t}:
      match x:
        case 0n:
          %hw : BD(_, {C.park(z, C.wake(z, C.StCon{w, t}, 0n), 0n) == C.StCon{w, t} : C.Store}, Unit)
          Unit{}
        case 1n+p:
          Equal.cong(C.Store, C.Store, r => C.StCon{w, r}, C.park(z, C.wake(z, t, p), p), t, park_wake(z, t, p, hw))
    case C.StPark{y, w, t}:
      match x:
        case 0n:
          park_wake0(z, y, w, t, hw)
        case 1n+p:
          Equal.cong(C.Store, C.Store, r => C.StPark{y, w, r}, C.park(z, C.wake(z, t, p), p), t, park_wake(z, t, p, hw))
    case C.StMem{m}:
      {==}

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
    case C.EMul{a, b}:
      %eval_upd(op, b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.mul(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.mul(32n, C.eval(a, s), _) : Word(32n)}
      %eval_upd(op, a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.mul(32n, C.eval(a, C.upd(op, s, x, k)), C.eval(b, C.upd(op, s, x, k))) == Word.mul(32n, _, C.eval(b, C.upd(op, s, x, k))) : Word(32n)}
      {==}
    case C.EShlw{a, b}:
      %eval_upd(op, b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.shlk(C.shamt(C.eval(b, C.upd(op, s, x, k))), C.eval(a, C.upd(op, s, x, k))) == C.shlk(C.shamt(_), C.eval(a, s)) : Word(32n)}
      %eval_upd(op, a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.shlk(C.shamt(C.eval(b, C.upd(op, s, x, k))), C.eval(a, C.upd(op, s, x, k))) == C.shlk(C.shamt(C.eval(b, C.upd(op, s, x, k))), _) : Word(32n)}
      {==}
    case C.EShrw{a, b}:
      %eval_upd(op, b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.shrk(C.shamt(C.eval(b, C.upd(op, s, x, k))), C.eval(a, C.upd(op, s, x, k))) == C.shrk(C.shamt(_), C.eval(a, s)) : Word(32n)}
      %eval_upd(op, a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.shrk(C.shamt(C.eval(b, C.upd(op, s, x, k))), C.eval(a, C.upd(op, s, x, k))) == C.shrk(C.shamt(C.eval(b, C.upd(op, s, x, k))), _) : Word(32n)}
      {==}
    case C.ESarw{a, b}:
      %eval_upd(op, b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.sark(C.shamt(C.eval(b, C.upd(op, s, x, k))), C.eval(a, C.upd(op, s, x, k))) == C.sark(C.shamt(_), C.eval(a, s)) : Word(32n)}
      %eval_upd(op, a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.sark(C.shamt(C.eval(b, C.upd(op, s, x, k))), C.eval(a, C.upd(op, s, x, k))) == C.sark(C.shamt(C.eval(b, C.upd(op, s, x, k))), _) : Word(32n)}
      {==}
    case C.EShl{a, sh}:
      %eval_upd(op, a, s, x, k, no) :
        {C.shlk(sh, C.eval(a, C.upd(op, s, x, k))) == C.shlk(sh, _) : Word(32n)}
      {==}
    case C.EShr{a, sh}:
      %eval_upd(op, a, s, x, k, no) :
        {C.shrk(sh, C.eval(a, C.upd(op, s, x, k))) == C.shrk(sh, _) : Word(32n)}
      {==}

# writing x does not change an expression in which x does not occur
def eval_vset(+e: C.Exp, +s: C.Store, +x: Nat, +k: Word(32n), +no: {C.occurs(x, e) == False{} : Bool}) ->
  {C.eval(e, C.vset(s, x, k)) == C.eval(e, s) : Word(32n)}:
  match e:
    case C.ELit{v}:
      {==}
    case C.EVar{y}:
      get_vset_other(s, x, y, k, no)
    case C.ENot{a}:
      %eval_vset(a, s, x, k, no) :
        {C.b2w(Bool.not(C.truth(C.eval(a, C.vset(s, x, k))))) == C.b2w(Bool.not(C.truth(_))) : Word(32n)}
      {==}
    case C.EAdd{a, b}:
      %eval_vset(b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.add(32n, C.eval(a, C.vset(s, x, k)), C.eval(b, C.vset(s, x, k))) == Word.add(32n, C.eval(a, s), _) : Word(32n)}
      %eval_vset(a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.add(32n, C.eval(a, C.vset(s, x, k)), C.eval(b, C.vset(s, x, k))) == Word.add(32n, _, C.eval(b, C.vset(s, x, k))) : Word(32n)}
      {==}
    case C.ESub{a, b}:
      %eval_vset(b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.sub(32n, C.eval(a, C.vset(s, x, k)), C.eval(b, C.vset(s, x, k))) == Word.sub(32n, C.eval(a, s), _) : Word(32n)}
      %eval_vset(a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.sub(32n, C.eval(a, C.vset(s, x, k)), C.eval(b, C.vset(s, x, k))) == Word.sub(32n, _, C.eval(b, C.vset(s, x, k))) : Word(32n)}
      {==}
    case C.EXor{a, b}:
      %eval_vset(b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.xor(32n, C.eval(a, C.vset(s, x, k)), C.eval(b, C.vset(s, x, k))) == Word.xor(32n, C.eval(a, s), _) : Word(32n)}
      %eval_vset(a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.xor(32n, C.eval(a, C.vset(s, x, k)), C.eval(b, C.vset(s, x, k))) == Word.xor(32n, _, C.eval(b, C.vset(s, x, k))) : Word(32n)}
      {==}
    case C.EAnd{a, b}:
      %eval_vset(b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.and(32n, C.eval(a, C.vset(s, x, k)), C.eval(b, C.vset(s, x, k))) == Word.and(32n, C.eval(a, s), _) : Word(32n)}
      %eval_vset(a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.and(32n, C.eval(a, C.vset(s, x, k)), C.eval(b, C.vset(s, x, k))) == Word.and(32n, _, C.eval(b, C.vset(s, x, k))) : Word(32n)}
      {==}
    case C.EOr{a, b}:
      %eval_vset(b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.or(32n, C.eval(a, C.vset(s, x, k)), C.eval(b, C.vset(s, x, k))) == Word.or(32n, C.eval(a, s), _) : Word(32n)}
      %eval_vset(a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.or(32n, C.eval(a, C.vset(s, x, k)), C.eval(b, C.vset(s, x, k))) == Word.or(32n, _, C.eval(b, C.vset(s, x, k))) : Word(32n)}
      {==}
    case C.EEq{a, b}:
      %eval_vset(b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.b2w(Cmp.is_eq(Word.cmp(32n, C.eval(a, C.vset(s, x, k)), C.eval(b, C.vset(s, x, k))))) == C.b2w(Cmp.is_eq(Word.cmp(32n, C.eval(a, s), _))) : Word(32n)}
      %eval_vset(a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.b2w(Cmp.is_eq(Word.cmp(32n, C.eval(a, C.vset(s, x, k)), C.eval(b, C.vset(s, x, k))))) == C.b2w(Cmp.is_eq(Word.cmp(32n, _, C.eval(b, C.vset(s, x, k))))) : Word(32n)}
      {==}
    case C.ELt{a, b}:
      %eval_vset(b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.b2w(Cmp.is_lt(Word.cmp(32n, C.eval(a, C.vset(s, x, k)), C.eval(b, C.vset(s, x, k))))) == C.b2w(Cmp.is_lt(Word.cmp(32n, C.eval(a, s), _))) : Word(32n)}
      %eval_vset(a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.b2w(Cmp.is_lt(Word.cmp(32n, C.eval(a, C.vset(s, x, k)), C.eval(b, C.vset(s, x, k))))) == C.b2w(Cmp.is_lt(Word.cmp(32n, _, C.eval(b, C.vset(s, x, k))))) : Word(32n)}
      {==}
    case C.EMul{a, b}:
      %eval_vset(b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.mul(32n, C.eval(a, C.vset(s, x, k)), C.eval(b, C.vset(s, x, k))) == Word.mul(32n, C.eval(a, s), _) : Word(32n)}
      %eval_vset(a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {Word.mul(32n, C.eval(a, C.vset(s, x, k)), C.eval(b, C.vset(s, x, k))) == Word.mul(32n, _, C.eval(b, C.vset(s, x, k))) : Word(32n)}
      {==}
    case C.EShlw{a, b}:
      %eval_vset(b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.shlk(C.shamt(C.eval(b, C.vset(s, x, k))), C.eval(a, C.vset(s, x, k))) == C.shlk(C.shamt(_), C.eval(a, s)) : Word(32n)}
      %eval_vset(a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.shlk(C.shamt(C.eval(b, C.vset(s, x, k))), C.eval(a, C.vset(s, x, k))) == C.shlk(C.shamt(C.eval(b, C.vset(s, x, k))), _) : Word(32n)}
      {==}
    case C.EShrw{a, b}:
      %eval_vset(b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.shrk(C.shamt(C.eval(b, C.vset(s, x, k))), C.eval(a, C.vset(s, x, k))) == C.shrk(C.shamt(_), C.eval(a, s)) : Word(32n)}
      %eval_vset(a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.shrk(C.shamt(C.eval(b, C.vset(s, x, k))), C.eval(a, C.vset(s, x, k))) == C.shrk(C.shamt(C.eval(b, C.vset(s, x, k))), _) : Word(32n)}
      {==}
    case C.ESarw{a, b}:
      %eval_vset(b, s, x, k, or_false_r(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.sark(C.shamt(C.eval(b, C.vset(s, x, k))), C.eval(a, C.vset(s, x, k))) == C.sark(C.shamt(_), C.eval(a, s)) : Word(32n)}
      %eval_vset(a, s, x, k, or_false_l(C.occurs(x, a), C.occurs(x, b), no)) :
        {C.sark(C.shamt(C.eval(b, C.vset(s, x, k))), C.eval(a, C.vset(s, x, k))) == C.sark(C.shamt(C.eval(b, C.vset(s, x, k))), _) : Word(32n)}
      {==}
    case C.EShl{a, sh}:
      %eval_vset(a, s, x, k, no) :
        {C.shlk(sh, C.eval(a, C.vset(s, x, k))) == C.shlk(sh, _) : Word(32n)}
      {==}
    case C.EShr{a, sh}:
      %eval_vset(a, s, x, k, no) :
        {C.shrk(sh, C.eval(a, C.vset(s, x, k))) == C.shrk(sh, _) : Word(32n)}
      {==}

# writing the data memory does not change an expression
def eval_mset(+e: C.Exp, +s: C.Store, +x: Word(32n), +k: Word(32n)) ->
  {C.eval(e, C.mset(s, x, k)) == C.eval(e, s) : Word(32n)}:
  match e:
    case C.ELit{v}:
      {==}
    case C.EVar{y}:
      get_mset(s, x, k, y)
    case C.ENot{a}:
      %eval_mset(a, s, x, k) :
        {C.b2w(Bool.not(C.truth(C.eval(a, C.mset(s, x, k))))) == C.b2w(Bool.not(C.truth(_))) : Word(32n)}
      {==}
    case C.EAdd{a, b}:
      %eval_mset(b, s, x, k) :
        {Word.add(32n, C.eval(a, C.mset(s, x, k)), C.eval(b, C.mset(s, x, k))) == Word.add(32n, C.eval(a, s), _) : Word(32n)}
      %eval_mset(a, s, x, k) :
        {Word.add(32n, C.eval(a, C.mset(s, x, k)), C.eval(b, C.mset(s, x, k))) == Word.add(32n, _, C.eval(b, C.mset(s, x, k))) : Word(32n)}
      {==}
    case C.ESub{a, b}:
      %eval_mset(b, s, x, k) :
        {Word.sub(32n, C.eval(a, C.mset(s, x, k)), C.eval(b, C.mset(s, x, k))) == Word.sub(32n, C.eval(a, s), _) : Word(32n)}
      %eval_mset(a, s, x, k) :
        {Word.sub(32n, C.eval(a, C.mset(s, x, k)), C.eval(b, C.mset(s, x, k))) == Word.sub(32n, _, C.eval(b, C.mset(s, x, k))) : Word(32n)}
      {==}
    case C.EXor{a, b}:
      %eval_mset(b, s, x, k) :
        {Word.xor(32n, C.eval(a, C.mset(s, x, k)), C.eval(b, C.mset(s, x, k))) == Word.xor(32n, C.eval(a, s), _) : Word(32n)}
      %eval_mset(a, s, x, k) :
        {Word.xor(32n, C.eval(a, C.mset(s, x, k)), C.eval(b, C.mset(s, x, k))) == Word.xor(32n, _, C.eval(b, C.mset(s, x, k))) : Word(32n)}
      {==}
    case C.EAnd{a, b}:
      %eval_mset(b, s, x, k) :
        {Word.and(32n, C.eval(a, C.mset(s, x, k)), C.eval(b, C.mset(s, x, k))) == Word.and(32n, C.eval(a, s), _) : Word(32n)}
      %eval_mset(a, s, x, k) :
        {Word.and(32n, C.eval(a, C.mset(s, x, k)), C.eval(b, C.mset(s, x, k))) == Word.and(32n, _, C.eval(b, C.mset(s, x, k))) : Word(32n)}
      {==}
    case C.EOr{a, b}:
      %eval_mset(b, s, x, k) :
        {Word.or(32n, C.eval(a, C.mset(s, x, k)), C.eval(b, C.mset(s, x, k))) == Word.or(32n, C.eval(a, s), _) : Word(32n)}
      %eval_mset(a, s, x, k) :
        {Word.or(32n, C.eval(a, C.mset(s, x, k)), C.eval(b, C.mset(s, x, k))) == Word.or(32n, _, C.eval(b, C.mset(s, x, k))) : Word(32n)}
      {==}
    case C.EEq{a, b}:
      %eval_mset(b, s, x, k) :
        {C.b2w(Cmp.is_eq(Word.cmp(32n, C.eval(a, C.mset(s, x, k)), C.eval(b, C.mset(s, x, k))))) == C.b2w(Cmp.is_eq(Word.cmp(32n, C.eval(a, s), _))) : Word(32n)}
      %eval_mset(a, s, x, k) :
        {C.b2w(Cmp.is_eq(Word.cmp(32n, C.eval(a, C.mset(s, x, k)), C.eval(b, C.mset(s, x, k))))) == C.b2w(Cmp.is_eq(Word.cmp(32n, _, C.eval(b, C.mset(s, x, k))))) : Word(32n)}
      {==}
    case C.ELt{a, b}:
      %eval_mset(b, s, x, k) :
        {C.b2w(Cmp.is_lt(Word.cmp(32n, C.eval(a, C.mset(s, x, k)), C.eval(b, C.mset(s, x, k))))) == C.b2w(Cmp.is_lt(Word.cmp(32n, C.eval(a, s), _))) : Word(32n)}
      %eval_mset(a, s, x, k) :
        {C.b2w(Cmp.is_lt(Word.cmp(32n, C.eval(a, C.mset(s, x, k)), C.eval(b, C.mset(s, x, k))))) == C.b2w(Cmp.is_lt(Word.cmp(32n, _, C.eval(b, C.mset(s, x, k))))) : Word(32n)}
      {==}
    case C.EMul{a, b}:
      %eval_mset(b, s, x, k) :
        {Word.mul(32n, C.eval(a, C.mset(s, x, k)), C.eval(b, C.mset(s, x, k))) == Word.mul(32n, C.eval(a, s), _) : Word(32n)}
      %eval_mset(a, s, x, k) :
        {Word.mul(32n, C.eval(a, C.mset(s, x, k)), C.eval(b, C.mset(s, x, k))) == Word.mul(32n, _, C.eval(b, C.mset(s, x, k))) : Word(32n)}
      {==}
    case C.EShlw{a, b}:
      %eval_mset(b, s, x, k) :
        {C.shlk(C.shamt(C.eval(b, C.mset(s, x, k))), C.eval(a, C.mset(s, x, k))) == C.shlk(C.shamt(_), C.eval(a, s)) : Word(32n)}
      %eval_mset(a, s, x, k) :
        {C.shlk(C.shamt(C.eval(b, C.mset(s, x, k))), C.eval(a, C.mset(s, x, k))) == C.shlk(C.shamt(C.eval(b, C.mset(s, x, k))), _) : Word(32n)}
      {==}
    case C.EShrw{a, b}:
      %eval_mset(b, s, x, k) :
        {C.shrk(C.shamt(C.eval(b, C.mset(s, x, k))), C.eval(a, C.mset(s, x, k))) == C.shrk(C.shamt(_), C.eval(a, s)) : Word(32n)}
      %eval_mset(a, s, x, k) :
        {C.shrk(C.shamt(C.eval(b, C.mset(s, x, k))), C.eval(a, C.mset(s, x, k))) == C.shrk(C.shamt(C.eval(b, C.mset(s, x, k))), _) : Word(32n)}
      {==}
    case C.ESarw{a, b}:
      %eval_mset(b, s, x, k) :
        {C.sark(C.shamt(C.eval(b, C.mset(s, x, k))), C.eval(a, C.mset(s, x, k))) == C.sark(C.shamt(_), C.eval(a, s)) : Word(32n)}
      %eval_mset(a, s, x, k) :
        {C.sark(C.shamt(C.eval(b, C.mset(s, x, k))), C.eval(a, C.mset(s, x, k))) == C.sark(C.shamt(C.eval(b, C.mset(s, x, k))), _) : Word(32n)}
      {==}
    case C.EShl{a, sh}:
      %eval_mset(a, s, x, k) :
        {C.shlk(sh, C.eval(a, C.mset(s, x, k))) == C.shlk(sh, _) : Word(32n)}
      {==}
    case C.EShr{a, sh}:
      %eval_mset(a, s, x, k) :
        {C.shrk(sh, C.eval(a, C.mset(s, x, k))) == C.shrk(sh, _) : Word(32n)}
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
def stop_stays(+ps: C.Procs, +k: Nat, +c: C.Stmt, +it: Nat, first: Bool, +w: C.Stop) -> {C.exec(ps, k, c, it, first, C.RStop{w}) == C.RStop{w} : C.Outcome}:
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
          %Equal.sym(C.Outcome, C.exec(ps, 1n+j, a, it, True{}, C.RStop{w}), C.RStop{w}, stop_stays(ps, 1n+j, a, it, True{}, w)) :
            {C.exec(ps, 1n+j, b, it, True{}, _) == C.RStop{w} : C.Outcome}
          stop_stays(ps, 1n+j, b, it, True{}, w)
        case C.SIf{c, t, f, d}:
          {==}
        case C.SCall{p}:
          {==}
        case C.SUncall{p}:
          {==}
        case C.SLoop{a, b, r, d}:
          match it:
            case 0n:
              {==}
            case 1n+i:
              {==}
        case C.SExch{x, e}:
          {==}
        case C.SMxor{x, e}:
          {==}
        case C.SPark{z, x}:
          {==}
        case C.SWake{z, x}:
          {==}
        case C.SBurn{x}:
          {==}
        case C.SUnburn{x}:
          {==}

# an inverse run commutes with the success check of a later statement
def push(+ps: C.Procs, +k: Nat, +it: Nat, +a: C.Stmt, r: C.Outcome, +x: C.Outcome) ->
  {C.exec(ps, k, C.inv(a), it, True{}, Laws.restored(r, x)) == Laws.restored(r, C.exec(ps, k, C.inv(a), it, True{}, x)) : C.Outcome}:
  match r:
    case C.ROk{m}:
      {==}
    case C.RStop{w}:
      stop_stays(ps, k, C.inv(a), it, True{}, w)

# if a sequence finished, its first part finished
def collapse(+ps: C.Procs, +k: Nat, +it: Nat, +b: C.Stmt, x: C.Outcome, +st: C.Outcome) ->
  {Laws.restored(C.exec(ps, k, b, it, True{}, x), Laws.restored(x, st)) == Laws.restored(C.exec(ps, k, b, it, True{}, x), st) : C.Outcome}:
  match x:
    case C.ROk{m}:
      {==}
    case C.RStop{w}:
      %Equal.sym(C.Outcome, C.exec(ps, k, b, it, True{}, C.RStop{w}), C.RStop{w}, stop_stays(ps, k, b, it, True{}, w)) :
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
    case C.ORotl{}:
      {==}
    case C.ORotr{}:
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
    case C.SLoop{a, b, r, d}:
      %Equal.sym(C.Stmt, C.inv(C.inv(b)), b, inv_inv_lem(b)) :
        {C.SLoop{a, _, C.inv(C.inv(r)), d} == C.SLoop{a, b, r, d} : C.Stmt}
      %Equal.sym(C.Stmt, C.inv(C.inv(r)), r, inv_inv_lem(r)) :
        {C.SLoop{a, b, _, d} == C.SLoop{a, b, r, d} : C.Stmt}
      {==}
    case C.SExch{x, e}:
      {==}
    case C.SMxor{x, e}:
      {==}
    case C.SPark{z, x}:
      {==}
    case C.SWake{z, x}:
      {==}
    case C.SBurn{x}:
      {==}
    case C.SUnburn{x}:
      {==}

# Update lemma for L1
# -------------------

# b is the update's run-time check on s
# the park check of an update depends on the store only through its flags
def rlive_eq(+x: Nat, +e: C.Exp, +s1: C.Store, +s2: C.Store, +h: {C.pf(s1) == C.pf(s2) : C.Flags}) ->
  {C.rlive(s1, x, e) == C.rlive(s2, x, e) : Bool}:
  %Equal.sym(C.Flags, C.pf(s1), C.pf(s2), h) :
    {Bool.and(Bool.not(C.fparked(_, x)), C.flive(_, e)) == C.rlive(s2, x, e) : Bool}
  {==}

# the update passed its check; bl is its park check
def upd_rev2(+ps: C.Procs, +j: Nat, +it: Nat, +op: C.Op, +x: Nat, +e: C.Exp, +s: C.Store, +eq: {C.upd_ok(x, e, s) == True{} : Bool}, bl: Bool, +eql: {C.rlive(s, x, e) == bl : Bool}) ->
  {C.exec(ps, 1n+j, C.SUpd{C.op_inv(op), x, e}, it, True{}, C.gate(bl, C.SParked{}, C.ROk{C.upd(op, s, x, C.eval(e, s))})) == Laws.restored(C.gate(bl, C.SParked{}, C.ROk{C.upd(op, s, x, C.eval(e, s))}), C.ROk{s}) : C.Outcome}:
  match bl:
    case False{}:
      {==}
    case True{}:
      %Equal.sym(Bool, C.upd_ok(x, e, C.upd(op, s, x, C.eval(e, s))), C.upd_ok(x, e, s),
        upd_ok_upd(x, e, op, s, x, C.eval(e, s))) :
        {C.upsel(_, C.op_inv(op), C.upd(op, s, x, C.eval(e, s)), x, e) == C.ROk{s} : C.Outcome}
      %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, eq) :
        {C.upsel(_, C.op_inv(op), C.upd(op, s, x, C.eval(e, s)), x, e) == C.ROk{s} : C.Outcome}
      %Equal.sym(Bool, C.rlive(C.upd(op, s, x, C.eval(e, s)), x, e), C.rlive(s, x, e), rlive_eq(x, e, C.upd(op, s, x, C.eval(e, s)), s, pf_upd(op, s, x, C.eval(e, s)))) :
        {C.gate(_, C.SParked{}, C.ROk{C.upd(C.op_inv(op), C.upd(op, s, x, C.eval(e, s)), x, C.eval(e, C.upd(op, s, x, C.eval(e, s))))}) == C.ROk{s} : C.Outcome}
      %Equal.sym(Bool, C.rlive(s, x, e), True{}, eql) :
        {C.gate(_, C.SParked{}, C.ROk{C.upd(C.op_inv(op), C.upd(op, s, x, C.eval(e, s)), x, C.eval(e, C.upd(op, s, x, C.eval(e, s))))}) == C.ROk{s} : C.Outcome}
      %Equal.sym(Word(32n), C.eval(e, C.upd(op, s, x, C.eval(e, s))), C.eval(e, s),
        eval_upd(op, e, s, x, C.eval(e, s),
          not_true(C.occurs(x, e), and_true_l(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, C.len(s)), C.vars_in(C.len(s), e)), eq)))) :
        {C.ROk{C.upd(C.op_inv(op), C.upd(op, s, x, C.eval(e, s)), x, _)} == C.ROk{s} : C.Outcome}
      Equal.cong(C.Store, C.Outcome, r => C.ROk{r},
        C.upd(C.op_inv(op), C.upd(op, s, x, C.eval(e, s)), x, C.eval(e, s)), s,
        upd_cancel(op, s, x, C.eval(e, s)))

# b is the update's run-time check on s
def upd_rev(+ps: C.Procs, +j: Nat, +it: Nat, +op: C.Op, +x: Nat, +e: C.Exp, +s: C.Store, b: Bool, +eq: {C.upd_ok(x, e, s) == b : Bool}) ->
  {C.exec(ps, 1n+j, C.SUpd{C.op_inv(op), x, e}, it, True{}, C.upsel(b, op, s, x, e)) == Laws.restored(C.upsel(b, op, s, x, e), C.ROk{s}) : C.Outcome}:
  match b:
    case False{}:
      {==}
    case True{}:
      upd_rev2(ps, j, it, op, x, e, s, eq, C.rlive(s, x, e), {==})

# Memory and park lemmas for L1 (v0d)
# -----------------------------------

# the run-time check of an update depends on the store only through its length
def upd_ok_len(+x: Nat, +e: C.Exp, +s1: C.Store, +s2: C.Store, +h: {C.len(s1) == C.len(s2) : Nat}) ->
  {C.upd_ok(x, e, s1) == C.upd_ok(x, e, s2) : Bool}:
  %Equal.sym(Nat, C.len(s1), C.len(s2), h) :
    {Bool.and(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, _), C.vars_in(_, e))) == C.upd_ok(x, e, s2) : Bool}
  {==}

# a passed update check: x does not occur in e, and x exists
def upd_no(+x: Nat, +e: C.Exp, +s: C.Store, +eq: {C.upd_ok(x, e, s) == True{} : Bool}) -> {C.occurs(x, e) == False{} : Bool}:
  not_true(C.occurs(x, e), and_true_l(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, C.len(s)), C.vars_in(C.len(s), e)), eq))

def upd_hx(+x: Nat, +e: C.Exp, +s: C.Store, +eq: {C.upd_ok(x, e, s) == True{} : Bool}) -> {C.lt(x, C.len(s)) == True{} : Bool}:
  and_true_l(C.lt(x, C.len(s)), C.vars_in(C.len(s), e), and_true_r(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, C.len(s)), C.vars_in(C.len(s), e)), eq))

def len_xch(+s: C.Store, +x: Nat, +a: Word(32n)) -> {C.len(C.xch(s, x, a)) == C.len(s) : Nat}:
  Equal.trans(Nat, C.len(C.xch(s, x, a)), C.len(C.vset(s, x, C.mget(s, a))), C.len(s),
    len_mset(C.vset(s, x, C.mget(s, a)), a, C.get(s, x)), len_vset(s, x, C.mget(s, a)))

def pf_xch(+s: C.Store, +x: Nat, +a: Word(32n)) -> {C.pf(C.xch(s, x, a)) == C.pf(s) : C.Flags}:
  Equal.trans(C.Flags, C.pf(C.xch(s, x, a)), C.pf(C.vset(s, x, C.mget(s, a))), C.pf(s),
    pf_mset(C.vset(s, x, C.mget(s, a)), a, C.get(s, x)), pf_vset(s, x, C.mget(s, a)))

def inmem_xch(+s: C.Store, +x: Nat, +a: Word(32n), +b: Word(32n)) -> {C.inmem(C.xch(s, x, a), b) == C.inmem(s, b) : Bool}:
  Equal.trans(Bool, C.inmem(C.xch(s, x, a), b), C.inmem(C.vset(s, x, C.mget(s, a)), b), C.inmem(s, b),
    inmem_mset(C.vset(s, x, C.mget(s, a)), a, C.get(s, x), b), inmem_vset(s, x, C.mget(s, a), b))

def eval_xch(+e: C.Exp, +s: C.Store, +x: Nat, +a: Word(32n), +no: {C.occurs(x, e) == False{} : Bool}) -> {C.eval(e, C.xch(s, x, a)) == C.eval(e, s) : Word(32n)}:
  Equal.trans(Word(32n), C.eval(e, C.xch(s, x, a)), C.eval(e, C.vset(s, x, C.mget(s, a))), C.eval(e, s),
    eval_mset(e, C.vset(s, x, C.mget(s, a)), a, C.get(s, x)), eval_vset(e, s, x, C.mget(s, a), no))

# writing the old word of x back, after a write of x and of memory word a
def vset_back(+s: C.Store, +x: Nat, +a: Word(32n)) ->
  {C.vset(C.xch(s, x, a), x, C.get(s, x)) == C.mset(s, a, C.get(s, x)) : C.Store}:
  Equal.trans(C.Store, C.vset(C.xch(s, x, a), x, C.get(s, x)), C.mset(C.vset(C.vset(s, x, C.mget(s, a)), x, C.get(s, x)), a, C.get(s, x)), C.mset(s, a, C.get(s, x)),
    vset_mset(C.vset(s, x, C.mget(s, a)), x, C.get(s, x), a, C.get(s, x)),
    Equal.trans(C.Store, C.mset(C.vset(C.vset(s, x, C.mget(s, a)), x, C.get(s, x)), a, C.get(s, x)), C.mset(C.vset(s, x, C.get(s, x)), a, C.get(s, x)), C.mset(s, a, C.get(s, x)),
      Equal.cong(C.Store, C.Store, r => C.mset(r, a, C.get(s, x)), C.vset(C.vset(s, x, C.mget(s, a)), x, C.get(s, x)), C.vset(s, x, C.get(s, x)), vset_vset(s, x, C.mget(s, a), C.get(s, x))),
      Equal.cong(C.Store, C.Store, r => C.mset(r, a, C.get(s, x)), C.vset(s, x, C.get(s, x)), s, vset_get(s, x))))

def inmem_vs(+s: C.Store, +x: Nat, +a: Word(32n), +ha: {C.inmem(s, a) == True{} : Bool}) -> {C.inmem(C.vset(s, x, C.mget(s, a)), a) == True{} : Bool}:
  %Equal.sym(Bool, C.inmem(C.vset(s, x, C.mget(s, a)), a), C.inmem(s, a), inmem_vset(s, x, C.mget(s, a), a)) : {_ == True{} : Bool}
  ha

# an exchange undoes itself
def xch_xch(+s: C.Store, +x: Nat, +a: Word(32n), +hx: {C.lt(x, C.len(s)) == True{} : Bool}, +ha: {C.inmem(s, a) == True{} : Bool}) ->
  {C.xch(C.xch(s, x, a), x, a) == s : C.Store}:
  %Equal.sym(Word(32n), C.get(C.xch(s, x, a), x), C.mget(s, a),
    Equal.trans(Word(32n), C.get(C.xch(s, x, a), x), C.get(C.vset(s, x, C.mget(s, a)), x), C.mget(s, a),
      get_mset(C.vset(s, x, C.mget(s, a)), a, C.get(s, x), x), get_vset_same(s, x, C.mget(s, a), hx))) :
    {C.mset(C.vset(C.xch(s, x, a), x, C.mget(C.xch(s, x, a), a)), a, _) == s : C.Store}
  %Equal.sym(Word(32n), C.mget(C.xch(s, x, a), a), C.get(s, x),
    mget_mset_same(C.vset(s, x, C.mget(s, a)), a, C.get(s, x), inmem_vs(s, x, a, ha))) :
    {C.mset(C.vset(C.xch(s, x, a), x, _), a, C.mget(s, a)) == s : C.Store}
  %Equal.sym(C.Store, C.vset(C.xch(s, x, a), x, C.get(s, x)), C.mset(s, a, C.get(s, x)), vset_back(s, x, a)) :
    {C.mset(_, a, C.mget(s, a)) == s : C.Store}
  Equal.trans(C.Store, C.mset(C.mset(s, a, C.get(s, x)), a, C.mget(s, a)), C.mset(s, a, C.mget(s, a)), s,
    mset_mset(s, a, C.get(s, x), C.mget(s, a)), mset_mget(s, a))

# x <=> m[e] after its checks passed; bl is the park check, bb the bounds check
def exch_ok_rev(+ps: C.Procs, +j: Nat, +it: Nat, +x: Nat, +e: C.Exp, +s: C.Store, +eq: {C.upd_ok(x, e, s) == True{} : Bool},
  bl: Bool, +eql: {C.rlive(s, x, e) == bl : Bool}, bb: Bool, +eqb: {C.inmem(s, C.eval(e, s)) == bb : Bool}) ->
  {C.exec(ps, 1n+j, C.SExch{x, e}, it, True{}, C.gate(bl, C.SParked{}, C.gate(bb, C.SMem{}, C.ROk{C.xch(s, x, C.eval(e, s))}))) == Laws.restored(C.gate(bl, C.SParked{}, C.gate(bb, C.SMem{}, C.ROk{C.xch(s, x, C.eval(e, s))})), C.ROk{s}) : C.Outcome}:
  match bl:
    case False{}:
      {==}
    case True{}:
      match bb:
        case False{}:
          {==}
        case True{}:
          %Equal.sym(Bool, C.upd_ok(x, e, C.xch(s, x, C.eval(e, s))), C.upd_ok(x, e, s), upd_ok_len(x, e, C.xch(s, x, C.eval(e, s)), s, len_xch(s, x, C.eval(e, s)))) :
            {C.chk(_, C.gate(C.rlive(C.xch(s, x, C.eval(e, s)), x, e), C.SParked{}, C.mexch(C.xch(s, x, C.eval(e, s)), x, C.eval(e, C.xch(s, x, C.eval(e, s)))))) == C.ROk{s} : C.Outcome}
          %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, eq) :
            {C.chk(_, C.gate(C.rlive(C.xch(s, x, C.eval(e, s)), x, e), C.SParked{}, C.mexch(C.xch(s, x, C.eval(e, s)), x, C.eval(e, C.xch(s, x, C.eval(e, s)))))) == C.ROk{s} : C.Outcome}
          %Equal.sym(Bool, C.rlive(C.xch(s, x, C.eval(e, s)), x, e), C.rlive(s, x, e), rlive_eq(x, e, C.xch(s, x, C.eval(e, s)), s, pf_xch(s, x, C.eval(e, s)))) :
            {C.gate(_, C.SParked{}, C.mexch(C.xch(s, x, C.eval(e, s)), x, C.eval(e, C.xch(s, x, C.eval(e, s))))) == C.ROk{s} : C.Outcome}
          %Equal.sym(Bool, C.rlive(s, x, e), True{}, eql) :
            {C.gate(_, C.SParked{}, C.mexch(C.xch(s, x, C.eval(e, s)), x, C.eval(e, C.xch(s, x, C.eval(e, s))))) == C.ROk{s} : C.Outcome}
          %Equal.sym(Word(32n), C.eval(e, C.xch(s, x, C.eval(e, s))), C.eval(e, s), eval_xch(e, s, x, C.eval(e, s), upd_no(x, e, s, eq))) :
            {C.mexch(C.xch(s, x, C.eval(e, s)), x, _) == C.ROk{s} : C.Outcome}
          %Equal.sym(Bool, C.inmem(C.xch(s, x, C.eval(e, s)), C.eval(e, s)), C.inmem(s, C.eval(e, s)), inmem_xch(s, x, C.eval(e, s), C.eval(e, s))) :
            {C.gate(_, C.SMem{}, C.ROk{C.xch(C.xch(s, x, C.eval(e, s)), x, C.eval(e, s))}) == C.ROk{s} : C.Outcome}
          %Equal.sym(Bool, C.inmem(s, C.eval(e, s)), True{}, eqb) :
            {C.gate(_, C.SMem{}, C.ROk{C.xch(C.xch(s, x, C.eval(e, s)), x, C.eval(e, s))}) == C.ROk{s} : C.Outcome}
          Equal.cong(C.Store, C.Outcome, r => C.ROk{r}, C.xch(C.xch(s, x, C.eval(e, s)), x, C.eval(e, s)), s, xch_xch(s, x, C.eval(e, s), upd_hx(x, e, s, eq), eqb))

# b is the check of x and e on s
def exch_rev(+ps: C.Procs, +j: Nat, +it: Nat, +x: Nat, +e: C.Exp, +s: C.Store, b: Bool, +eq: {C.upd_ok(x, e, s) == b : Bool}) ->
  {C.exec(ps, 1n+j, C.SExch{x, e}, it, True{}, C.chk(b, C.gate(C.rlive(s, x, e), C.SParked{}, C.mexch(s, x, C.eval(e, s))))) == Laws.restored(C.chk(b, C.gate(C.rlive(s, x, e), C.SParked{}, C.mexch(s, x, C.eval(e, s)))), C.ROk{s}) : C.Outcome}:
  match b:
    case False{}:
      {==}
    case True{}:
      exch_ok_rev(ps, j, it, x, e, s, eq, C.rlive(s, x, e), {==}, C.inmem(s, C.eval(e, s)), {==})

# x ^= m[e] after its checks passed
def mxor_ok_rev(+ps: C.Procs, +j: Nat, +it: Nat, +x: Nat, +e: C.Exp, +s: C.Store, +eq: {C.upd_ok(x, e, s) == True{} : Bool},
  bl: Bool, +eql: {C.rlive(s, x, e) == bl : Bool}, bb: Bool, +eqb: {C.inmem(s, C.eval(e, s)) == bb : Bool}) ->
  {C.exec(ps, 1n+j, C.SMxor{x, e}, it, True{}, C.gate(bl, C.SParked{}, C.gate(bb, C.SMem{}, C.ROk{C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)))}))) == Laws.restored(C.gate(bl, C.SParked{}, C.gate(bb, C.SMem{}, C.ROk{C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)))})), C.ROk{s}) : C.Outcome}:
  match bl:
    case False{}:
      {==}
    case True{}:
      match bb:
        case False{}:
          {==}
        case True{}:
          %Equal.sym(Bool, C.upd_ok(x, e, C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)))), C.upd_ok(x, e, s), upd_ok_upd(x, e, C.OXor{}, s, x, C.mget(s, C.eval(e, s)))) :
            {C.chk(_, C.gate(C.rlive(C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), x, e), C.SParked{}, C.mmxor(C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), x, C.eval(e, C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))))))) == C.ROk{s} : C.Outcome}
          %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, eq) :
            {C.chk(_, C.gate(C.rlive(C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), x, e), C.SParked{}, C.mmxor(C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), x, C.eval(e, C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))))))) == C.ROk{s} : C.Outcome}
          %Equal.sym(Bool, C.rlive(C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), x, e), C.rlive(s, x, e), rlive_eq(x, e, C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), s, pf_upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))))) :
            {C.gate(_, C.SParked{}, C.mmxor(C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), x, C.eval(e, C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)))))) == C.ROk{s} : C.Outcome}
          %Equal.sym(Bool, C.rlive(s, x, e), True{}, eql) :
            {C.gate(_, C.SParked{}, C.mmxor(C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), x, C.eval(e, C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)))))) == C.ROk{s} : C.Outcome}
          %Equal.sym(Word(32n), C.eval(e, C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)))), C.eval(e, s), eval_upd(C.OXor{}, e, s, x, C.mget(s, C.eval(e, s)), upd_no(x, e, s, eq))) :
            {C.mmxor(C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), x, _) == C.ROk{s} : C.Outcome}
          %Equal.sym(Bool, C.inmem(C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), C.eval(e, s)), C.inmem(s, C.eval(e, s)), inmem_upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)), C.eval(e, s))) :
            {C.gate(_, C.SMem{}, C.ROk{C.upd(C.OXor{}, C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), x, C.mget(C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), C.eval(e, s)))}) == C.ROk{s} : C.Outcome}
          %Equal.sym(Bool, C.inmem(s, C.eval(e, s)), True{}, eqb) :
            {C.gate(_, C.SMem{}, C.ROk{C.upd(C.OXor{}, C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), x, C.mget(C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), C.eval(e, s)))}) == C.ROk{s} : C.Outcome}
          %Equal.sym(Word(32n), C.mget(C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), C.eval(e, s)), C.mget(s, C.eval(e, s)), mget_upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)), C.eval(e, s))) :
            {C.ROk{C.upd(C.OXor{}, C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), x, _)} == C.ROk{s} : C.Outcome}
          Equal.cong(C.Store, C.Outcome, r => C.ROk{r}, C.upd(C.OXor{}, C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), x, C.mget(s, C.eval(e, s))), s, upd_cancel(C.OXor{}, s, x, C.mget(s, C.eval(e, s))))

def mxor_rev(+ps: C.Procs, +j: Nat, +it: Nat, +x: Nat, +e: C.Exp, +s: C.Store, b: Bool, +eq: {C.upd_ok(x, e, s) == b : Bool}) ->
  {C.exec(ps, 1n+j, C.SMxor{x, e}, it, True{}, C.chk(b, C.gate(C.rlive(s, x, e), C.SParked{}, C.mmxor(s, x, C.eval(e, s))))) == Laws.restored(C.chk(b, C.gate(C.rlive(s, x, e), C.SParked{}, C.mmxor(s, x, C.eval(e, s)))), C.ROk{s}) : C.Outcome}:
  match b:
    case False{}:
      {==}
    case True{}:
      mxor_ok_rev(ps, j, it, x, e, s, eq, C.rlive(s, x, e), {==}, C.inmem(s, C.eval(e, s)), {==})

# park x; b1 is x's existence check, b2 the flag check, b3 the zero check
def park_rev(+ps: C.Procs, +j: Nat, +it: Nat, +z: Bool, +x: Nat, +s: C.Store, b1: Bool, +e1: {C.lt(x, C.len(s)) == b1 : Bool},
  b2: Bool, +e2: {Bool.not(C.fparked(C.pf(s), x)) == b2 : Bool}, b3: Bool, +e3: {C.zok(z, C.get(s, x)) == b3 : Bool}) ->
  {C.exec(ps, 1n+j, C.SWake{z, x}, it, True{}, C.chk(b1, C.gate(b2, C.SParked{}, C.gate(b3, C.SNull{}, C.ROk{C.park(z, s, x)})))) == Laws.restored(C.chk(b1, C.gate(b2, C.SParked{}, C.gate(b3, C.SNull{}, C.ROk{C.park(z, s, x)}))), C.ROk{s}) : C.Outcome}:
  match b1:
    case False{}:
      {==}
    case True{}:
      match b2:
        case False{}:
          {==}
        case True{}:
          match b3:
            case False{}:
              {==}
            case True{}:
              %Equal.sym(Nat, C.len(C.park(z, s, x)), C.len(s), len_park(z, s, x)) :
                {C.chk(C.lt(x, _), C.gate(C.wflag(z, C.park(z, s, x), x), C.SParked{}, C.gate(C.zok(z, C.get(C.park(z, s, x), x)), C.SNull{}, C.ROk{C.wake(z, C.park(z, s, x), x)}))) == C.ROk{s} : C.Outcome}
              %Equal.sym(Bool, C.lt(x, C.len(s)), True{}, e1) :
                {C.chk(_, C.gate(C.wflag(z, C.park(z, s, x), x), C.SParked{}, C.gate(C.zok(z, C.get(C.park(z, s, x), x)), C.SNull{}, C.ROk{C.wake(z, C.park(z, s, x), x)}))) == C.ROk{s} : C.Outcome}
              %Equal.sym(Bool, C.wflag(z, C.park(z, s, x), x), True{}, wflag_park(z, s, x, e1, e2)) :
                {C.gate(_, C.SParked{}, C.gate(C.zok(z, C.get(C.park(z, s, x), x)), C.SNull{}, C.ROk{C.wake(z, C.park(z, s, x), x)})) == C.ROk{s} : C.Outcome}
              %Equal.sym(Word(32n), C.get(C.park(z, s, x), x), C.get(s, x), get_park(z, s, x, x)) :
                {C.gate(C.zok(z, _), C.SNull{}, C.ROk{C.wake(z, C.park(z, s, x), x)}) == C.ROk{s} : C.Outcome}
              %Equal.sym(Bool, C.zok(z, C.get(s, x)), True{}, e3) :
                {C.gate(_, C.SNull{}, C.ROk{C.wake(z, C.park(z, s, x), x)}) == C.ROk{s} : C.Outcome}
              Equal.cong(C.Store, C.Outcome, r => C.ROk{r}, C.wake(z, C.park(z, s, x), x), s, wake_park(z, s, x, e2))

# wake x; b1 is x's existence check, b2 the flag check, b3 the zero check
def wake_rev(+ps: C.Procs, +j: Nat, +it: Nat, +z: Bool, +x: Nat, +s: C.Store, b1: Bool, +e1: {C.lt(x, C.len(s)) == b1 : Bool},
  b2: Bool, +e2: {C.wflag(z, s, x) == b2 : Bool}, b3: Bool, +e3: {C.zok(z, C.get(s, x)) == b3 : Bool}) ->
  {C.exec(ps, 1n+j, C.SPark{z, x}, it, True{}, C.chk(b1, C.gate(b2, C.SParked{}, C.gate(b3, C.SNull{}, C.ROk{C.wake(z, s, x)})))) == Laws.restored(C.chk(b1, C.gate(b2, C.SParked{}, C.gate(b3, C.SNull{}, C.ROk{C.wake(z, s, x)}))), C.ROk{s}) : C.Outcome}:
  match b1:
    case False{}:
      {==}
    case True{}:
      match b2:
        case False{}:
          {==}
        case True{}:
          match b3:
            case False{}:
              {==}
            case True{}:
              %Equal.sym(Nat, C.len(C.wake(z, s, x)), C.len(s), len_wake(z, s, x)) :
                {C.chk(C.lt(x, _), C.gate(Bool.not(C.fparked(C.pf(C.wake(z, s, x)), x)), C.SParked{}, C.gate(C.zok(z, C.get(C.wake(z, s, x), x)), C.SNull{}, C.ROk{C.park(z, C.wake(z, s, x), x)}))) == C.ROk{s} : C.Outcome}
              %Equal.sym(Bool, C.lt(x, C.len(s)), True{}, e1) :
                {C.chk(_, C.gate(Bool.not(C.fparked(C.pf(C.wake(z, s, x)), x)), C.SParked{}, C.gate(C.zok(z, C.get(C.wake(z, s, x), x)), C.SNull{}, C.ROk{C.park(z, C.wake(z, s, x), x)}))) == C.ROk{s} : C.Outcome}
              %Equal.sym(Bool, Bool.not(C.fparked(C.pf(C.wake(z, s, x)), x)), True{}, live_wake(z, s, x, e2)) :
                {C.gate(_, C.SParked{}, C.gate(C.zok(z, C.get(C.wake(z, s, x), x)), C.SNull{}, C.ROk{C.park(z, C.wake(z, s, x), x)})) == C.ROk{s} : C.Outcome}
              %Equal.sym(Word(32n), C.get(C.wake(z, s, x), x), C.get(s, x), get_wake(z, s, x, x)) :
                {C.gate(C.zok(z, _), C.SNull{}, C.ROk{C.park(z, C.wake(z, s, x), x)}) == C.ROk{s} : C.Outcome}
              %Equal.sym(Bool, C.zok(z, C.get(s, x)), True{}, e3) :
                {C.gate(_, C.SNull{}, C.ROk{C.park(z, C.wake(z, s, x), x)}) == C.ROk{s} : C.Outcome}
              Equal.cong(C.Store, C.Outcome, r => C.ROk{r}, C.park(z, C.wake(z, s, x), x), s, park_wake(z, s, x, e2))

# Horizon lemmas for L1 (v0d)
# ---------------------------

def hfree_lookup(ps: C.Procs, p: Nat, +hp: {C.hfree_procs(ps) == True{} : Bool}) -> {C.hfree(C.lookup(ps, p)) == True{} : Bool}:
  match ps:
    case C.PNil{}:
      {==}
    case C.PCon{h, t}:
      match p:
        case 0n:
          and_true_l(C.hfree(h), C.hfree_procs(t), hp)
        case 1n+q:
          hfree_lookup(t, q, and_true_r(C.hfree(h), C.hfree_procs(t), hp))

def hfree_inv(+c: C.Stmt, +h: {C.hfree(c) == True{} : Bool}) -> {C.hfree(C.inv(c)) == True{} : Bool}:
  match c:
    case C.SSkip{}:
      {==}
    case C.SUpd{op, x, e}:
      {==}
    case C.SSeq{a, b}:
      %Equal.sym(Bool, C.hfree(C.inv(b)), True{}, hfree_inv(b, and_true_r(C.hfree(a), C.hfree(b), h))) :
        {Bool.and(_, C.hfree(C.inv(a))) == True{} : Bool}
      hfree_inv(a, and_true_l(C.hfree(a), C.hfree(b), h))
    case C.SIf{d, t, f, g}:
      %Equal.sym(Bool, C.hfree(C.inv(t)), True{}, hfree_inv(t, and_true_l(C.hfree(t), C.hfree(f), h))) :
        {Bool.and(_, C.hfree(C.inv(f))) == True{} : Bool}
      hfree_inv(f, and_true_r(C.hfree(t), C.hfree(f), h))
    case C.SCall{p}:
      {==}
    case C.SUncall{p}:
      {==}
    case C.SLoop{a, b, r, d}:
      %Equal.sym(Bool, C.hfree(C.inv(b)), True{}, hfree_inv(b, and_true_l(C.hfree(b), C.hfree(r), h))) :
        {Bool.and(_, C.hfree(C.inv(r))) == True{} : Bool}
      hfree_inv(r, and_true_r(C.hfree(b), C.hfree(r), h))
    case C.SExch{x, e}:
      {==}
    case C.SMxor{x, e}:
      {==}
    case C.SPark{z, x}:
      {==}
    case C.SWake{z, x}:
      {==}
    case C.SBurn{x}:
      %h : BD(_, {C.hfree(C.inv(C.SBurn{x})) == True{} : Bool}, Unit)
      Unit{}
    case C.SUnburn{x}:
      %h : BD(_, {C.hfree(C.inv(C.SUnburn{x})) == True{} : Bool}, Unit)
      Unit{}

# Conditional lemmas for L1
# -------------------------

# the true branch finished with s1; bv, bl and bd are the exit assertion's
# read check, park check and value on s1
def if_true_ok(+ps: C.Procs, +j: Nat, +it: Nat, +c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, +s1: C.Store, bv: Bool, bl: Bool, bd: Bool,
  +eqvc: {C.vars_in(C.len(s), c) == True{} : Bool},
  +eqlc: {C.flive(C.pf(s), c) == True{} : Bool},
  +eqc: {C.truth(C.eval(c, s)) == True{} : Bool},
  +eqvd: {C.vars_in(C.len(s1), d) == bv : Bool},
  +eqld: {C.flive(C.pf(s1), d) == bl : Bool},
  +eqd: {C.truth(C.eval(d, s1)) == bd : Bool},
  +ih: {C.exec(ps, 1n+j, C.inv(t), it, True{}, C.ROk{s1}) == C.ROk{s} : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SIf{d, C.inv(t), C.inv(f), c}, it, True{}, C.chk(bv, C.gate(bl, C.SParked{}, C.keep(C.beq(bd, True{}), s1)))) == Laws.restored(C.chk(bv, C.gate(bl, C.SParked{}, C.keep(C.beq(bd, True{}), s1))), C.ROk{s}) : C.Outcome}:
  match bv:
    case False{}:
      {==}
    case True{}:
      match bl:
        case False{}:
          {==}
        case True{}:
          match bd:
            case True{}:
              %Equal.sym(Bool, C.vars_in(C.len(s1), d), True{}, eqvd) :
                {C.chk(_, C.gate(C.flive(C.pf(s1), d), C.SParked{}, C.ifsel(C.truth(C.eval(d, s1)), c, s1, xs => C.exec(ps, 1n+j, C.inv(t), it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, C.inv(f), it, True{}, C.ROk{xs})))) == C.ROk{s} : C.Outcome}
              %Equal.sym(Bool, C.flive(C.pf(s1), d), True{}, eqld) :
                {C.gate(_, C.SParked{}, C.ifsel(C.truth(C.eval(d, s1)), c, s1, xs => C.exec(ps, 1n+j, C.inv(t), it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, C.inv(f), it, True{}, C.ROk{xs}))) == C.ROk{s} : C.Outcome}
              %Equal.sym(Bool, C.truth(C.eval(d, s1)), True{}, eqd) :
                {C.ifsel(_, c, s1, xs => C.exec(ps, 1n+j, C.inv(t), it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, C.inv(f), it, True{}, C.ROk{xs})) == C.ROk{s} : C.Outcome}
              %Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.inv(t), it, True{}, C.ROk{s1}), C.ROk{s}, ih) :
                {C.exit(True{}, c, _) == C.ROk{s} : C.Outcome}
              %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, eqvc) :
                {C.chk(_, C.gate(C.flive(C.pf(s), c), C.SParked{}, C.keep(C.beq(C.truth(C.eval(c, s)), True{}), s))) == C.ROk{s} : C.Outcome}
              %Equal.sym(Bool, C.flive(C.pf(s), c), True{}, eqlc) :
                {C.gate(_, C.SParked{}, C.keep(C.beq(C.truth(C.eval(c, s)), True{}), s)) == C.ROk{s} : C.Outcome}
              %Equal.sym(Bool, C.truth(C.eval(c, s)), True{}, eqc) :
                {C.keep(C.beq(_, True{}), s) == C.ROk{s} : C.Outcome}
              {==}
            case False{}:
              {==}

def if_branch_true(+ps: C.Procs, +j: Nat, +it: Nat, +c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, +r1: C.Outcome,
  +eqvc: {C.vars_in(C.len(s), c) == True{} : Bool},
  +eqlc: {C.flive(C.pf(s), c) == True{} : Bool},
  +eqc: {C.truth(C.eval(c, s)) == True{} : Bool},
  +ih: {C.exec(ps, 1n+j, C.inv(t), it, True{}, r1) == Laws.restored(r1, C.ROk{s}) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SIf{d, C.inv(t), C.inv(f), c}, it, True{}, C.exit(True{}, d, r1)) == Laws.restored(C.exit(True{}, d, r1), C.ROk{s}) : C.Outcome}:
  match r1:
    case C.ROk{s1}:
      if_true_ok(ps, j, it, c, d, t, f, s, s1, C.vars_in(C.len(s1), d), C.flive(C.pf(s1), d), C.truth(C.eval(d, s1)), eqvc, eqlc, eqc, {==}, {==}, {==}, ih)
    case C.RStop{w}:
      {==}

# the false branch finished with s1; bv, bl and bd are the exit assertion's
# read check, park check and value on s1
def if_false_ok(+ps: C.Procs, +j: Nat, +it: Nat, +c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, +s1: C.Store, bv: Bool, bl: Bool, bd: Bool,
  +eqvc: {C.vars_in(C.len(s), c) == True{} : Bool},
  +eqlc: {C.flive(C.pf(s), c) == True{} : Bool},
  +eqc: {C.truth(C.eval(c, s)) == False{} : Bool},
  +eqvd: {C.vars_in(C.len(s1), d) == bv : Bool},
  +eqld: {C.flive(C.pf(s1), d) == bl : Bool},
  +eqd: {C.truth(C.eval(d, s1)) == bd : Bool},
  +ih: {C.exec(ps, 1n+j, C.inv(f), it, True{}, C.ROk{s1}) == C.ROk{s} : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SIf{d, C.inv(t), C.inv(f), c}, it, True{}, C.chk(bv, C.gate(bl, C.SParked{}, C.keep(C.beq(bd, False{}), s1)))) == Laws.restored(C.chk(bv, C.gate(bl, C.SParked{}, C.keep(C.beq(bd, False{}), s1))), C.ROk{s}) : C.Outcome}:
  match bv:
    case False{}:
      {==}
    case True{}:
      match bl:
        case False{}:
          {==}
        case True{}:
          match bd:
            case False{}:
              %Equal.sym(Bool, C.vars_in(C.len(s1), d), True{}, eqvd) :
                {C.chk(_, C.gate(C.flive(C.pf(s1), d), C.SParked{}, C.ifsel(C.truth(C.eval(d, s1)), c, s1, xs => C.exec(ps, 1n+j, C.inv(t), it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, C.inv(f), it, True{}, C.ROk{xs})))) == C.ROk{s} : C.Outcome}
              %Equal.sym(Bool, C.flive(C.pf(s1), d), True{}, eqld) :
                {C.gate(_, C.SParked{}, C.ifsel(C.truth(C.eval(d, s1)), c, s1, xs => C.exec(ps, 1n+j, C.inv(t), it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, C.inv(f), it, True{}, C.ROk{xs}))) == C.ROk{s} : C.Outcome}
              %Equal.sym(Bool, C.truth(C.eval(d, s1)), False{}, eqd) :
                {C.ifsel(_, c, s1, xs => C.exec(ps, 1n+j, C.inv(t), it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, C.inv(f), it, True{}, C.ROk{xs})) == C.ROk{s} : C.Outcome}
              %Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.inv(f), it, True{}, C.ROk{s1}), C.ROk{s}, ih) :
                {C.exit(False{}, c, _) == C.ROk{s} : C.Outcome}
              %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, eqvc) :
                {C.chk(_, C.gate(C.flive(C.pf(s), c), C.SParked{}, C.keep(C.beq(C.truth(C.eval(c, s)), False{}), s))) == C.ROk{s} : C.Outcome}
              %Equal.sym(Bool, C.flive(C.pf(s), c), True{}, eqlc) :
                {C.gate(_, C.SParked{}, C.keep(C.beq(C.truth(C.eval(c, s)), False{}), s)) == C.ROk{s} : C.Outcome}
              %Equal.sym(Bool, C.truth(C.eval(c, s)), False{}, eqc) :
                {C.keep(C.beq(_, False{}), s) == C.ROk{s} : C.Outcome}
              {==}
            case True{}:
              {==}

def if_branch_false(+ps: C.Procs, +j: Nat, +it: Nat, +c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, +r1: C.Outcome,
  +eqvc: {C.vars_in(C.len(s), c) == True{} : Bool},
  +eqlc: {C.flive(C.pf(s), c) == True{} : Bool},
  +eqc: {C.truth(C.eval(c, s)) == False{} : Bool},
  +ih: {C.exec(ps, 1n+j, C.inv(f), it, True{}, r1) == Laws.restored(r1, C.ROk{s}) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SIf{d, C.inv(t), C.inv(f), c}, it, True{}, C.exit(False{}, d, r1)) == Laws.restored(C.exit(False{}, d, r1), C.ROk{s}) : C.Outcome}:
  match r1:
    case C.ROk{s1}:
      if_false_ok(ps, j, it, c, d, t, f, s, s1, C.vars_in(C.len(s1), d), C.flive(C.pf(s1), d), C.truth(C.eval(d, s1)), eqvc, eqlc, eqc, {==}, {==}, {==}, ih)
    case C.RStop{w}:
      {==}

def if_case(+ps: C.Procs, +j: Nat, +it: Nat, +c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, bc: Bool,
  +eqvc: {C.vars_in(C.len(s), c) == True{} : Bool},
  +eqlc: {C.flive(C.pf(s), c) == True{} : Bool},
  +eqc: {C.truth(C.eval(c, s)) == bc : Bool},
  +iht: {C.exec(ps, 1n+j, C.inv(t), it, True{}, C.exec(ps, 1n+j, t, it, True{}, C.ROk{s})) == Laws.restored(C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}), C.ROk{s}) : C.Outcome},
  +ihf: {C.exec(ps, 1n+j, C.inv(f), it, True{}, C.exec(ps, 1n+j, f, it, True{}, C.ROk{s})) == Laws.restored(C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}), C.ROk{s}) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SIf{d, C.inv(t), C.inv(f), c}, it, True{}, C.ifsel(bc, d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})))
    == Laws.restored(C.ifsel(bc, d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})), C.ROk{s}) : C.Outcome}:
  match bc:
    case True{}:
      if_branch_true(ps, j, it, c, d, t, f, s, C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}), eqvc, eqlc, eqc, iht)
    case False{}:
      if_branch_false(ps, j, it, c, d, t, f, s, C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}), eqvc, eqlc, eqc, ihf)

# vc and lc are the entry condition's read and park checks on s
def if_entry(+ps: C.Procs, +j: Nat, +it: Nat, +c: C.Exp, +d: C.Exp, +t: C.Stmt, +f: C.Stmt, +s: C.Store, vc: Bool,
  +eqvc: {C.vars_in(C.len(s), c) == vc : Bool}, lc: Bool, +eqlc: {C.flive(C.pf(s), c) == lc : Bool},
  +iht: {C.exec(ps, 1n+j, C.inv(t), it, True{}, C.exec(ps, 1n+j, t, it, True{}, C.ROk{s})) == Laws.restored(C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}), C.ROk{s}) : C.Outcome},
  +ihf: {C.exec(ps, 1n+j, C.inv(f), it, True{}, C.exec(ps, 1n+j, f, it, True{}, C.ROk{s})) == Laws.restored(C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}), C.ROk{s}) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SIf{d, C.inv(t), C.inv(f), c}, it, True{}, C.chk(vc, C.gate(lc, C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})))))
    == Laws.restored(C.chk(vc, C.gate(lc, C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})))), C.ROk{s}) : C.Outcome}:
  match vc:
    case False{}:
      {==}
    case True{}:
      match lc:
        case False{}:
          {==}
        case True{}:
          if_case(ps, j, it, c, d, t, f, s, C.truth(C.eval(c, s)), eqvc, eqlc, {==}, iht, ihf)

# Call lemmas for L1
# ------------------

# the call's body run gave r; undoing it with uncall
def call_back(+ps: C.Procs, +j: Nat, +it: Nat, +p: Nat, +s: C.Store, +r: C.Outcome,
  +eqp: {C.lt(p, C.plen(ps)) == True{} : Bool},
  +ih: {C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, r) == Laws.restored(r, C.ROk{s}) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SUncall{p}, it, True{}, r) == Laws.restored(r, C.ROk{s}) : C.Outcome}:
  match r:
    case C.ROk{s1}:
      %Equal.sym(Bool, C.lt(p, C.plen(ps)), True{}, eqp) :
        {C.chk(_, C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s1})) == C.ROk{s} : C.Outcome}
      ih
    case C.RStop{w}:
      {==}

def call_case(+ps: C.Procs, +j: Nat, +it: Nat, +p: Nat, +s: C.Store, b: Bool,
  +eqp: {C.lt(p, C.plen(ps)) == b : Bool},
  +ih: {C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.exec(ps, j, C.lookup(ps, p), j, True{}, C.ROk{s})) == Laws.restored(C.exec(ps, j, C.lookup(ps, p), j, True{}, C.ROk{s}), C.ROk{s}) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SUncall{p}, it, True{}, C.chk(b, C.exec(ps, j, C.lookup(ps, p), j, True{}, C.ROk{s}))) == Laws.restored(C.chk(b, C.exec(ps, j, C.lookup(ps, p), j, True{}, C.ROk{s})), C.ROk{s}) : C.Outcome}:
  match b:
    case False{}:
      {==}
    case True{}:
      call_back(ps, j, it, p, s, C.exec(ps, j, C.lookup(ps, p), j, True{}, C.ROk{s}), eqp, ih)

# the uncall's inverse-body run gave r; undoing it with call
def uncall_back(+ps: C.Procs, +j: Nat, +it: Nat, +p: Nat, +s: C.Store, +r: C.Outcome,
  +eqp: {C.lt(p, C.plen(ps)) == True{} : Bool},
  +ih: {C.exec(ps, j, C.lookup(ps, p), j, True{}, r) == Laws.restored(r, C.ROk{s}) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SCall{p}, it, True{}, r) == Laws.restored(r, C.ROk{s}) : C.Outcome}:
  match r:
    case C.ROk{s1}:
      %Equal.sym(Bool, C.lt(p, C.plen(ps)), True{}, eqp) :
        {C.chk(_, C.exec(ps, j, C.lookup(ps, p), j, True{}, C.ROk{s1})) == C.ROk{s} : C.Outcome}
      ih
    case C.RStop{w}:
      {==}

def uncall_case(+ps: C.Procs, +j: Nat, +it: Nat, +p: Nat, +s: C.Store, b: Bool,
  +eqp: {C.lt(p, C.plen(ps)) == b : Bool},
  +ih: {C.exec(ps, j, C.lookup(ps, p), j, True{}, C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s})) == Laws.restored(C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s}), C.ROk{s}) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SCall{p}, it, True{}, C.chk(b, C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s}))) == Laws.restored(C.chk(b, C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s})), C.ROk{s}) : C.Outcome}:
  match b:
    case False{}:
      {==}
    case True{}:
      uncall_back(ps, j, it, p, s, C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s}), eqp, ih)

# Loop lemmas for L1
# ------------------

# is an outcome running?
def isok(o: C.Outcome) -> Bool:
  match o:
    case C.ROk{s}:
      True{}
    case C.RStop{w}:
      False{}

def ostore(o: C.Outcome, d: C.Store) -> C.Store:
  match o:
    case C.ROk{s}:
      s
    case C.RStop{w}:
      d

# a stopped outcome is not a running one
def stop_ok(-T: Type, +w: C.Stop, +y: C.Store, +eq: {C.RStop{w} == C.ROk{y} : C.Outcome}) -> T:
  %Equal.cong(C.Outcome, Bool, o => isok(o), C.RStop{w}, C.ROk{y}, eq) : BD(_, T, Unit)
  Unit{}

def ok_inj(+y0: C.Store, +y: C.Store, +eq: {C.ROk{y0} == C.ROk{y} : C.Outcome}) -> {y0 == y : C.Store}:
  Equal.cong(C.Outcome, C.Store, o => ostore(o, y0), C.ROk{y0}, C.ROk{y}, eq)

def add_succ(J: Nat, +i: Nat) -> {Nat.add(J, 1n+i) == 1n+Nat.add(J, i) : Nat}:
  match J:
    case 0n:
      {==}
    case 1n+p:
      Equal.cong(Nat, Nat, m => 1n+m, Nat.add(p, 1n+i), 1n+Nat.add(p, i), add_succ(p, i))

def chk_b(b: Bool, +r: C.Outcome, +y: C.Store, +eq: {C.chk(b, r) == C.ROk{y} : C.Outcome}) -> {b == True{} : Bool}:
  match b:
    case True{}:
      {==}
    case False{}:
      stop_ok({False{} == True{} : Bool}, C.SCheck{}, y, eq)

def chk_r(b: Bool, +r: C.Outcome, +y: C.Store, +eq: {C.chk(b, r) == C.ROk{y} : C.Outcome}) -> {r == C.ROk{y} : C.Outcome}:
  match b:
    case True{}:
      eq
    case False{}:
      stop_ok({r == C.ROk{y} : C.Outcome}, C.SCheck{}, y, eq)

def pass_b(b: Bool, +r: C.Outcome, +y: C.Store, +eq: {C.pass(b, r) == C.ROk{y} : C.Outcome}) -> {b == True{} : Bool}:
  match b:
    case True{}:
      {==}
    case False{}:
      stop_ok({False{} == True{} : Bool}, C.SAssert{}, y, eq)

def pass_r(b: Bool, +r: C.Outcome, +y: C.Store, +eq: {C.pass(b, r) == C.ROk{y} : C.Outcome}) -> {r == C.ROk{y} : C.Outcome}:
  match b:
    case True{}:
      eq
    case False{}:
      stop_ok({r == C.ROk{y} : C.Outcome}, C.SAssert{}, y, eq)

def gate_b(b: Bool, +w: C.Stop, +r: C.Outcome, +y: C.Store, +eq: {C.gate(b, w, r) == C.ROk{y} : C.Outcome}) -> {b == True{} : Bool}:
  match b:
    case True{}:
      {==}
    case False{}:
      stop_ok({False{} == True{} : Bool}, w, y, eq)

def gate_r(b: Bool, +w: C.Stop, +r: C.Outcome, +y: C.Store, +eq: {C.gate(b, w, r) == C.ROk{y} : C.Outcome}) -> {r == C.ROk{y} : C.Outcome}:
  match b:
    case True{}:
      eq
    case False{}:
      stop_ok({r == C.ROk{y} : C.Outcome}, w, y, eq)

def entry_va(+s: C.Store, +a: C.Exp, +f: Bool, +x: C.Outcome, +y: C.Store, +eq: {C.entry(s, a, f, x) == C.ROk{y} : C.Outcome}) ->
  {C.vars_in(C.len(s), a) == True{} : Bool}:
  chk_b(C.vars_in(C.len(s), a), C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), f), x)), y, eq)

def entry_ha(+s: C.Store, +a: C.Exp, +f: Bool, +x: C.Outcome, +y: C.Store, +eq: {C.entry(s, a, f, x) == C.ROk{y} : C.Outcome}) ->
  {C.beq(C.truth(C.eval(a, s)), f) == True{} : Bool}:
  pass_b(C.beq(C.truth(C.eval(a, s)), f), x, y, gate_r(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), f), x), y, chk_r(C.vars_in(C.len(s), a), C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), f), x)), y, eq)))

def entry_x(+s: C.Store, +a: C.Exp, +f: Bool, +x: C.Outcome, +y: C.Store, +eq: {C.entry(s, a, f, x) == C.ROk{y} : C.Outcome}) ->
  {x == C.ROk{y} : C.Outcome}:
  pass_r(C.beq(C.truth(C.eval(a, s)), f), x, y, gate_r(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), f), x), y, chk_r(C.vars_in(C.len(s), a), C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), f), x)), y, eq)))

def entry_la(+s: C.Store, +a: C.Exp, +f: Bool, +x: C.Outcome, +y: C.Store, +eq: {C.entry(s, a, f, x) == C.ROk{y} : C.Outcome}) ->
  {C.flive(C.pf(s), a) == True{} : Bool}:
  gate_b(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), f), x), y, chk_r(C.vars_in(C.len(s), a), C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), f), x)), y, eq))

# a loop run that finished passed its entry assertion
def loop_va(+ps: C.Procs, +j: Nat, +a: C.Exp, +b: C.Stmt, +r: C.Stmt, +c: C.Exp, i: Nat, +fl: Bool, +s: C.Store, +y: C.Store, +eq: {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, fl, C.ROk{s}) == C.ROk{y} : C.Outcome}) -> {C.vars_in(C.len(s), a) == True{} : Bool}:
  match i:
    case 0n:
      entry_va(s, a, fl, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}}), y, eq)
    case 1n+q:
      entry_va(s, a, fl, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, q, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))), y, eq)

def loop_la(+ps: C.Procs, +j: Nat, +a: C.Exp, +b: C.Stmt, +r: C.Stmt, +c: C.Exp, i: Nat, +fl: Bool, +s: C.Store, +y: C.Store, +eq: {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, fl, C.ROk{s}) == C.ROk{y} : C.Outcome}) -> {C.flive(C.pf(s), a) == True{} : Bool}:
  match i:
    case 0n:
      entry_la(s, a, fl, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}}), y, eq)
    case 1n+q:
      entry_la(s, a, fl, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, q, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))), y, eq)

def loop_ha(+ps: C.Procs, +j: Nat, +a: C.Exp, +b: C.Stmt, +r: C.Stmt, +c: C.Exp, i: Nat, +fl: Bool, +s: C.Store, +y: C.Store, +eq: {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, fl, C.ROk{s}) == C.ROk{y} : C.Outcome}) -> {C.beq(C.truth(C.eval(a, s)), fl) == True{} : Bool}:
  match i:
    case 0n:
      entry_ha(s, a, fl, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}}), y, eq)
    case 1n+q:
      entry_ha(s, a, fl, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, q, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))), y, eq)

# the inverse loop after its body gave x, with budget N
def hstep(+ps: C.Procs, +j: Nat, +a: C.Exp, +b: C.Stmt, +r: C.Stmt, +c: C.Exp, N: Nat, +x: C.Store) -> C.Outcome:
  match N:
    case 0n:
      C.lb(a, C.ROk{x}, ys => C.RStop{C.SFuel{}})
    case 1n+q:
      C.lb(a, C.ROk{x}, ys => C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, q, False{}, C.exec(ps, j, C.inv(r), j, True{}, C.ROk{ys})))

# the iterations a loop run from o leaves unused in a budget of it
def slk2(b: Bool, full: Nat, rest: Nat) -> Nat:
  match b:
    case True{}:
      full
    case False{}:
      rest

def slk(o: C.Outcome, +c: C.Exp, full: Nat, rest: Nat) -> Nat:
  match o:
    case C.ROk{y}:
      slk2(C.truth(C.eval(c, y)), full, rest)
    case C.RStop{w}:
      0n

def slack(+ps: C.Procs, +j: Nat, +b: C.Stmt, +r: C.Stmt, +c: C.Exp, +it: Nat, +o: C.Outcome) -> Nat:
  match it:
    case 0n:
      0n
    case 1n+i:
      match o:
        case C.ROk{s}:
          slk(C.exec(ps, j, b, j, True{}, C.ROk{s}), c, 1n+i, slack(ps, j, b, r, c, i, C.exec(ps, j, r, j, True{}, C.exec(ps, j, b, j, True{}, C.ROk{s}))))
        case C.RStop{w}:
          0n

def g_h(+ps: C.Procs, +j: Nat, +a: C.Exp, +b: C.Stmt, +r: C.Stmt, +c: C.Exp, N: Nat, +fl: Bool, +y0: C.Store, +x: C.Store, +eqb: {C.exec(ps, j, C.inv(b), j, True{}, C.ROk{y0}) == C.ROk{x} : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, N, fl, C.ROk{y0}) == C.entry(y0, c, fl, hstep(ps, j, a, b, r, c, N, x)) : C.Outcome}:
  match N:
    case 0n:
      %Equal.sym(C.Outcome, C.exec(ps, j, C.inv(b), j, True{}, C.ROk{y0}), C.ROk{x}, eqb) :
        {C.entry(y0, c, fl, C.lb(a, _, ys => C.RStop{C.SFuel{}})) == C.entry(y0, c, fl, hstep(ps, j, a, b, r, c, 0n, x)) : C.Outcome}
      {==}
    case 1n+q:
      %Equal.sym(C.Outcome, C.exec(ps, j, C.inv(b), j, True{}, C.ROk{y0}), C.ROk{x}, eqb) :
        {C.entry(y0, c, fl, C.lb(a, _, ys => C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, q, False{}, C.exec(ps, j, C.inv(r), j, True{}, C.ROk{ys})))) == C.entry(y0, c, fl, hstep(ps, j, a, b, r, c, 1n+q, x)) : C.Outcome}
      {==}

def hstep_done(+ps: C.Procs, +j: Nat, +a: C.Exp, +b: C.Stmt, +r: C.Stmt, +c: C.Exp, N: Nat, +x: C.Store, +va: {C.vars_in(C.len(x), a) == True{} : Bool}, +la: {C.flive(C.pf(x), a) == True{} : Bool}, +ha: {C.truth(C.eval(a, x)) == True{} : Bool}) ->
  {hstep(ps, j, a, b, r, c, N, x) == C.ROk{x} : C.Outcome}:
  match N:
    case 0n:
      %Equal.sym(Bool, C.vars_in(C.len(x), a), True{}, va) :
        {C.chk(_, C.gate(C.flive(C.pf(x), a), C.SParked{}, C.csel(C.truth(C.eval(a, x)), x, ys => C.RStop{C.SFuel{}}))) == C.ROk{x} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(x), a), True{}, la) :
        {C.gate(_, C.SParked{}, C.csel(C.truth(C.eval(a, x)), x, ys => C.RStop{C.SFuel{}})) == C.ROk{x} : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(a, x)), True{}, ha) :
        {C.csel(_, x, ys => C.RStop{C.SFuel{}}) == C.ROk{x} : C.Outcome}
      {==}
    case 1n+q:
      %Equal.sym(Bool, C.vars_in(C.len(x), a), True{}, va) :
        {C.chk(_, C.gate(C.flive(C.pf(x), a), C.SParked{}, C.csel(C.truth(C.eval(a, x)), x, ys => C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, q, False{}, C.exec(ps, j, C.inv(r), j, True{}, C.ROk{ys}))))) == C.ROk{x} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(x), a), True{}, la) :
        {C.gate(_, C.SParked{}, C.csel(C.truth(C.eval(a, x)), x, ys => C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, q, False{}, C.exec(ps, j, C.inv(r), j, True{}, C.ROk{ys})))) == C.ROk{x} : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(a, x)), True{}, ha) :
        {C.csel(_, x, ys => C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, q, False{}, C.exec(ps, j, C.inv(r), j, True{}, C.ROk{ys}))) == C.ROk{x} : C.Outcome}
      {==}

# the loop ended after the body gave y0: the inverse loop from y0 runs the
# inverse body back to s and continues as hstep
def lp_done(+ps: C.Procs, +j: Nat, +a: C.Exp, +b: C.Stmt, +r: C.Stmt, +c: C.Exp, N: Nat, +y0: C.Store, +y: C.Store, +s: C.Store,
  +vc: {C.vars_in(C.len(y0), c) == True{} : Bool}, +lc: {C.flive(C.pf(y0), c) == True{} : Bool}, +hc: {C.truth(C.eval(c, y0)) == True{} : Bool},
  +hy: {y0 == y : C.Store}, +ihb: {C.exec(ps, j, C.inv(b), j, True{}, C.ROk{y0}) == C.ROk{s} : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, N, True{}, C.ROk{y}) == hstep(ps, j, a, b, r, c, N, s) : C.Outcome}:
  %hy : {C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, N, True{}, C.ROk{_}) == hstep(ps, j, a, b, r, c, N, s) : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, N, True{}, C.ROk{y0}), C.entry(y0, c, True{}, hstep(ps, j, a, b, r, c, N, s)), g_h(ps, j, a, b, r, c, N, True{}, y0, s, ihb)) :
    {_ == hstep(ps, j, a, b, r, c, N, s) : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(y0), c), True{}, vc) :
    {C.chk(_, C.gate(C.flive(C.pf(y0), c), C.SParked{}, C.pass(C.beq(C.truth(C.eval(c, y0)), True{}), hstep(ps, j, a, b, r, c, N, s)))) == hstep(ps, j, a, b, r, c, N, s) : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(y0), c), True{}, lc) :
    {C.gate(_, C.SParked{}, C.pass(C.beq(C.truth(C.eval(c, y0)), True{}), hstep(ps, j, a, b, r, c, N, s))) == hstep(ps, j, a, b, r, c, N, s) : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, y0)), True{}, hc) :
    {C.pass(C.beq(_, True{}), hstep(ps, j, a, b, r, c, N, s)) == hstep(ps, j, a, b, r, c, N, s) : C.Outcome}
  {==}

def lp_last(+ps: C.Procs, +j: Nat, +a: C.Exp, +b: C.Stmt, +r: C.Stmt, +c: C.Exp, N: Nat, +y0: C.Store, +y: C.Store, +s: C.Store, bc: Bool,
  +hc: {C.truth(C.eval(c, y0)) == bc : Bool}, +vc: {C.vars_in(C.len(y0), c) == True{} : Bool}, +lc: {C.flive(C.pf(y0), c) == True{} : Bool},
  +cs: {C.csel(bc, y0, ys => C.RStop{C.SFuel{}}) == C.ROk{y} : C.Outcome}, +ihb: {C.exec(ps, j, C.inv(b), j, True{}, C.ROk{y0}) == C.ROk{s} : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, N, True{}, C.ROk{y}) == hstep(ps, j, a, b, r, c, N, s) : C.Outcome}:
  match bc:
    case True{}:
      lp_done(ps, j, a, b, r, c, N, y0, y, s, vc, lc, hc, ok_inj(y0, y, cs), ihb)
    case False{}:
      stop_ok({C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, N, True{}, C.ROk{y}) == hstep(ps, j, a, b, r, c, N, s) : C.Outcome}, C.SFuel{}, y, cs)

# the lemma for a budget of 0
def lp0(+ps: C.Procs, +j: Nat, +a: C.Exp, +b: C.Stmt, +r: C.Stmt, +c: C.Exp, +f: Bool, +s: C.Store, +y: C.Store, +J: Nat, +o: C.Outcome,
  +ihb: {C.exec(ps, j, C.inv(b), j, True{}, o) == Laws.restored(o, C.ROk{s}) : C.Outcome},
  +eq: {C.entry(s, a, f, C.lb(c, o, ys => C.RStop{C.SFuel{}})) == C.ROk{y} : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, Nat.add(J, 0n), True{}, C.ROk{y}) == hstep(ps, j, a, b, r, c, Nat.add(J, 0n), s) : C.Outcome}:
  match o:
    case C.ROk{y0}:
      lp_last(ps, j, a, b, r, c, Nat.add(J, 0n), y0, y, s, C.truth(C.eval(c, y0)), {==},
        chk_b(C.vars_in(C.len(y0), c), C.gate(C.flive(C.pf(y0), c), C.SParked{}, C.csel(C.truth(C.eval(c, y0)), y0, ys => C.RStop{C.SFuel{}})), y,
          entry_x(s, a, f, C.lb(c, C.ROk{y0}, ys => C.RStop{C.SFuel{}}), y, eq)),
        gate_b(C.flive(C.pf(y0), c), C.SParked{}, C.csel(C.truth(C.eval(c, y0)), y0, ys => C.RStop{C.SFuel{}}), y, chk_r(C.vars_in(C.len(y0), c), C.gate(C.flive(C.pf(y0), c), C.SParked{}, C.csel(C.truth(C.eval(c, y0)), y0, ys => C.RStop{C.SFuel{}})), y, entry_x(s, a, f, C.lb(c, C.ROk{y0}, ys => C.RStop{C.SFuel{}}), y, eq))),
        gate_r(C.flive(C.pf(y0), c), C.SParked{}, C.csel(C.truth(C.eval(c, y0)), y0, ys => C.RStop{C.SFuel{}}), y, chk_r(C.vars_in(C.len(y0), c), C.gate(C.flive(C.pf(y0), c), C.SParked{}, C.csel(C.truth(C.eval(c, y0)), y0, ys => C.RStop{C.SFuel{}})), y, entry_x(s, a, f, C.lb(c, C.ROk{y0}, ys => C.RStop{C.SFuel{}}), y, eq))),
        ihb)
    case C.RStop{w}:
      stop_ok({C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, Nat.add(J, 0n), True{}, C.ROk{y}) == hstep(ps, j, a, b, r, c, Nat.add(J, 0n), s) : C.Outcome}, w, y, entry_x(s, a, f, C.lb(c, C.RStop{w}, ys => C.RStop{C.SFuel{}}), y, eq))

# a budget of 1+i, the body gave y0, the exit condition failed and r gave o2
def lp1c(+ps: C.Procs, +j: Nat, +a: C.Exp, +b: C.Stmt, +r: C.Stmt, +c: C.Exp, +i: Nat, +s: C.Store, +y: C.Store, +J: Nat, +y0: C.Store, +o2: C.Outcome,
  +hc: {C.truth(C.eval(c, y0)) == False{} : Bool}, +vc: {C.vars_in(C.len(y0), c) == True{} : Bool}, +lc: {C.flive(C.pf(y0), c) == True{} : Bool},
  +ihb: {C.exec(ps, j, C.inv(b), j, True{}, C.ROk{y0}) == C.ROk{s} : C.Outcome},
  +ihr0: {C.exec(ps, j, C.inv(r), j, True{}, o2) == Laws.restored(o2, C.ROk{y0}) : C.Outcome},
  ihrec: @s1:C.Store -> @h:{C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.ROk{s1}) == C.ROk{y} : C.Outcome} -> {C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, Nat.add(1n+J, i), True{}, C.ROk{y}) == hstep(ps, j, a, b, r, c, Nat.add(1n+J, slack(ps, j, b, r, c, i, C.ROk{s1})), s1) : C.Outcome},
  +cs: {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, o2) == C.ROk{y} : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, Nat.add(J, 1n+i), True{}, C.ROk{y}) == hstep(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, o2)), s) : C.Outcome}:
  match o2:
    case C.ROk{s1}:
      %Equal.sym(Nat, Nat.add(J, 1n+i), 1n+Nat.add(J, i), add_succ(J, i)) :
        {C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, _, True{}, C.ROk{y}) == hstep(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), s) : C.Outcome}
      %Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, 1n+Nat.add(J, i), True{}, C.ROk{y}), hstep(ps, j, a, b, r, c, 1n+Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), s1), ihrec(s1, cs)) :
        {_ == hstep(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), s) : C.Outcome}
      %Equal.sym(Bool, C.vars_in(C.len(s1), a), True{}, loop_va(ps, j, a, b, r, c, i, False{}, s1, y, cs)) :
        {C.chk(_, C.gate(C.flive(C.pf(s1), a), C.SParked{}, C.csel(C.truth(C.eval(a, s1)), s1, ys => C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), False{}, C.exec(ps, j, C.inv(r), j, True{}, C.ROk{ys}))))) == hstep(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), s) : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(s1), a), True{}, loop_la(ps, j, a, b, r, c, i, False{}, s1, y, cs)) :
        {C.gate(_, C.SParked{}, C.csel(C.truth(C.eval(a, s1)), s1, ys => C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), False{}, C.exec(ps, j, C.inv(r), j, True{}, C.ROk{ys})))) == hstep(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), s) : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(a, s1)), False{}, beq_eq(C.truth(C.eval(a, s1)), False{}, loop_ha(ps, j, a, b, r, c, i, False{}, s1, y, cs))) :
        {C.csel(_, s1, ys => C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), False{}, C.exec(ps, j, C.inv(r), j, True{}, C.ROk{ys}))) == hstep(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), s) : C.Outcome}
      %Equal.sym(C.Outcome, C.exec(ps, j, C.inv(r), j, True{}, C.ROk{s1}), C.ROk{y0}, ihr0) :
        {C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), False{}, _) == hstep(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), s) : C.Outcome}
      %Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), False{}, C.ROk{y0}), C.entry(y0, c, False{}, hstep(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), s)), g_h(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), False{}, y0, s, ihb)) :
        {_ == hstep(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), s) : C.Outcome}
      %Equal.sym(Bool, C.vars_in(C.len(y0), c), True{}, vc) :
        {C.chk(_, C.gate(C.flive(C.pf(y0), c), C.SParked{}, C.pass(C.beq(C.truth(C.eval(c, y0)), False{}), hstep(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), s)))) == hstep(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), s) : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(y0), c), True{}, lc) :
        {C.gate(_, C.SParked{}, C.pass(C.beq(C.truth(C.eval(c, y0)), False{}), hstep(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), s))) == hstep(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), s) : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(c, y0)), False{}, hc) :
        {C.pass(C.beq(_, False{}), hstep(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), s)) == hstep(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, C.ROk{s1})), s) : C.Outcome}
      {==}
    case C.RStop{w}:
      stop_ok({C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, Nat.add(J, 1n+i), True{}, C.ROk{y}) == hstep(ps, j, a, b, r, c, Nat.add(J, slack(ps, j, b, r, c, i, C.RStop{w})), s) : C.Outcome}, w, y,
        Equal.trans(C.Outcome, C.RStop{w}, C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.RStop{w}), C.ROk{y},
          Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.RStop{w}), C.RStop{w}, stop_stays(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, w)), cs))

def lp1b(+ps: C.Procs, +j: Nat, +a: C.Exp, +b: C.Stmt, +r: C.Stmt, +c: C.Exp, +i: Nat, +s: C.Store, +y: C.Store, +J: Nat, +y0: C.Store, bc: Bool,
  +hc: {C.truth(C.eval(c, y0)) == bc : Bool}, +vc: {C.vars_in(C.len(y0), c) == True{} : Bool}, +lc: {C.flive(C.pf(y0), c) == True{} : Bool},
  +ihb: {C.exec(ps, j, C.inv(b), j, True{}, C.ROk{y0}) == C.ROk{s} : C.Outcome},
  +ihr0: {C.exec(ps, j, C.inv(r), j, True{}, C.exec(ps, j, r, j, True{}, C.ROk{y0})) == Laws.restored(C.exec(ps, j, r, j, True{}, C.ROk{y0}), C.ROk{y0}) : C.Outcome},
  ihrec: @s1:C.Store -> @h:{C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.ROk{s1}) == C.ROk{y} : C.Outcome} -> {C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, Nat.add(1n+J, i), True{}, C.ROk{y}) == hstep(ps, j, a, b, r, c, Nat.add(1n+J, slack(ps, j, b, r, c, i, C.ROk{s1})), s1) : C.Outcome},
  +cs: {C.csel(bc, y0, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))) == C.ROk{y} : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, Nat.add(J, 1n+i), True{}, C.ROk{y}) == hstep(ps, j, a, b, r, c, Nat.add(J, slk2(bc, 1n+i, slack(ps, j, b, r, c, i, C.exec(ps, j, r, j, True{}, C.ROk{y0})))), s) : C.Outcome}:
  match bc:
    case True{}:
      lp_done(ps, j, a, b, r, c, Nat.add(J, 1n+i), y0, y, s, vc, lc, hc, ok_inj(y0, y, cs), ihb)
    case False{}:
      lp1c(ps, j, a, b, r, c, i, s, y, J, y0, C.exec(ps, j, r, j, True{}, C.ROk{y0}), hc, vc, lc, ihb, ihr0, ihrec, cs)

# the lemma for a budget of 1+i
def lp1(+ps: C.Procs, +j: Nat, +a: C.Exp, +b: C.Stmt, +r: C.Stmt, +c: C.Exp, +i: Nat, +f: Bool, +s: C.Store, +y: C.Store, +J: Nat, +o: C.Outcome,
  +ihb: {C.exec(ps, j, C.inv(b), j, True{}, o) == Laws.restored(o, C.ROk{s}) : C.Outcome},
  ihr: @o2:C.Outcome -> {C.exec(ps, j, C.inv(r), j, True{}, C.exec(ps, j, r, j, True{}, o2)) == Laws.restored(C.exec(ps, j, r, j, True{}, o2), o2) : C.Outcome},
  ihrec: @s1:C.Store -> @h:{C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.ROk{s1}) == C.ROk{y} : C.Outcome} -> {C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, Nat.add(1n+J, i), True{}, C.ROk{y}) == hstep(ps, j, a, b, r, c, Nat.add(1n+J, slack(ps, j, b, r, c, i, C.ROk{s1})), s1) : C.Outcome},
  +eq: {C.entry(s, a, f, C.lb(c, o, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))) == C.ROk{y} : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, Nat.add(J, 1n+i), True{}, C.ROk{y}) == hstep(ps, j, a, b, r, c, Nat.add(J, slk(o, c, 1n+i, slack(ps, j, b, r, c, i, C.exec(ps, j, r, j, True{}, o)))), s) : C.Outcome}:
  match o:
    case C.ROk{y0}:
      lp1b(ps, j, a, b, r, c, i, s, y, J, y0, C.truth(C.eval(c, y0)), {==},
        chk_b(C.vars_in(C.len(y0), c), C.gate(C.flive(C.pf(y0), c), C.SParked{}, C.csel(C.truth(C.eval(c, y0)), y0, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))), y,
          entry_x(s, a, f, C.lb(c, C.ROk{y0}, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))), y, eq)),
        gate_b(C.flive(C.pf(y0), c), C.SParked{}, C.csel(C.truth(C.eval(c, y0)), y0, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))), y, chk_r(C.vars_in(C.len(y0), c), C.gate(C.flive(C.pf(y0), c), C.SParked{}, C.csel(C.truth(C.eval(c, y0)), y0, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))), y, entry_x(s, a, f, C.lb(c, C.ROk{y0}, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))), y, eq))),
        ihb, ihr(C.ROk{y0}), ihrec,
        gate_r(C.flive(C.pf(y0), c), C.SParked{}, C.csel(C.truth(C.eval(c, y0)), y0, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))), y, chk_r(C.vars_in(C.len(y0), c), C.gate(C.flive(C.pf(y0), c), C.SParked{}, C.csel(C.truth(C.eval(c, y0)), y0, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))), y, entry_x(s, a, f, C.lb(c, C.ROk{y0}, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))), y, eq))))
    case C.RStop{w}:
      stop_ok({C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, Nat.add(J, 1n+i), True{}, C.ROk{y}) == hstep(ps, j, a, b, r, c, Nat.add(J, slk(C.RStop{w}, c, 1n+i, slack(ps, j, b, r, c, i, C.exec(ps, j, r, j, True{}, C.RStop{w})))), s) : C.Outcome}, w, y,
        entry_x(s, a, f, C.lb(c, C.RStop{w}, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))), y, eq))

# L1 for a loop from a running state, given the lemma for every end state y
def l1_loop(+ps: C.Procs, +j: Nat, +a: C.Exp, +b: C.Stmt, +r: C.Stmt, +c: C.Exp, +it: Nat, +s0: C.Store, +r1: C.Outcome, +eqo: {C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, it, True{}, C.ROk{s0}) == r1 : C.Outcome},
  lem: @y:C.Store -> @h:{C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, it, True{}, C.ROk{s0}) == C.ROk{y} : C.Outcome} ->
    {C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, it, True{}, C.ROk{y}) == hstep(ps, j, a, b, r, c, slack(ps, j, b, r, c, it, C.ROk{s0}), s0) : C.Outcome}) ->
  {C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, it, True{}, r1) == Laws.restored(r1, C.ROk{s0}) : C.Outcome}:
  match r1:
    case C.ROk{y}:
      Equal.trans(C.Outcome, C.exec(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, it, True{}, C.ROk{y}), hstep(ps, j, a, b, r, c, slack(ps, j, b, r, c, it, C.ROk{s0}), s0), C.ROk{s0},
        lem(y, eqo),
        hstep_done(ps, j, a, b, r, c, slack(ps, j, b, r, c, it, C.ROk{s0}), s0, loop_va(ps, j, a, b, r, c, it, True{}, s0, y, eqo), loop_la(ps, j, a, b, r, c, it, True{}, s0, y, eqo),
          beq_eq(C.truth(C.eval(a, s0)), True{}, loop_ha(ps, j, a, b, r, c, it, True{}, s0, y, eqo))))
    case C.RStop{w}:
      stop_stays(ps, 1n+j, C.SLoop{c, C.inv(b), C.inv(r), a}, it, True{}, w)

# The generalized law: mode 0 is L1, mode 1 the loop lemma
# --------------------------------------------------------

def L1T(+ps: C.Procs, +k: Nat, +c: C.Stmt, +it: Nat, +st: C.Outcome) -> Type:
  {C.exec(ps, k, C.inv(c), it, True{}, C.exec(ps, k, c, it, True{}, st)) == Laws.restored(C.exec(ps, k, c, it, True{}, st), st) : C.Outcome}

def LPremC(+ps: C.Procs, +k: Nat, c: C.Stmt, +it: Nat, +f: Bool, +s: C.Store, +y: C.Store) -> Type:
  match c:
    case C.SLoop{a, b, r, cc}:
      {C.exec(ps, 1n+k, C.SLoop{a, b, r, cc}, it, f, C.ROk{s}) == C.ROk{y} : C.Outcome}
    case C.SSkip{}:
      Unit
    case C.SUpd{op, x, e}:
      Unit
    case C.SSeq{a, b}:
      Unit
    case C.SIf{cc, t, f2, d}:
      Unit
    case C.SCall{p}:
      Unit
    case C.SUncall{p}:
      Unit
    case C.SExch{x, e}:
      Unit
    case C.SMxor{x, e}:
      Unit
    case C.SPark{zz, x}:
      Unit
    case C.SWake{zz, x}:
      Unit
    case C.SBurn{x}:
      Unit
    case C.SUnburn{x}:
      Unit

def LConcl(+ps: C.Procs, +k: Nat, c: C.Stmt, +it: Nat, +s: C.Store, +y: C.Store, +J: Nat) -> Type:
  match c:
    case C.SLoop{a, b, r, cc}:
      {C.exec(ps, 1n+k, C.SLoop{cc, C.inv(b), C.inv(r), a}, Nat.add(J, it), True{}, C.ROk{y}) == hstep(ps, k, a, b, r, cc, Nat.add(J, slack(ps, k, b, r, cc, it, C.ROk{s})), s) : C.Outcome}
    case C.SSkip{}:
      Unit
    case C.SUpd{op, x, e}:
      Unit
    case C.SSeq{a, b}:
      Unit
    case C.SIf{cc, t, f, d}:
      Unit
    case C.SCall{p}:
      Unit
    case C.SUncall{p}:
      Unit
    case C.SExch{x, e}:
      Unit
    case C.SMxor{x, e}:
      Unit
    case C.SPark{zz, x}:
      Unit
    case C.SWake{zz, x}:
      Unit
    case C.SBurn{x}:
      Unit
    case C.SUnburn{x}:
      Unit

def ModeOk(m: Nat) -> Data:
  match m:
    case 0n:
      Unit
    case 1n+q:
      {q == 0n : Nat}

def LPrem(+ps: C.Procs, +k: Nat, m: Nat, +c: C.Stmt, +it: Nat, +f: Bool, +s: C.Store, +y: C.Store) -> Type:
  match m:
    case 0n:
      Unit
    case 1n+q:
      LPremC(ps, k, c, it, f, s, y)

def RevT(+ps: C.Procs, +k: Nat, m: Nat, +c: C.Stmt, +it: Nat, +st: C.Outcome, +s: C.Store, +y: C.Store, +J: Nat) -> Type:
  match m:
    case 0n:
      L1T(ps, k, c, it, st)
    case 1n+q:
      LConcl(ps, k, c, it, s, y, J)

def mode_unit(-q: Nat, +hq: {q == 0n : Nat}) -> ModeOk(q):
  %Equal.sym(Nat, q, 0n, hq) : ModeOk(_)
  Unit{}

def prem_unit(+ps: C.Procs, +k: Nat, -q: Nat, +c: C.Stmt, +it: Nat, +hq: {q == 0n : Nat}) -> LPrem(ps, k, q, c, it, False{}, C.StNil{}, C.StNil{}):
  %Equal.sym(Nat, q, 0n, hq) : LPrem(ps, k, _, c, it, False{}, C.StNil{}, C.StNil{})
  Unit{}

def l1_of(+ps: C.Procs, +k: Nat, -q: Nat, +c: C.Stmt, +it: Nat, +st: C.Outcome, +hq: {q == 0n : Nat},
  x: RevT(ps, k, q, c, it, st, C.StNil{}, C.StNil{}, 0n)) -> L1T(ps, k, c, it, st):
  %hq : RevT(ps, k, _, c, it, st, C.StNil{}, C.StNil{}, 0n)
  x

def gen(+ps: C.Procs, +k: Nat, +m: Nat, +c: C.Stmt, +it: Nat, +st: C.Outcome, +f: Bool, +s: C.Store, +y: C.Store, +J: Nat,
  +hq: ModeOk(m), hf: LPrem(ps, k, m, c, it, f, s, y), +hz: {C.hfree(c) == True{} : Bool}, +hp: {C.hfree_procs(ps) == True{} : Bool}) -> RevT(ps, k, m, c, it, st, s, y, J):
  match k:
    case 0n:
      match m:
        case 0n:
          match st:
            case C.ROk{z}:
              {==}
            case C.RStop{w}:
              {==}
        case 1n+q:
          match c:
            case C.SLoop{a, b, r, cc}:
              match it:
                case 0n:
                  lp0(ps, 0n, a, b, r, cc, f, s, y, J, C.exec(ps, 0n, b, 0n, True{}, C.ROk{s}), l1_of(ps, 0n, q, b, 0n, C.ROk{s}, hq, gen(ps, 0n, q, b, 0n, C.ROk{s}, False{}, C.StNil{}, C.StNil{}, 0n, mode_unit(q, hq), prem_unit(ps, 0n, q, b, 0n, hq), and_true_l(C.hfree(b), C.hfree(r), hz), hp)), hf)
                case 1n+i:
                  lp1(ps, 0n, a, b, r, cc, i, f, s, y, J, C.exec(ps, 0n, b, 0n, True{}, C.ROk{s}), l1_of(ps, 0n, q, b, 0n, C.ROk{s}, hq, gen(ps, 0n, q, b, 0n, C.ROk{s}, False{}, C.StNil{}, C.StNil{}, 0n, mode_unit(q, hq), prem_unit(ps, 0n, q, b, 0n, hq), and_true_l(C.hfree(b), C.hfree(r), hz), hp)),
                    +o2 => l1_of(ps, 0n, q, r, 0n, o2, hq, gen(ps, 0n, q, r, 0n, o2, False{}, C.StNil{}, C.StNil{}, 0n, mode_unit(q, hq), prem_unit(ps, 0n, q, r, 0n, hq), and_true_r(C.hfree(b), C.hfree(r), hz), hp)),
                    +s1 => hf1 => gen(ps, 0n, 1n+q, C.SLoop{a, b, r, cc}, i, C.ROk{s1}, False{}, s1, y, 1n+J, hq, hf1, hz, hp),
                    hf)
            case C.SSkip{}:
              Unit{}
            case C.SUpd{op, x, e}:
              Unit{}
            case C.SSeq{a, b}:
              Unit{}
            case C.SIf{cc, t, f2, d}:
              Unit{}
            case C.SCall{p}:
              Unit{}
            case C.SUncall{p}:
              Unit{}
            case C.SExch{x, e}:
              Unit{}
            case C.SMxor{x, e}:
              Unit{}
            case C.SPark{zz, x}:
              Unit{}
            case C.SWake{zz, x}:
              Unit{}
            case C.SBurn{x}:
              Unit{}
            case C.SUnburn{x}:
              Unit{}
    case 1n+j:
      match m:
        case 0n:
          match c:
            case C.SSkip{}:
              match st:
                case C.ROk{z}:
                  {==}
                case C.RStop{w}:
                  {==}
            case C.SUpd{op, x, e}:
              match st:
                case C.ROk{z}:
                  upd_rev(ps, j, it, op, x, e, z, C.upd_ok(x, e, z), {==})
                case C.RStop{w}:
                  {==}
            case C.SSeq{a, b}:
              %Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.inv(b), it, True{}, C.exec(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st))),
                Laws.restored(C.exec(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st)), C.exec(ps, 1n+j, a, it, True{}, st)),
                gen(ps, 1n+j, 0n, b, it, C.exec(ps, 1n+j, a, it, True{}, st), False{}, C.StNil{}, C.StNil{}, 0n, Unit{}, Unit{}, and_true_r(C.hfree(a), C.hfree(b), hz), hp)) :
                {C.exec(ps, 1n+j, C.inv(a), it, True{}, _) == Laws.restored(C.exec(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st)), st) : C.Outcome}
              %Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.inv(a), it, True{}, Laws.restored(C.exec(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st)), C.exec(ps, 1n+j, a, it, True{}, st))),
                Laws.restored(C.exec(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st)), C.exec(ps, 1n+j, C.inv(a), it, True{}, C.exec(ps, 1n+j, a, it, True{}, st))),
                push(ps, 1n+j, it, a, C.exec(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st)), C.exec(ps, 1n+j, a, it, True{}, st))) :
                {_ == Laws.restored(C.exec(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st)), st) : C.Outcome}
              %Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.inv(a), it, True{}, C.exec(ps, 1n+j, a, it, True{}, st)), Laws.restored(C.exec(ps, 1n+j, a, it, True{}, st), st),
                gen(ps, 1n+j, 0n, a, it, st, False{}, C.StNil{}, C.StNil{}, 0n, Unit{}, Unit{}, and_true_l(C.hfree(a), C.hfree(b), hz), hp)) :
                {Laws.restored(C.exec(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st)), _) == Laws.restored(C.exec(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st)), st) : C.Outcome}
              collapse(ps, 1n+j, it, b, C.exec(ps, 1n+j, a, it, True{}, st), st)
            case C.SIf{cc, t, f2, d}:
              match st:
                case C.ROk{z}:
                  if_entry(ps, j, it, cc, d, t, f2, z, C.vars_in(C.len(z), cc), {==}, C.flive(C.pf(z), cc), {==},
                    gen(ps, 1n+j, 0n, t, it, C.ROk{z}, False{}, C.StNil{}, C.StNil{}, 0n, Unit{}, Unit{}, and_true_l(C.hfree(t), C.hfree(f2), hz), hp), gen(ps, 1n+j, 0n, f2, it, C.ROk{z}, False{}, C.StNil{}, C.StNil{}, 0n, Unit{}, Unit{}, and_true_r(C.hfree(t), C.hfree(f2), hz), hp))
                case C.RStop{w}:
                  {==}
            case C.SCall{p}:
              match st:
                case C.ROk{z}:
                  call_case(ps, j, it, p, z, C.lt(p, C.plen(ps)), {==}, gen(ps, j, 0n, C.lookup(ps, p), j, C.ROk{z}, False{}, C.StNil{}, C.StNil{}, 0n, Unit{}, Unit{}, hfree_lookup(ps, p, hp), hp))
                case C.RStop{w}:
                  {==}
            case C.SUncall{p}:
              match st:
                case C.ROk{z}:
                  uncall_case(ps, j, it, p, z, C.lt(p, C.plen(ps)), {==},
                    %inv_inv_lem(C.lookup(ps, p)) :
                      {C.exec(ps, j, _, j, True{}, C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{z})) == Laws.restored(C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{z}), C.ROk{z}) : C.Outcome}
                    gen(ps, j, 0n, C.inv(C.lookup(ps, p)), j, C.ROk{z}, False{}, C.StNil{}, C.StNil{}, 0n, Unit{}, Unit{}, hfree_inv(C.lookup(ps, p), hfree_lookup(ps, p, hp)), hp))
                case C.RStop{w}:
                  {==}
            case C.SLoop{a, b, r, cc}:
              match st:
                case C.ROk{z}:
                  l1_loop(ps, j, a, b, r, cc, it, z, C.exec(ps, 1n+j, C.SLoop{a, b, r, cc}, it, True{}, C.ROk{z}), {==},
                    +yy => hy => gen(ps, j, 1n, C.SLoop{a, b, r, cc}, it, C.ROk{z}, True{}, z, yy, 0n, {==}, hy, hz, hp))
                case C.RStop{w}:
                  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.SLoop{a, b, r, cc}, it, True{}, C.RStop{w}), C.RStop{w}, stop_stays(ps, 1n+j, C.SLoop{a, b, r, cc}, it, True{}, w)) :
                    {C.exec(ps, 1n+j, C.SLoop{cc, C.inv(b), C.inv(r), a}, it, True{}, _) == Laws.restored(_, C.RStop{w}) : C.Outcome}
                  stop_stays(ps, 1n+j, C.SLoop{cc, C.inv(b), C.inv(r), a}, it, True{}, w)
            case C.SExch{x, e}:
              match st:
                case C.ROk{z}:
                  exch_rev(ps, j, it, x, e, z, C.upd_ok(x, e, z), {==})
                case C.RStop{w}:
                  {==}
            case C.SMxor{x, e}:
              match st:
                case C.ROk{z}:
                  mxor_rev(ps, j, it, x, e, z, C.upd_ok(x, e, z), {==})
                case C.RStop{w}:
                  {==}
            case C.SPark{zz, x}:
              match st:
                case C.ROk{z}:
                  park_rev(ps, j, it, zz, x, z, C.lt(x, C.len(z)), {==}, Bool.not(C.fparked(C.pf(z), x)), {==}, C.zok(zz, C.get(z, x)), {==})
                case C.RStop{w}:
                  {==}
            case C.SWake{zz, x}:
              match st:
                case C.ROk{z}:
                  wake_rev(ps, j, it, zz, x, z, C.lt(x, C.len(z)), {==}, C.wflag(zz, z, x), {==}, C.zok(zz, C.get(z, x)), {==})
                case C.RStop{w}:
                  {==}
            case C.SBurn{x}:
              %hz : BD(_, L1T(ps, 1n+j, C.SBurn{x}, it, st), Unit)
              Unit{}
            case C.SUnburn{x}:
              %hz : BD(_, L1T(ps, 1n+j, C.SUnburn{x}, it, st), Unit)
              Unit{}
        case 1n+q:
          match c:
            case C.SLoop{a, b, r, cc}:
              match it:
                case 0n:
                  lp0(ps, 1n+j, a, b, r, cc, f, s, y, J, C.exec(ps, 1n+j, b, 1n+j, True{}, C.ROk{s}), l1_of(ps, 1n+j, q, b, 1n+j, C.ROk{s}, hq, gen(ps, 1n+j, q, b, 1n+j, C.ROk{s}, False{}, C.StNil{}, C.StNil{}, 0n, mode_unit(q, hq), prem_unit(ps, 1n+j, q, b, 1n+j, hq), and_true_l(C.hfree(b), C.hfree(r), hz), hp)), hf)
                case 1n+i:
                  lp1(ps, 1n+j, a, b, r, cc, i, f, s, y, J, C.exec(ps, 1n+j, b, 1n+j, True{}, C.ROk{s}), l1_of(ps, 1n+j, q, b, 1n+j, C.ROk{s}, hq, gen(ps, 1n+j, q, b, 1n+j, C.ROk{s}, False{}, C.StNil{}, C.StNil{}, 0n, mode_unit(q, hq), prem_unit(ps, 1n+j, q, b, 1n+j, hq), and_true_l(C.hfree(b), C.hfree(r), hz), hp)),
                    +o2 => l1_of(ps, 1n+j, q, r, 1n+j, o2, hq, gen(ps, 1n+j, q, r, 1n+j, o2, False{}, C.StNil{}, C.StNil{}, 0n, mode_unit(q, hq), prem_unit(ps, 1n+j, q, r, 1n+j, hq), and_true_r(C.hfree(b), C.hfree(r), hz), hp)),
                    +s1 => hf1 => gen(ps, 1n+j, 1n+q, C.SLoop{a, b, r, cc}, i, C.ROk{s1}, False{}, s1, y, 1n+J, hq, hf1, hz, hp),
                    hf)
            case C.SSkip{}:
              Unit{}
            case C.SUpd{op, x, e}:
              Unit{}
            case C.SSeq{a, b}:
              Unit{}
            case C.SIf{cc, t, f2, d}:
              Unit{}
            case C.SCall{p}:
              Unit{}
            case C.SUncall{p}:
              Unit{}
            case C.SExch{x, e}:
              Unit{}
            case C.SMxor{x, e}:
              Unit{}
            case C.SPark{zz, x}:
              Unit{}
            case C.SWake{zz, x}:
              Unit{}
            case C.SBurn{x}:
              Unit{}
            case C.SUnburn{x}:
              Unit{}

# L1 Reversibility
# ----------------

def Laws.reversible(ps, k, c, it, st, hc, hp):
  gen(ps, k, 0n, c, it, st, False{}, C.StNil{}, C.StNil{}, 0n, Unit{}, Unit{}, hc, hp)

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
    case C.SLoop{a, b, r, d}:
      %Equal.sym(Bool, C.vars_in(n, d), True{},
        and_true_r(C.vars_in(n, a), C.vars_in(n, d), and_true_l(Bool.and(C.vars_in(n, a), C.vars_in(n, d)), Bool.and(C.wf(n, np, b), C.wf(n, np, r)), w))) :
        {Bool.and(Bool.and(_, C.vars_in(n, a)), Bool.and(C.wf(n, np, C.inv(b)), C.wf(n, np, C.inv(r)))) == True{} : Bool}
      %Equal.sym(Bool, C.vars_in(n, a), True{},
        and_true_l(C.vars_in(n, a), C.vars_in(n, d), and_true_l(Bool.and(C.vars_in(n, a), C.vars_in(n, d)), Bool.and(C.wf(n, np, b), C.wf(n, np, r)), w))) :
        {Bool.and(Bool.and(True{}, _), Bool.and(C.wf(n, np, C.inv(b)), C.wf(n, np, C.inv(r)))) == True{} : Bool}
      %Equal.sym(Bool, C.wf(n, np, C.inv(b)), True{},
        Laws.wf_inv(n, np, b, and_true_l(C.wf(n, np, b), C.wf(n, np, r), and_true_r(Bool.and(C.vars_in(n, a), C.vars_in(n, d)), Bool.and(C.wf(n, np, b), C.wf(n, np, r)), w)))) :
        {Bool.and(Bool.and(True{}, True{}), Bool.and(_, C.wf(n, np, C.inv(r)))) == True{} : Bool}
      %Equal.sym(Bool, C.wf(n, np, C.inv(r)), True{},
        Laws.wf_inv(n, np, r, and_true_r(C.wf(n, np, b), C.wf(n, np, r), and_true_r(Bool.and(C.vars_in(n, a), C.vars_in(n, d)), Bool.and(C.wf(n, np, b), C.wf(n, np, r)), w)))) :
        {Bool.and(Bool.and(True{}, True{}), Bool.and(True{}, _)) == True{} : Bool}
      {==}
    case C.SExch{x, e}:
      w
    case C.SMxor{x, e}:
      w
    case C.SPark{z, x}:
      w
    case C.SWake{z, x}:
      w
    case C.SBurn{x}:
      w
    case C.SUnburn{x}:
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

# a gate stops with w or passes r on
def nc_gate(-n: Nat, b: Bool, +w: C.Stop, -r: C.Outcome, +hw: {Laws.nocheck(n, C.RStop{w}) == True{} : Bool}, +h: {Laws.nocheck(n, r) == True{} : Bool}) ->
  {Laws.nocheck(n, C.gate(b, w, r)) == True{} : Bool}:
  match b:
    case True{}:
      h
    case False{}:
      hw

def nc_upd(+n: Nat, +op: C.Op, +x: Nat, +e: C.Exp, +s: C.Store, +ok: {C.same(C.len(s), n) == True{} : Bool},
  +w: {Bool.and(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, n), C.vars_in(n, e))) == True{} : Bool}) ->
  {Laws.nocheck(n, C.upsel(C.upd_ok(x, e, s), op, s, x, e)) == True{} : Bool}:
  %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, upd_ok_wf(n, x, e, s, same_eq(C.len(s), n, ok), w)) :
    {Laws.nocheck(n, C.upsel(_, op, s, x, e)) == True{} : Bool}
  nc_gate(n, C.rlive(s, x, e), C.SParked{}, C.ROk{C.upd(op, s, x, C.eval(e, s))}, {==},
    %Equal.sym(Nat, C.len(C.upd(op, s, x, C.eval(e, s))), C.len(s), len_upd(op, s, x, C.eval(e, s))) :
      {C.same(_, n) == True{} : Bool}
    ok)

def nc_keep(-n: Nat, b: Bool, +s1: C.Store, +h: {C.same(C.len(s1), n) == True{} : Bool}) ->
  {Laws.nocheck(n, C.keep(b, s1)) == True{} : Bool}:
  match b:
    case True{}:
      h
    case False{}:
      {==}

def nc_exit(+n: Nat, +expect: Bool, +d: C.Exp, +r: C.Outcome, +vd: {C.vars_in(n, d) == True{} : Bool},
  +h: {Laws.nocheck(n, r) == True{} : Bool}) ->
  {Laws.nocheck(n, C.exit(expect, d, r)) == True{} : Bool}:
  match r:
    case C.ROk{s1}:
      %Equal.sym(Nat, C.len(s1), n, same_eq(C.len(s1), n, h)) : {Laws.nocheck(n, C.chk(C.vars_in(_, d), C.gate(C.flive(C.pf(s1), d), C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), expect), s1)))) == True{} : Bool}
      %Equal.sym(Bool, C.vars_in(n, d), True{}, vd) :
        {Laws.nocheck(n, C.chk(_, C.gate(C.flive(C.pf(s1), d), C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), expect), s1)))) == True{} : Bool}
      nc_gate(n, C.flive(C.pf(s1), d), C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), expect), s1), {==}, nc_keep(n, C.beq(C.truth(C.eval(d, s1)), expect), s1, h))
    case C.RStop{w}:
      h

# rt and rf run the two branches; ht and hf are their results from s
def nc_ifsel(+n: Nat, bc: Bool, +d: C.Exp, +s: C.Store, rt: C.Store -> C.Outcome, rf: C.Store -> C.Outcome, +vd: {C.vars_in(n, d) == True{} : Bool},
  +ht: {Laws.nocheck(n, rt(s)) == True{} : Bool}, +hf: {Laws.nocheck(n, rf(s)) == True{} : Bool}) ->
  {Laws.nocheck(n, C.ifsel(bc, d, s, rt, rf)) == True{} : Bool}:
  match bc:
    case True{}:
      nc_exit(n, True{}, d, rt(s), vd, ht)
    case False{}:
      nc_exit(n, False{}, d, rf(s), vd, hf)

def nc_if(+n: Nat, +c: C.Exp, +d: C.Exp, +s: C.Store, rt: C.Store -> C.Outcome, rf: C.Store -> C.Outcome,
  +ok: {C.same(C.len(s), n) == True{} : Bool},
  +vc: {C.vars_in(n, c) == True{} : Bool}, +vd: {C.vars_in(n, d) == True{} : Bool},
  +ht: {Laws.nocheck(n, rt(s)) == True{} : Bool}, +hf: {Laws.nocheck(n, rf(s)) == True{} : Bool}) ->
  {Laws.nocheck(n, C.chk(C.vars_in(C.len(s), c), C.gate(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, rt, rf)))) == True{} : Bool}:
  %Equal.sym(Nat, C.len(s), n, same_eq(C.len(s), n, ok)) : {Laws.nocheck(n, C.chk(C.vars_in(_, c), C.gate(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, rt, rf)))) == True{} : Bool}
  %Equal.sym(Bool, C.vars_in(n, c), True{}, vc) :
    {Laws.nocheck(n, C.chk(_, C.gate(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, rt, rf)))) == True{} : Bool}
  nc_gate(n, C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, rt, rf), {==}, nc_ifsel(n, C.truth(C.eval(c, s)), d, s, rt, rf, vd, ht, hf))

def nc_call(+n: Nat, +r: C.Outcome, b: Bool, +eq: {b == True{} : Bool}, +h: {Laws.nocheck(n, r) == True{} : Bool}) ->
  {Laws.nocheck(n, C.chk(b, r)) == True{} : Bool}:
  match b:
    case True{}:
      h
    case False{}:
      %eq : BD(_, {Laws.nocheck(n, C.chk(False{}, r)) == True{} : Bool}, Unit)
      Unit{}

def nc_pass(-n: Nat, b: Bool, +x: C.Outcome, +h: {Laws.nocheck(n, x) == True{} : Bool}) ->
  {Laws.nocheck(n, C.pass(b, x)) == True{} : Bool}:
  match b:
    case True{}:
      h
    case False{}:
      {==}

def nc_entry(+n: Nat, +s: C.Store, +a: C.Exp, +first: Bool, +x: C.Outcome, +ok: {C.same(C.len(s), n) == True{} : Bool},
  +va: {C.vars_in(n, a) == True{} : Bool}, +hx: {Laws.nocheck(n, x) == True{} : Bool}) ->
  {Laws.nocheck(n, C.entry(s, a, first, x)) == True{} : Bool}:
  %Equal.sym(Nat, C.len(s), n, same_eq(C.len(s), n, ok)) :
    {Laws.nocheck(n, C.chk(C.vars_in(_, a), C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), x)))) == True{} : Bool}
  %Equal.sym(Bool, C.vars_in(n, a), True{}, va) :
    {Laws.nocheck(n, C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), x)))) == True{} : Bool}
  nc_gate(n, C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), x), {==}, nc_pass(n, C.beq(C.truth(C.eval(a, s)), first), x, hx))

# k is the loop's continuation; hk gives its result from every store with n
# variables
def nc_csel(-n: Nat, bc: Bool, +y0: C.Store, k: C.Store -> C.Outcome, +h0: {C.same(C.len(y0), n) == True{} : Bool},
  hk: @y:C.Store -> @h:{C.same(C.len(y), n) == True{} : Bool} -> {Laws.nocheck(n, k(y)) == True{} : Bool}) ->
  {Laws.nocheck(n, C.csel(bc, y0, k)) == True{} : Bool}:
  match bc:
    case True{}:
      h0
    case False{}:
      hk(y0, h0)

def nc_lb(+n: Nat, +d: C.Exp, +o: C.Outcome, k: C.Store -> C.Outcome, +vd: {C.vars_in(n, d) == True{} : Bool},
  +ho: {Laws.nocheck(n, o) == True{} : Bool}, hk: @y:C.Store -> @h:{C.same(C.len(y), n) == True{} : Bool} -> {Laws.nocheck(n, k(y)) == True{} : Bool}) ->
  {Laws.nocheck(n, C.lb(d, o, k)) == True{} : Bool}:
  match o:
    case C.ROk{y0}:
      %Equal.sym(Nat, C.len(y0), n, same_eq(C.len(y0), n, ho)) :
        {Laws.nocheck(n, C.chk(C.vars_in(_, d), C.gate(C.flive(C.pf(y0), d), C.SParked{}, C.csel(C.truth(C.eval(d, y0)), y0, k)))) == True{} : Bool}
      %Equal.sym(Bool, C.vars_in(n, d), True{}, vd) :
        {Laws.nocheck(n, C.chk(_, C.gate(C.flive(C.pf(y0), d), C.SParked{}, C.csel(C.truth(C.eval(d, y0)), y0, k)))) == True{} : Bool}
      nc_gate(n, C.flive(C.pf(y0), d), C.SParked{}, C.csel(C.truth(C.eval(d, y0)), y0, k), {==}, nc_csel(n, C.truth(C.eval(d, y0)), y0, k, ho, hk))
    case C.RStop{w}:
      ho

# a wf variable on a store of n variables exists
def lt_len(+n: Nat, +x: Nat, +s: C.Store, +ok: {C.same(C.len(s), n) == True{} : Bool}, +w: {C.lt(x, n) == True{} : Bool}) -> {C.lt(x, C.len(s)) == True{} : Bool}:
  %Equal.sym(Nat, C.len(s), n, same_eq(C.len(s), n, ok)) : {C.lt(x, _) == True{} : Bool}
  w

def same_len(+n: Nat, +s1: C.Store, +s: C.Store, +h: {C.len(s1) == C.len(s) : Nat}, +ok: {C.same(C.len(s), n) == True{} : Bool}) -> {C.same(C.len(s1), n) == True{} : Bool}:
  %Equal.sym(Nat, C.len(s1), C.len(s), h) : {C.same(_, n) == True{} : Bool}
  ok

def Laws.no_check_stop(n, ps, k, c, it, first, st, w, wp, ok):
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
          Laws.no_check_stop(n, ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st), and_true_r(C.wf(n, C.plen(ps), a), C.wf(n, C.plen(ps), b), w), wp,
            Laws.no_check_stop(n, ps, 1n+j, a, it, True{}, st, and_true_l(C.wf(n, C.plen(ps), a), C.wf(n, C.plen(ps), b), w), wp, ok))
        case C.SIf{c, t, f, d}:
          match st:
            case C.ROk{s}:
              nc_if(n, c, d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs}), ok,
                and_true_l(C.vars_in(n, c), C.vars_in(n, d), and_true_l(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, C.plen(ps), t), C.wf(n, C.plen(ps), f)), w)),
                and_true_r(C.vars_in(n, c), C.vars_in(n, d), and_true_l(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, C.plen(ps), t), C.wf(n, C.plen(ps), f)), w)),
                Laws.no_check_stop(n, ps, 1n+j, t, it, True{}, C.ROk{s},
                  and_true_l(C.wf(n, C.plen(ps), t), C.wf(n, C.plen(ps), f), and_true_r(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, C.plen(ps), t), C.wf(n, C.plen(ps), f)), w)), wp, ok),
                Laws.no_check_stop(n, ps, 1n+j, f, it, True{}, C.ROk{s},
                  and_true_r(C.wf(n, C.plen(ps), t), C.wf(n, C.plen(ps), f), and_true_r(Bool.and(C.vars_in(n, c), C.vars_in(n, d)), Bool.and(C.wf(n, C.plen(ps), t), C.wf(n, C.plen(ps), f)), w)), wp, ok))
            case C.RStop{why}:
              ok
        case C.SCall{p}:
          match st:
            case C.ROk{s}:
              nc_call(n, C.exec(ps, j, C.lookup(ps, p), j, True{}, C.ROk{s}), C.lt(p, C.plen(ps)), w,
                Laws.no_check_stop(n, ps, j, C.lookup(ps, p), j, True{}, C.ROk{s}, wf_lookup(n, C.plen(ps), ps, p, wp), wp, ok))
            case C.RStop{why}:
              ok
        case C.SUncall{p}:
          match st:
            case C.ROk{s}:
              nc_call(n, C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s}), C.lt(p, C.plen(ps)), w,
                Laws.no_check_stop(n, ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s},
                  Laws.wf_inv(n, C.plen(ps), C.lookup(ps, p), wf_lookup(n, C.plen(ps), ps, p, wp)), wp, ok))
            case C.RStop{why}:
              ok
        case C.SLoop{a, b, r, d}:
          match it:
            case 0n:
              match st:
                case C.ROk{s}:
                  nc_entry(n, s, a, first, C.lb(d, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}}), ok, and_true_l(C.vars_in(n, a), C.vars_in(n, d), and_true_l(Bool.and(C.vars_in(n, a), C.vars_in(n, d)), Bool.and(C.wf(n, C.plen(ps), b), C.wf(n, C.plen(ps), r)), w)),
                    nc_lb(n, d, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}}, and_true_r(C.vars_in(n, a), C.vars_in(n, d), and_true_l(Bool.and(C.vars_in(n, a), C.vars_in(n, d)), Bool.and(C.wf(n, C.plen(ps), b), C.wf(n, C.plen(ps), r)), w)), Laws.no_check_stop(n, ps, j, b, j, True{}, C.ROk{s}, and_true_l(C.wf(n, C.plen(ps), b), C.wf(n, C.plen(ps), r), and_true_r(Bool.and(C.vars_in(n, a), C.vars_in(n, d)), Bool.and(C.wf(n, C.plen(ps), b), C.wf(n, C.plen(ps), r)), w)), wp, ok), y => h => {==}))
                case C.RStop{why}:
                  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.SLoop{a, b, r, d}, 0n, first, C.RStop{why}), C.RStop{why}, stop_stays(ps, 1n+j, C.SLoop{a, b, r, d}, 0n, first, why)) :
                    {Laws.nocheck(n, _) == True{} : Bool}
                  ok
            case 1n+i:
              match st:
                case C.ROk{s}:
                  nc_entry(n, s, a, first, C.lb(d, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))), ok, and_true_l(C.vars_in(n, a), C.vars_in(n, d), and_true_l(Bool.and(C.vars_in(n, a), C.vars_in(n, d)), Bool.and(C.wf(n, C.plen(ps), b), C.wf(n, C.plen(ps), r)), w)),
                    nc_lb(n, d, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})), and_true_r(C.vars_in(n, a), C.vars_in(n, d), and_true_l(Bool.and(C.vars_in(n, a), C.vars_in(n, d)), Bool.and(C.wf(n, C.plen(ps), b), C.wf(n, C.plen(ps), r)), w)), Laws.no_check_stop(n, ps, j, b, j, True{}, C.ROk{s}, and_true_l(C.wf(n, C.plen(ps), b), C.wf(n, C.plen(ps), r), and_true_r(Bool.and(C.vars_in(n, a), C.vars_in(n, d)), Bool.and(C.wf(n, C.plen(ps), b), C.wf(n, C.plen(ps), r)), w)), wp, ok),
                      +y => h => Laws.no_check_stop(n, ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y}), w, wp, Laws.no_check_stop(n, ps, j, r, j, True{}, C.ROk{y}, and_true_r(C.wf(n, C.plen(ps), b), C.wf(n, C.plen(ps), r), and_true_r(Bool.and(C.vars_in(n, a), C.vars_in(n, d)), Bool.and(C.wf(n, C.plen(ps), b), C.wf(n, C.plen(ps), r)), w)), wp, h))))
                case C.RStop{why}:
                  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, C.SLoop{a, b, r, d}, 1n+i, first, C.RStop{why}), C.RStop{why}, stop_stays(ps, 1n+j, C.SLoop{a, b, r, d}, 1n+i, first, why)) :
                    {Laws.nocheck(n, _) == True{} : Bool}
                  ok
        case C.SExch{x, e}:
          match st:
            case C.ROk{s}:
              nc_call(n, C.gate(C.rlive(s, x, e), C.SParked{}, C.mexch(s, x, C.eval(e, s))), C.upd_ok(x, e, s), upd_ok_wf(n, x, e, s, same_eq(C.len(s), n, ok), w),
                nc_gate(n, C.rlive(s, x, e), C.SParked{}, C.mexch(s, x, C.eval(e, s)), {==},
                  nc_gate(n, C.inmem(s, C.eval(e, s)), C.SMem{}, C.ROk{C.xch(s, x, C.eval(e, s))}, {==}, same_len(n, C.xch(s, x, C.eval(e, s)), s, len_xch(s, x, C.eval(e, s)), ok))))
            case C.RStop{why}:
              ok
        case C.SMxor{x, e}:
          match st:
            case C.ROk{s}:
              nc_call(n, C.gate(C.rlive(s, x, e), C.SParked{}, C.mmxor(s, x, C.eval(e, s))), C.upd_ok(x, e, s), upd_ok_wf(n, x, e, s, same_eq(C.len(s), n, ok), w),
                nc_gate(n, C.rlive(s, x, e), C.SParked{}, C.mmxor(s, x, C.eval(e, s)), {==},
                  nc_gate(n, C.inmem(s, C.eval(e, s)), C.SMem{}, C.ROk{C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)))}, {==}, same_len(n, C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), s, len_upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))), ok))))
            case C.RStop{why}:
              ok
        case C.SPark{z, x}:
          match st:
            case C.ROk{s}:
              nc_call(n, C.gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.park(z, s, x)})), C.lt(x, C.len(s)), lt_len(n, x, s, ok, w),
                nc_gate(n, Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.park(z, s, x)}), {==},
                  nc_gate(n, C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.park(z, s, x)}, {==}, same_len(n, C.park(z, s, x), s, len_park(z, s, x), ok))))
            case C.RStop{why}:
              ok
        case C.SWake{z, x}:
          match st:
            case C.ROk{s}:
              nc_call(n, C.gate(C.wflag(z, s, x), C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.wake(z, s, x)})), C.lt(x, C.len(s)), lt_len(n, x, s, ok, w),
                nc_gate(n, C.wflag(z, s, x), C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.wake(z, s, x)}), {==},
                  nc_gate(n, C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.wake(z, s, x)}, {==}, same_len(n, C.wake(z, s, x), s, len_wake(z, s, x), ok))))
            case C.RStop{why}:
              ok
        case C.SBurn{x}:
          match st:
            case C.ROk{s}:
              nc_call(n, C.gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.ROk{C.vset(s, x, Word.zero(32n))}), C.lt(x, C.len(s)), lt_len(n, x, s, ok, w),
                nc_gate(n, Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.ROk{C.vset(s, x, Word.zero(32n))}, {==},
                  same_len(n, C.vset(s, x, Word.zero(32n)), s, len_vset(s, x, Word.zero(32n)), ok)))
            case C.RStop{why}:
              ok
        case C.SUnburn{x}:
          match st:
            case C.ROk{s}:
              nc_call(n, C.RStop{C.SHorizon{}}, C.lt(x, C.len(s)), lt_len(n, x, s, ok, w), {==})
            case C.RStop{why}:
              ok

# L3 Progress
# -----------

# no parked variable: no read is parked
def fnone_con0(+p: Bool, +t: C.Flags, +h: {Bool.and(Bool.not(p), C.fnone(t)) == True{} : Bool}) -> {p == False{} : Bool}:
  not_true(p, and_true_l(Bool.not(p), C.fnone(t), h))

def fnone_fparked(f: C.Flags, y: Nat, +h: {C.fnone(f) == True{} : Bool}) -> {C.fparked(f, y) == False{} : Bool}:
  match f:
    case C.FNil{}:
      {==}
    case C.FCon{p, t}:
      match y:
        case 0n:
          fnone_con0(p, t, h)
        case 1n+q:
          fnone_fparked(t, q, and_true_r(Bool.not(p), C.fnone(t), h))

def fnone_flive(+f: C.Flags, +e: C.Exp, +h: {C.fnone(f) == True{} : Bool}) -> {C.flive(f, e) == True{} : Bool}:
  match e:
    case C.ELit{v}:
      {==}
    case C.EVar{y}:
      %Equal.sym(Bool, C.fparked(f, y), False{}, fnone_fparked(f, y, h)) : {Bool.not(_) == True{} : Bool}
      {==}
    case C.EAdd{a, b}:
      %Equal.sym(Bool, C.flive(f, a), True{}, fnone_flive(f, a, h)) : {Bool.and(_, C.flive(f, b)) == True{} : Bool}
      fnone_flive(f, b, h)
    case C.ESub{a, b}:
      %Equal.sym(Bool, C.flive(f, a), True{}, fnone_flive(f, a, h)) : {Bool.and(_, C.flive(f, b)) == True{} : Bool}
      fnone_flive(f, b, h)
    case C.EXor{a, b}:
      %Equal.sym(Bool, C.flive(f, a), True{}, fnone_flive(f, a, h)) : {Bool.and(_, C.flive(f, b)) == True{} : Bool}
      fnone_flive(f, b, h)
    case C.EAnd{a, b}:
      %Equal.sym(Bool, C.flive(f, a), True{}, fnone_flive(f, a, h)) : {Bool.and(_, C.flive(f, b)) == True{} : Bool}
      fnone_flive(f, b, h)
    case C.EOr{a, b}:
      %Equal.sym(Bool, C.flive(f, a), True{}, fnone_flive(f, a, h)) : {Bool.and(_, C.flive(f, b)) == True{} : Bool}
      fnone_flive(f, b, h)
    case C.EEq{a, b}:
      %Equal.sym(Bool, C.flive(f, a), True{}, fnone_flive(f, a, h)) : {Bool.and(_, C.flive(f, b)) == True{} : Bool}
      fnone_flive(f, b, h)
    case C.ELt{a, b}:
      %Equal.sym(Bool, C.flive(f, a), True{}, fnone_flive(f, a, h)) : {Bool.and(_, C.flive(f, b)) == True{} : Bool}
      fnone_flive(f, b, h)
    case C.EMul{a, b}:
      %Equal.sym(Bool, C.flive(f, a), True{}, fnone_flive(f, a, h)) : {Bool.and(_, C.flive(f, b)) == True{} : Bool}
      fnone_flive(f, b, h)
    case C.EShlw{a, b}:
      %Equal.sym(Bool, C.flive(f, a), True{}, fnone_flive(f, a, h)) : {Bool.and(_, C.flive(f, b)) == True{} : Bool}
      fnone_flive(f, b, h)
    case C.EShrw{a, b}:
      %Equal.sym(Bool, C.flive(f, a), True{}, fnone_flive(f, a, h)) : {Bool.and(_, C.flive(f, b)) == True{} : Bool}
      fnone_flive(f, b, h)
    case C.ESarw{a, b}:
      %Equal.sym(Bool, C.flive(f, a), True{}, fnone_flive(f, a, h)) : {Bool.and(_, C.flive(f, b)) == True{} : Bool}
      fnone_flive(f, b, h)
    case C.ENot{a}:
      fnone_flive(f, a, h)
    case C.EShl{a, k}:
      fnone_flive(f, a, h)
    case C.EShr{a, k}:
      fnone_flive(f, a, h)

def fnone_rlive(+s: C.Store, +x: Nat, +e: C.Exp, +h: {C.fnone(C.pf(s)) == True{} : Bool}) -> {C.rlive(s, x, e) == True{} : Bool}:
  %Equal.sym(Bool, C.fparked(C.pf(s), x), False{}, fnone_fparked(C.pf(s), x, h)) : {Bool.and(Bool.not(_), C.flive(C.pf(s), e)) == True{} : Bool}
  fnone_flive(C.pf(s), e, h)

def progress_upd(+n: Nat, +op: C.Op, +x: Nat, +e: C.Exp, +s: C.Store, +ok: {C.len(s) == n : Nat},
  +w: {Bool.and(Bool.not(C.occurs(x, e)), Bool.and(C.lt(x, n), C.vars_in(n, e))) == True{} : Bool}, +lv: {C.fnone(C.pf(s)) == True{} : Bool}) ->
  Laws.LenOk(n, C.upsel(C.upd_ok(x, e, s), op, s, x, e)):
  %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, upd_ok_wf(n, x, e, s, ok, w)) :
    Laws.LenOk(n, C.upsel(_, op, s, x, e))
  %Equal.sym(Bool, C.rlive(s, x, e), True{}, fnone_rlive(s, x, e, lv)) :
    Laws.LenOk(n, C.gate(_, C.SParked{}, C.ROk{C.upd(op, s, x, C.eval(e, s))}))
  Equal.trans(Nat, C.len(C.upd(op, s, x, C.eval(e, s))), C.len(s), n, len_upd(op, s, x, C.eval(e, s)), ok)

def progress_burn(+n: Nat, +x: Nat, +s: C.Store, +ok: {C.len(s) == n : Nat}, +w: {C.lt(x, n) == True{} : Bool}, +lv: {C.fnone(C.pf(s)) == True{} : Bool}) ->
  Laws.LenOk(n, C.chk(C.lt(x, C.len(s)), C.gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.ROk{C.vset(s, x, Word.zero(32n))}))):
  %Equal.sym(Nat, C.len(s), n, ok) : Laws.LenOk(n, C.chk(C.lt(x, _), C.gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.ROk{C.vset(s, x, Word.zero(32n))})))
  %Equal.sym(Bool, C.lt(x, n), True{}, w) : Laws.LenOk(n, C.chk(_, C.gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.ROk{C.vset(s, x, Word.zero(32n))})))
  %Equal.sym(Bool, C.fparked(C.pf(s), x), False{}, fnone_fparked(C.pf(s), x, lv)) : Laws.LenOk(n, C.gate(Bool.not(_), C.SParked{}, C.ROk{C.vset(s, x, Word.zero(32n))}))
  Equal.trans(Nat, C.len(C.vset(s, x, Word.zero(32n))), C.len(s), n, len_vset(s, x, Word.zero(32n)), ok)

# straight-line code keeps every variable unparked
def olive_gate(b: Bool, +w: C.Stop, -r: C.Outcome, +h: {Laws.olive(r) == True{} : Bool}) -> {Laws.olive(C.gate(b, w, r)) == True{} : Bool}:
  match b:
    case True{}:
      h
    case False{}:
      {==}

def olive_chk(b: Bool, -r: C.Outcome, +h: {Laws.olive(r) == True{} : Bool}) -> {Laws.olive(C.chk(b, r)) == True{} : Bool}:
  match b:
    case True{}:
      h
    case False{}:
      {==}

def olive_upsel(b: Bool, +op: C.Op, +s: C.Store, +x: Nat, +e: C.Exp, +lv: {C.fnone(C.pf(s)) == True{} : Bool}) -> {Laws.olive(C.upsel(b, op, s, x, e)) == True{} : Bool}:
  match b:
    case True{}:
      olive_gate(C.rlive(s, x, e), C.SParked{}, C.ROk{C.upd(op, s, x, C.eval(e, s))},
        %Equal.sym(C.Flags, C.pf(C.upd(op, s, x, C.eval(e, s))), C.pf(s), pf_upd(op, s, x, C.eval(e, s))) : {C.fnone(_) == True{} : Bool}
        lv)
    case False{}:
      {==}

def olive_burn(+x: Nat, +s: C.Store, +lv: {C.fnone(C.pf(s)) == True{} : Bool}) ->
  {Laws.olive(C.chk(C.lt(x, C.len(s)), C.gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.ROk{C.vset(s, x, Word.zero(32n))}))) == True{} : Bool}:
  olive_chk(C.lt(x, C.len(s)), C.gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.ROk{C.vset(s, x, Word.zero(32n))}),
    olive_gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.ROk{C.vset(s, x, Word.zero(32n))},
      %Equal.sym(C.Flags, C.pf(C.vset(s, x, Word.zero(32n))), C.pf(s), pf_vset(s, x, Word.zero(32n))) : {C.fnone(_) == True{} : Bool}
      lv))

def split(-A: Type, -B: Type, -R: Type, p: A & B, k: A -> B -> R) -> R:
  (x, y) = p
  k(x, y)

def first_of(-A: Type, -B: Type, p: A & B) -> A:
  (x, y) = p
  x

# progress, and no variable becomes parked
def prog2(+n: Nat, +np: Nat, +ps: C.Procs, +j: Nat, +c: C.Stmt, +it: Nat, +st: C.Outcome, +w: {C.wf(n, np, c) == True{} : Bool}, sl: Laws.Straight(c), ok: Laws.LenOk(n, st), +lv: {Laws.olive(st) == True{} : Bool}) ->
  Laws.LenOk(n, C.exec(ps, 1n+j, c, it, True{}, st)) & {Laws.olive(C.exec(ps, 1n+j, c, it, True{}, st)) == True{} : Bool}:
  match c:
    case C.SSkip{}:
      (ok, lv)
    case C.SUpd{op, x, e}:
      match st:
        case C.ROk{s}:
          (progress_upd(n, op, x, e, s, ok, w, lv), olive_upsel(C.upd_ok(x, e, s), op, s, x, e, lv))
        case C.RStop{why}:
          match ok:
    case C.SSeq{a, b}:
      (sa, sb) = sl
      split(Laws.LenOk(n, C.exec(ps, 1n+j, a, it, True{}, st)), {Laws.olive(C.exec(ps, 1n+j, a, it, True{}, st)) == True{} : Bool},
        Laws.LenOk(n, C.exec(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st))) & {Laws.olive(C.exec(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st))) == True{} : Bool},
        prog2(n, np, ps, j, a, it, st, and_true_l(C.wf(n, np, a), C.wf(n, np, b), w), sa, ok, lv),
        la => oa => prog2(n, np, ps, j, b, it, C.exec(ps, 1n+j, a, it, True{}, st), and_true_r(C.wf(n, np, a), C.wf(n, np, b), w), sb, la, oa))
    case C.SIf{c, t, f, d}:
      match sl:
    case C.SCall{p}:
      match sl:
    case C.SUncall{p}:
      match sl:
    case C.SLoop{a, b, r, d}:
      match sl:
    case C.SExch{x, e}:
      match sl:
    case C.SMxor{x, e}:
      match sl:
    case C.SPark{z, x}:
      match sl:
    case C.SWake{z, x}:
      match sl:
    case C.SBurn{x}:
      match st:
        case C.ROk{s}:
          (progress_burn(n, x, s, ok, w, lv), olive_burn(x, s, lv))
        case C.RStop{why}:
          match ok:
    case C.SUnburn{x}:
      match sl:

def Laws.progress(n, np, ps, j, c, it, st, w, sl, ok, lv):
  first_of(Laws.LenOk(n, C.exec(ps, 1n+j, c, it, True{}, st)), {Laws.olive(C.exec(ps, 1n+j, c, it, True{}, st)) == True{} : Bool}, prog2(n, np, ps, j, c, it, st, w, sl, ok, lv))

# Fuel monotonicity
# -----------------

# if b did not run out of fuel from r, then r was not out of fuel
def fuel_prefix(+ps: C.Procs, +k: Nat, +b: C.Stmt, +it: Nat, +first: Bool, +r: C.Outcome, +h: {Laws.out_of_fuel(C.exec(ps, k, b, it, first, r)) == False{} : Bool}) ->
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
          %stop_stays(ps, k, b, it, first, C.SFuel{}) : {Laws.out_of_fuel(_) == False{} : Bool}
          h
        case C.SHorizon{}:
          {==}
        case C.SMem{}:
          {==}
        case C.SParked{}:
          {==}
        case C.SNull{}:
          {==}

def lb_prefix(+d: C.Exp, +o: C.Outcome, -k: C.Store -> C.Outcome, +h: {Laws.out_of_fuel(C.lb(d, o, k)) == False{} : Bool}) -> {Laws.out_of_fuel(o) == False{} : Bool}:
  match o:
    case C.ROk{y}:
      {==}
    case C.RStop{w}:
      h

def fuel_absurd(-T: Type, +h: {Laws.out_of_fuel(C.RStop{C.SFuel{}}) == False{} : Bool}) -> T:
  %h : BD(_, Unit, T)
  Unit{}

def oof_move(+x: C.Outcome, +y: C.Outcome, +eq: {x == y : C.Outcome}, +h: {Laws.out_of_fuel(y) == False{} : Bool}) -> {Laws.out_of_fuel(x) == False{} : Bool}:
  %Equal.sym(C.Outcome, x, y, eq) : {Laws.out_of_fuel(_) == False{} : Bool}
  h

def mono_chk(v: Bool, -x1: C.Outcome, -x2: C.Outcome, +nf: {Laws.out_of_fuel(C.chk(v, x2)) == False{} : Bool},
  ih: @h:{Laws.out_of_fuel(x2) == False{} : Bool} -> {x1 == x2 : C.Outcome}) -> {C.chk(v, x1) == C.chk(v, x2) : C.Outcome}:
  match v:
    case True{}:
      ih(nf)
    case False{}:
      {==}

def mono_pass(v: Bool, -x1: C.Outcome, -x2: C.Outcome, +nf: {Laws.out_of_fuel(C.pass(v, x2)) == False{} : Bool},
  ih: @h:{Laws.out_of_fuel(x2) == False{} : Bool} -> {x1 == x2 : C.Outcome}) -> {C.pass(v, x1) == C.pass(v, x2) : C.Outcome}:
  match v:
    case True{}:
      ih(nf)
    case False{}:
      {==}

def mono_gate(v: Bool, +w: C.Stop, -x1: C.Outcome, -x2: C.Outcome, +nf: {Laws.out_of_fuel(C.gate(v, w, x2)) == False{} : Bool},
  ih: @h:{Laws.out_of_fuel(x2) == False{} : Bool} -> {x1 == x2 : C.Outcome}) -> {C.gate(v, w, x1) == C.gate(v, w, x2) : C.Outcome}:
  match v:
    case True{}:
      ih(nf)
    case False{}:
      {==}

# k1 and k2 are a loop's two continuations; hk compares them on every store
def mono_csel(v: Bool, +y0: C.Store, -k1: C.Store -> C.Outcome, -k2: C.Store -> C.Outcome, +nf: {Laws.out_of_fuel(C.csel(v, y0, k2)) == False{} : Bool},
  hk: @y:C.Store -> @h:{Laws.out_of_fuel(k2(y)) == False{} : Bool} -> {k1(y) == k2(y) : C.Outcome}) -> {C.csel(v, y0, k1) == C.csel(v, y0, k2) : C.Outcome}:
  match v:
    case True{}:
      {==}
    case False{}:
      hk(y0, nf)

def mono_lb2(+d: C.Exp, +o: C.Outcome, -k1: C.Store -> C.Outcome, -k2: C.Store -> C.Outcome, +nf: {Laws.out_of_fuel(C.lb(d, o, k2)) == False{} : Bool},
  hk: @y:C.Store -> @h:{Laws.out_of_fuel(k2(y)) == False{} : Bool} -> {k1(y) == k2(y) : C.Outcome}) -> {C.lb(d, o, k1) == C.lb(d, o, k2) : C.Outcome}:
  match o:
    case C.ROk{y0}:
      mono_chk(C.vars_in(C.len(y0), d), C.gate(C.flive(C.pf(y0), d), C.SParked{}, C.csel(C.truth(C.eval(d, y0)), y0, k1)), C.gate(C.flive(C.pf(y0), d), C.SParked{}, C.csel(C.truth(C.eval(d, y0)), y0, k2)), nf,
        +h => mono_gate(C.flive(C.pf(y0), d), C.SParked{}, C.csel(C.truth(C.eval(d, y0)), y0, k1), C.csel(C.truth(C.eval(d, y0)), y0, k2), h,
          +h3 => mono_csel(C.truth(C.eval(d, y0)), y0, k1, k2, h3, hk)))
    case C.RStop{w}:
      {==}

def mono_lb(+d: C.Exp, +o1: C.Outcome, +o2: C.Outcome, -k1: C.Store -> C.Outcome, -k2: C.Store -> C.Outcome, +nf: {Laws.out_of_fuel(C.lb(d, o2, k2)) == False{} : Bool},
  ho: @h:{Laws.out_of_fuel(o2) == False{} : Bool} -> {o1 == o2 : C.Outcome}, hk: @y:C.Store -> @h:{Laws.out_of_fuel(k2(y)) == False{} : Bool} -> {k1(y) == k2(y) : C.Outcome}) -> {C.lb(d, o1, k1) == C.lb(d, o2, k2) : C.Outcome}:
  %Equal.sym(C.Outcome, o1, o2, ho(lb_prefix(d, o2, k2, nf))) : {C.lb(d, _, k1) == C.lb(d, o2, k2) : C.Outcome}
  mono_lb2(d, o2, k1, k2, nf, hk)

def mono_entry(+s: C.Store, +a: C.Exp, +first: Bool, +d: C.Exp, +o1: C.Outcome, +o2: C.Outcome, -k1: C.Store -> C.Outcome, -k2: C.Store -> C.Outcome,
  +nf: {Laws.out_of_fuel(C.entry(s, a, first, C.lb(d, o2, k2))) == False{} : Bool},
  ho: @h:{Laws.out_of_fuel(o2) == False{} : Bool} -> {o1 == o2 : C.Outcome}, hk: @y:C.Store -> @h:{Laws.out_of_fuel(k2(y)) == False{} : Bool} -> {k1(y) == k2(y) : C.Outcome}) ->
  {C.entry(s, a, first, C.lb(d, o1, k1)) == C.entry(s, a, first, C.lb(d, o2, k2)) : C.Outcome}:
  mono_chk(C.vars_in(C.len(s), a), C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(d, o1, k1))), C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(d, o2, k2))), nf,
    +h => mono_gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(d, o1, k1)), C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(d, o2, k2)), h,
      +h3 => mono_pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(d, o1, k1), C.lb(d, o2, k2), h3,
        +h2 => mono_lb(d, o1, o2, k1, k2, h2, ho, hk))))

# one more unit of fuel for a body that runs with budget equal to its fuel
def body_mono(+ps: C.Procs, +j: Nat, +b: C.Stmt, +o: C.Outcome,
  +fm: {C.exec(ps, 1n+j, b, j, True{}, o) == C.exec(ps, j, b, j, True{}, o) : C.Outcome},
  +h: {Laws.out_of_fuel(C.exec(ps, j, b, j, True{}, o)) == False{} : Bool},
  bm: @h2:{Laws.out_of_fuel(C.exec(ps, 1n+j, b, j, True{}, o)) == False{} : Bool} -> {C.exec(ps, 1n+j, b, 1n+j, True{}, o) == C.exec(ps, 1n+j, b, j, True{}, o) : C.Outcome}) ->
  {C.exec(ps, 1n+j, b, 1n+j, True{}, o) == C.exec(ps, j, b, j, True{}, o) : C.Outcome}:
  Equal.trans(C.Outcome, C.exec(ps, 1n+j, b, 1n+j, True{}, o), C.exec(ps, 1n+j, b, j, True{}, o), C.exec(ps, j, b, j, True{}, o),
    bm(oof_move(C.exec(ps, 1n+j, b, j, True{}, o), C.exec(ps, j, b, j, True{}, o), fm, h)), fm)

# a loop's return to its top from the body's store y, with one more unit of
# fuel
def k_mono(+ps: C.Procs, +j: Nat, +a: C.Exp, +b: C.Stmt, +r: C.Stmt, +d: C.Exp, +i: Nat, +y: C.Store,
  +eqr: {C.exec(ps, 1n+j, r, 1n+j, True{}, C.ROk{y}) == C.exec(ps, j, r, j, True{}, C.ROk{y}) : C.Outcome},
  +eqk: {C.exec(ps, 2n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y})) == C.exec(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y})) : C.Outcome}) ->
  {C.exec(ps, 2n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, 1n+j, r, 1n+j, True{}, C.ROk{y})) == C.exec(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y})) : C.Outcome}:
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, r, 1n+j, True{}, C.ROk{y}), C.exec(ps, j, r, j, True{}, C.ROk{y}), eqr) :
    {C.exec(ps, 2n+j, C.SLoop{a, b, r, d}, i, False{}, _) == C.exec(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y})) : C.Outcome}
  eqk

def exit_fuel(expect: Bool, +d: C.Exp, +r: C.Outcome, +h: {Laws.out_of_fuel(C.exit(expect, d, r)) == False{} : Bool}) ->
  {Laws.out_of_fuel(r) == False{} : Bool}:
  match r:
    case C.ROk{s1}:
      {==}
    case C.RStop{w}:
      h

# vc and bc are the entry check and condition; r1, r2 run the branches at
# the lower fuel and q1, q2 at the higher
def if_mono(vc: Bool, lc: Bool, bc: Bool, +d: C.Exp, +s: C.Store, -q1: C.Store -> C.Outcome, -q2: C.Store -> C.Outcome, r1: C.Store -> C.Outcome, r2: C.Store -> C.Outcome,
  +nf: {Laws.out_of_fuel(C.chk(vc, C.gate(lc, C.SParked{}, C.ifsel(bc, d, s, r1, r2)))) == False{} : Bool},
  iht: @h:{Laws.out_of_fuel(r1(s)) == False{} : Bool} -> {q1(s) == r1(s) : C.Outcome},
  ihf: @h:{Laws.out_of_fuel(r2(s)) == False{} : Bool} -> {q2(s) == r2(s) : C.Outcome}) ->
  {C.chk(vc, C.gate(lc, C.SParked{}, C.ifsel(bc, d, s, q1, q2))) == C.chk(vc, C.gate(lc, C.SParked{}, C.ifsel(bc, d, s, r1, r2))) : C.Outcome}:
  match vc:
    case False{}:
      {==}
    case True{}:
      match lc:
        case False{}:
          {==}
        case True{}:
          match bc:
            case True{}:
              %Equal.sym(C.Outcome, q1(s), r1(s), iht(exit_fuel(True{}, d, r1(s), nf))) : {C.exit(True{}, d, _) == C.exit(True{}, d, r1(s)) : C.Outcome}
              {==}
            case False{}:
              %Equal.sym(C.Outcome, q2(s), r2(s), ihf(exit_fuel(False{}, d, r2(s), nf))) : {C.exit(False{}, d, _) == C.exit(False{}, d, r2(s)) : C.Outcome}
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

def Laws.budget_mono(ps, k, c, it, first, st, nf):
  match k:
    case 0n:
      {==}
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
          %Equal.sym(C.Outcome, C.exec(ps, 1n+j, a, 1n+it, True{}, st), C.exec(ps, 1n+j, a, it, True{}, st), Laws.budget_mono(ps, 1n+j, a, it, True{}, st, fuel_prefix(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st), nf))) :
            {C.exec(ps, 1n+j, b, 1n+it, True{}, _) == C.exec(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st)) : C.Outcome}
          Laws.budget_mono(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st), nf)
        case C.SIf{c, t, f, d}:
          match st:
            case C.ROk{s}:
              if_mono(C.vars_in(C.len(s), c), C.flive(C.pf(s), c), C.truth(C.eval(c, s)), d, s,
                xs => C.exec(ps, 1n+j, t, 1n+it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, 1n+it, True{}, C.ROk{xs}),
                xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs}), nf,
                +h => Laws.budget_mono(ps, 1n+j, t, it, True{}, C.ROk{s}, h), +h => Laws.budget_mono(ps, 1n+j, f, it, True{}, C.ROk{s}, h))
            case C.RStop{w}:
              {==}
        case C.SCall{p}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}
        case C.SUncall{p}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}
        case C.SLoop{a, b, r, d}:
          match it:
            case 0n:
              match st:
                case C.ROk{s}:
                  mono_entry(s, a, first, d, C.exec(ps, j, b, j, True{}, C.ROk{s}), C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, d}, 0n, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})), ys => C.RStop{C.SFuel{}}, nf,
                    h => {==}, +y => +h => fuel_absurd({C.exec(ps, 1n+j, C.SLoop{a, b, r, d}, 0n, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y})) == C.RStop{C.SFuel{}} : C.Outcome}, h))
                case C.RStop{w}:
                  {==}
            case 1n+i:
              match st:
                case C.ROk{s}:
                  mono_entry(s, a, first, d, C.exec(ps, j, b, j, True{}, C.ROk{s}), C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, d}, 1n+i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})), nf,
                    h => {==}, +y => +h => Laws.budget_mono(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y}), h))
                case C.RStop{w}:
                  {==}
        case C.SExch{x, e}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}
        case C.SMxor{x, e}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}
        case C.SPark{z, x}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}
        case C.SWake{z, x}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}
        case C.SBurn{x}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}
        case C.SUnburn{x}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}

def Laws.fuel_mono(ps, k, c, it, first, st, nf):
  match k:
    case 0n:
      match st:
        case C.ROk{s}:
          %nf : BD(_, Unit, {C.exec(ps, 1n, c, it, first, C.ROk{s}) == C.exec(ps, 0n, c, it, first, C.ROk{s}) : C.Outcome})
          Unit{}
        case C.RStop{w}:
          stop_stays(ps, 1n, c, it, first, w)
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
          %Equal.sym(C.Outcome, C.exec(ps, 2n+j, a, it, True{}, st), C.exec(ps, 1n+j, a, it, True{}, st), Laws.fuel_mono(ps, 1n+j, a, it, True{}, st, fuel_prefix(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st), nf))) :
            {C.exec(ps, 2n+j, b, it, True{}, _) == C.exec(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st)) : C.Outcome}
          Laws.fuel_mono(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st), nf)
        case C.SIf{c, t, f, d}:
          match st:
            case C.ROk{s}:
              if_mono(C.vars_in(C.len(s), c), C.flive(C.pf(s), c), C.truth(C.eval(c, s)), d, s,
                xs => C.exec(ps, 2n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 2n+j, f, it, True{}, C.ROk{xs}),
                xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs}), nf,
                +h => Laws.fuel_mono(ps, 1n+j, t, it, True{}, C.ROk{s}, h), +h => Laws.fuel_mono(ps, 1n+j, f, it, True{}, C.ROk{s}, h))
            case C.RStop{w}:
              {==}
        case C.SCall{p}:
          match st:
            case C.ROk{s}:
              call_mono(C.lt(p, C.plen(ps)), C.exec(ps, 1n+j, C.lookup(ps, p), 1n+j, True{}, C.ROk{s}), C.exec(ps, j, C.lookup(ps, p), j, True{}, C.ROk{s}), nf,
                +h => body_mono(ps, j, C.lookup(ps, p), C.ROk{s}, Laws.fuel_mono(ps, j, C.lookup(ps, p), j, True{}, C.ROk{s}, h), h, +h2 => Laws.budget_mono(ps, 1n+j, C.lookup(ps, p), j, True{}, C.ROk{s}, h2)))
            case C.RStop{w}:
              {==}
        case C.SUncall{p}:
          match st:
            case C.ROk{s}:
              call_mono(C.lt(p, C.plen(ps)), C.exec(ps, 1n+j, C.inv(C.lookup(ps, p)), 1n+j, True{}, C.ROk{s}), C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s}), nf,
                +h => body_mono(ps, j, C.inv(C.lookup(ps, p)), C.ROk{s}, Laws.fuel_mono(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s}, h), h, +h2 => Laws.budget_mono(ps, 1n+j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s}, h2)))
            case C.RStop{w}:
              {==}
        case C.SLoop{a, b, r, d}:
          match it:
            case 0n:
              match st:
                case C.ROk{s}:
                  mono_entry(s, a, first, d, C.exec(ps, 1n+j, b, 1n+j, True{}, C.ROk{s}), C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}}, ys => C.RStop{C.SFuel{}}, nf,
                    +h => body_mono(ps, j, b, C.ROk{s}, Laws.fuel_mono(ps, j, b, j, True{}, C.ROk{s}, h), h, +h2 => Laws.budget_mono(ps, 1n+j, b, j, True{}, C.ROk{s}, h2)), y => h => {==})
                case C.RStop{w}:
                  {==}
            case 1n+i:
              match st:
                case C.ROk{s}:
                  mono_entry(s, a, first, d, C.exec(ps, 1n+j, b, 1n+j, True{}, C.ROk{s}), C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 2n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, 1n+j, r, 1n+j, True{}, C.ROk{ys})), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})), nf,
                    +h => body_mono(ps, j, b, C.ROk{s}, Laws.fuel_mono(ps, j, b, j, True{}, C.ROk{s}, h), h, +h2 => Laws.budget_mono(ps, 1n+j, b, j, True{}, C.ROk{s}, h2)),
                    +y => +h => k_mono(ps, j, a, b, r, d, i, y,
                      body_mono(ps, j, r, C.ROk{y}, Laws.fuel_mono(ps, j, r, j, True{}, C.ROk{y}, fuel_prefix(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y}), h)), fuel_prefix(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y}), h), +h2 => Laws.budget_mono(ps, 1n+j, r, j, True{}, C.ROk{y}, h2)),
                      Laws.fuel_mono(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y}), h)))
                case C.RStop{w}:
                  {==}
        case C.SExch{x, e}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}
        case C.SMxor{x, e}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}
        case C.SPark{z, x}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}
        case C.SWake{z, x}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}
        case C.SBurn{x}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}
        case C.SUnburn{x}:
          match st:
            case C.ROk{s}:
              {==}
            case C.RStop{w}:
              {==}

# Step and pin laws
# -----------------

def Laws.stop_kept(ps, k, c, it, first, w):
  stop_stays(ps, k, c, it, first, w)

def Laws.fuel_out(ps, c, it, first, s):
  {==}

def Laws.skip_step(ps, j, it, st):
  {==}

def Laws.upd_step(ps, j, it, op, x, e, s, h, hl):
  %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, h) :
    {C.upsel(_, op, s, x, e) == C.ROk{C.upd(op, s, x, C.eval(e, s))} : C.Outcome}
  %Equal.sym(Bool, C.rlive(s, x, e), True{}, hl) :
    {C.gate(_, C.SParked{}, C.ROk{C.upd(op, s, x, C.eval(e, s))}) == C.ROk{C.upd(op, s, x, C.eval(e, s))} : C.Outcome}
  {==}

def Laws.upd_parked(ps, j, it, op, x, e, s, h, hl):
  %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, h) :
    {C.upsel(_, op, s, x, e) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(Bool, C.rlive(s, x, e), False{}, hl) :
    {C.gate(_, C.SParked{}, C.ROk{C.upd(op, s, x, C.eval(e, s))}) == C.RStop{C.SParked{}} : C.Outcome}
  {==}

def Laws.upd_trap(ps, j, it, op, x, e, s, h):
  %Equal.sym(Bool, C.upd_ok(x, e, s), False{}, h) :
    {C.upsel(_, op, s, x, e) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

def Laws.upd_ok_alias(x, s):
  %Equal.sym(Bool, C.same(x, x), True{}, same_refl(x)) :
    {Bool.and(Bool.not(_), Bool.and(C.lt(x, C.len(s)), C.lt(x, C.len(s)))) == False{} : Bool}
  {==}

def Laws.upd_ok_lit(x, v, s):
  and_true_id(C.lt(x, C.len(s)))

def Laws.seq_step(ps, j, it, a, b, st):
  {==}

def Laws.if_step_true(ps, j, it, c, t, f, d, s, s1, vc, lc, hc, ht, vd, ld, hd):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.gate(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})))) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s), c), True{}, lc) :
    {C.gate(_, C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs}))) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), True{}, hc) :
    {C.ifsel(_, d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})) == C.ROk{s1} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}), C.ROk{s1}, ht) :
    {C.exit(True{}, d, _) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(s1), d), True{}, vd) :
    {C.chk(_, C.gate(C.flive(C.pf(s1), d), C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), True{}), s1))) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s1), d), True{}, ld) :
    {C.gate(_, C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), True{}), s1)) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(d, s1)), True{}, hd) :
    {C.keep(C.beq(_, True{}), s1) == C.ROk{s1} : C.Outcome}
  {==}

def Laws.if_step_false(ps, j, it, c, t, f, d, s, s1, vc, lc, hc, hf, vd, ld, hd):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.gate(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})))) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s), c), True{}, lc) :
    {C.gate(_, C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs}))) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), False{}, hc) :
    {C.ifsel(_, d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})) == C.ROk{s1} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}), C.ROk{s1}, hf) :
    {C.exit(False{}, d, _) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(s1), d), True{}, vd) :
    {C.chk(_, C.gate(C.flive(C.pf(s1), d), C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), False{}), s1))) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s1), d), True{}, ld) :
    {C.gate(_, C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), False{}), s1)) == C.ROk{s1} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(d, s1)), False{}, hd) :
    {C.keep(C.beq(_, False{}), s1) == C.ROk{s1} : C.Outcome}
  {==}

def Laws.if_assert_fail_true(ps, j, it, c, t, f, d, s, s1, vc, lc, hc, ht, vd, ld, hd):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.gate(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})))) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s), c), True{}, lc) :
    {C.gate(_, C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs}))) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), True{}, hc) :
    {C.ifsel(_, d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}), C.ROk{s1}, ht) :
    {C.exit(True{}, d, _) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(s1), d), True{}, vd) :
    {C.chk(_, C.gate(C.flive(C.pf(s1), d), C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), True{}), s1))) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s1), d), True{}, ld) :
    {C.gate(_, C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), True{}), s1)) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(d, s1)), False{}, hd) :
    {C.keep(C.beq(_, True{}), s1) == C.RStop{C.SAssert{}} : C.Outcome}
  {==}

def Laws.if_assert_fail_false(ps, j, it, c, t, f, d, s, s1, vc, lc, hc, hf, vd, ld, hd):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.gate(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})))) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s), c), True{}, lc) :
    {C.gate(_, C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs}))) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), False{}, hc) :
    {C.ifsel(_, d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}), C.ROk{s1}, hf) :
    {C.exit(False{}, d, _) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(s1), d), True{}, vd) :
    {C.chk(_, C.gate(C.flive(C.pf(s1), d), C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), False{}), s1))) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s1), d), True{}, ld) :
    {C.gate(_, C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), False{}), s1)) == C.RStop{C.SAssert{}} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(d, s1)), True{}, hd) :
    {C.keep(C.beq(_, False{}), s1) == C.RStop{C.SAssert{}} : C.Outcome}
  {==}

def Laws.if_stop_true(ps, j, it, c, t, f, d, s, w, vc, lc, hc, ht):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.gate(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})))) == C.RStop{w} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s), c), True{}, lc) :
    {C.gate(_, C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs}))) == C.RStop{w} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), True{}, hc) :
    {C.ifsel(_, d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})) == C.RStop{w} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}), C.RStop{w}, ht) :
    {C.exit(True{}, d, _) == C.RStop{w} : C.Outcome}
  {==}

def Laws.if_stop_false(ps, j, it, c, t, f, d, s, w, vc, lc, hc, hf):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.gate(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})))) == C.RStop{w} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s), c), True{}, lc) :
    {C.gate(_, C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs}))) == C.RStop{w} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), False{}, hc) :
    {C.ifsel(_, d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})) == C.RStop{w} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}), C.RStop{w}, hf) :
    {C.exit(False{}, d, _) == C.RStop{w} : C.Outcome}
  {==}

def Laws.if_exit_check_true(ps, j, it, c, t, f, d, s, s1, vc, lc, hc, ht, vd):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.gate(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})))) == C.RStop{C.SCheck{}} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s), c), True{}, lc) :
    {C.gate(_, C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs}))) == C.RStop{C.SCheck{}} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), True{}, hc) :
    {C.ifsel(_, d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})) == C.RStop{C.SCheck{}} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}), C.ROk{s1}, ht) :
    {C.exit(True{}, d, _) == C.RStop{C.SCheck{}} : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(s1), d), False{}, vd) :
    {C.chk(_, C.gate(C.flive(C.pf(s1), d), C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), True{}), s1))) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

def Laws.if_exit_check_false(ps, j, it, c, t, f, d, s, s1, vc, lc, hc, hf, vd):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.gate(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})))) == C.RStop{C.SCheck{}} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s), c), True{}, lc) :
    {C.gate(_, C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs}))) == C.RStop{C.SCheck{}} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), False{}, hc) :
    {C.ifsel(_, d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})) == C.RStop{C.SCheck{}} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}), C.ROk{s1}, hf) :
    {C.exit(False{}, d, _) == C.RStop{C.SCheck{}} : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(s1), d), False{}, vd) :
    {C.chk(_, C.gate(C.flive(C.pf(s1), d), C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), False{}), s1))) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

def Laws.if_exit_parked_true(ps, j, it, c, t, f, d, s, s1, vc, lc, hc, ht, vd, ld):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.gate(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})))) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s), c), True{}, lc) :
    {C.gate(_, C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs}))) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), True{}, hc) :
    {C.ifsel(_, d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, t, it, True{}, C.ROk{s}), C.ROk{s1}, ht) :
    {C.exit(True{}, d, _) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(s1), d), True{}, vd) :
    {C.chk(_, C.gate(C.flive(C.pf(s1), d), C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), True{}), s1))) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s1), d), False{}, ld) :
    {C.gate(_, C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), True{}), s1)) == C.RStop{C.SParked{}} : C.Outcome}
  {==}

def Laws.if_exit_parked_false(ps, j, it, c, t, f, d, s, s1, vc, lc, hc, hf, vd, ld):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.gate(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})))) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s), c), True{}, lc) :
    {C.gate(_, C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs}))) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, s)), False{}, hc) :
    {C.ifsel(_, d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, 1n+j, f, it, True{}, C.ROk{s}), C.ROk{s1}, hf) :
    {C.exit(False{}, d, _) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(s1), d), True{}, vd) :
    {C.chk(_, C.gate(C.flive(C.pf(s1), d), C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), False{}), s1))) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s1), d), False{}, ld) :
    {C.gate(_, C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), False{}), s1)) == C.RStop{C.SParked{}} : C.Outcome}
  {==}

def Laws.if_check(ps, j, it, c, t, f, d, s, vc):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), False{}, vc) :
    {C.chk(_, C.gate(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})))) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

def Laws.if_parked(ps, j, it, c, t, f, d, s, vc, lc):
  %Equal.sym(Bool, C.vars_in(C.len(s), c), True{}, vc) :
    {C.chk(_, C.gate(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})))) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s), c), False{}, lc) :
    {C.gate(_, C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs}))) == C.RStop{C.SParked{}} : C.Outcome}
  {==}

def Laws.uncall_missing(ps, j, it, p, s, h):
  %Equal.sym(Bool, C.lt(p, C.plen(ps)), False{}, h) :
    {C.chk(_, C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s})) == C.RStop{C.SCheck{}} : C.Outcome}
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

def Laws.get_def(h, t, p, x, z, m):
  ({==}, {==}, {==}, {==}, {==}, {==})

def Laws.len_def(h, t, z, m):
  ({==}, {==}, {==}, {==})

def Laws.apply_def(h, k):
  ({==}, {==}, {==}, {==}, {==})

def Laws.op_inv_def():
  ({==}, {==}, {==}, {==}, {==})

def Laws.upd_def(op, h, t, p, x, k, z, m):
  ({==}, {==}, {==}, {==}, {==}, {==})

def Laws.eval_def(v, x, k, a, b, s):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Laws.occurs_def(x, v, y, k, a, b):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Laws.vars_in_def(n, v, y, k, a, b):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Laws.upd_ok_def(x, e, s):
  {==}

def Laws.plen_def(h, t):
  ({==}, {==})

def Laws.lookup_def(h, t, p, q):
  ({==}, {==}, {==})

def Laws.wf_def(n, np, op, x, p, e, c, d, a, b, z):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Laws.wf_procs_def(n, np, h, t):
  ({==}, {==})

def Laws.inv_def(op, x, p, e, c, d, a, b, z):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def beq_not(f: Bool) -> {C.beq(Bool.not(f), f) == False{} : Bool}:
  match f:
    case True{}:
      {==}
    case False{}:
      {==}

def Laws.loop_check_entry(ps, j, a, b, r, c, it, first, s, va):
  match it:
    case 0n:
      %Equal.sym(Bool, C.vars_in(C.len(s), a), False{}, va) :
        {C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})))) == C.RStop{C.SCheck{}} : C.Outcome}
      {==}
    case 1n+i:
      %Equal.sym(Bool, C.vars_in(C.len(s), a), False{}, va) :
        {C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))))) == C.RStop{C.SCheck{}} : C.Outcome}
      {==}

def Laws.loop_parked_entry(ps, j, a, b, r, c, it, first, s, va, la):
  match it:
    case 0n:
      %Equal.sym(Bool, C.vars_in(C.len(s), a), True{}, va) :
        {C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})))) == C.RStop{C.SParked{}} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(s), a), False{}, la) :
        {C.gate(_, C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}}))) == C.RStop{C.SParked{}} : C.Outcome}
      {==}
    case 1n+i:
      %Equal.sym(Bool, C.vars_in(C.len(s), a), True{}, va) :
        {C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))))) == C.RStop{C.SParked{}} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(s), a), False{}, la) :
        {C.gate(_, C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))))) == C.RStop{C.SParked{}} : C.Outcome}
      {==}

def Laws.loop_assert_entry(ps, j, a, b, r, c, it, first, s, va, la, ha):
  match it:
    case 0n:
      %Equal.sym(Bool, C.vars_in(C.len(s), a), True{}, va) :
        {C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})))) == C.RStop{C.SAssert{}} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(s), a), True{}, la) :
        {C.gate(_, C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}}))) == C.RStop{C.SAssert{}} : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(a, s)), Bool.not(first), ha) :
        {C.pass(C.beq(_, first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})) == C.RStop{C.SAssert{}} : C.Outcome}
      %Equal.sym(Bool, C.beq(Bool.not(first), first), False{}, beq_not(first)) :
        {C.pass(_, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})) == C.RStop{C.SAssert{}} : C.Outcome}
      {==}
    case 1n+i:
      %Equal.sym(Bool, C.vars_in(C.len(s), a), True{}, va) :
        {C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))))) == C.RStop{C.SAssert{}} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(s), a), True{}, la) :
        {C.gate(_, C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))))) == C.RStop{C.SAssert{}} : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(a, s)), Bool.not(first), ha) :
        {C.pass(C.beq(_, first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))) == C.RStop{C.SAssert{}} : C.Outcome}
      %Equal.sym(Bool, C.beq(Bool.not(first), first), False{}, beq_not(first)) :
        {C.pass(_, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))) == C.RStop{C.SAssert{}} : C.Outcome}
      {==}

def Laws.loop_body_stop(ps, j, a, b, r, c, it, first, s, va, la, ha, w, hb):
  match it:
    case 0n:
      %Equal.sym(Bool, C.vars_in(C.len(s), a), True{}, va) :
        {C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})))) == C.RStop{w} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(s), a), True{}, la) :
        {C.gate(_, C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}}))) == C.RStop{w} : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(a, s)), first, ha) :
        {C.pass(C.beq(_, first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})) == C.RStop{w} : C.Outcome}
      %Equal.sym(Bool, C.beq(first, first), True{}, beq_refl(first)) :
        {C.pass(_, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})) == C.RStop{w} : C.Outcome}
      %Equal.sym(C.Outcome, C.exec(ps, j, b, j, True{}, C.ROk{s}), C.RStop{w}, hb) :
        {C.lb(c, _, ys => C.RStop{C.SFuel{}}) == C.RStop{w} : C.Outcome}
      {==}
    case 1n+i:
      %Equal.sym(Bool, C.vars_in(C.len(s), a), True{}, va) :
        {C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))))) == C.RStop{w} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(s), a), True{}, la) :
        {C.gate(_, C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))))) == C.RStop{w} : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(a, s)), first, ha) :
        {C.pass(C.beq(_, first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))) == C.RStop{w} : C.Outcome}
      %Equal.sym(Bool, C.beq(first, first), True{}, beq_refl(first)) :
        {C.pass(_, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))) == C.RStop{w} : C.Outcome}
      %Equal.sym(C.Outcome, C.exec(ps, j, b, j, True{}, C.ROk{s}), C.RStop{w}, hb) :
        {C.lb(c, _, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))) == C.RStop{w} : C.Outcome}
      {==}

def Laws.loop_check_exit(ps, j, a, b, r, c, it, first, s, y, va, la, ha, hb, vc):
  match it:
    case 0n:
      %Equal.sym(Bool, C.vars_in(C.len(s), a), True{}, va) :
        {C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})))) == C.RStop{C.SCheck{}} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(s), a), True{}, la) :
        {C.gate(_, C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}}))) == C.RStop{C.SCheck{}} : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(a, s)), first, ha) :
        {C.pass(C.beq(_, first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})) == C.RStop{C.SCheck{}} : C.Outcome}
      %Equal.sym(Bool, C.beq(first, first), True{}, beq_refl(first)) :
        {C.pass(_, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})) == C.RStop{C.SCheck{}} : C.Outcome}
      %Equal.sym(C.Outcome, C.exec(ps, j, b, j, True{}, C.ROk{s}), C.ROk{y}, hb) :
        {C.lb(c, _, ys => C.RStop{C.SFuel{}}) == C.RStop{C.SCheck{}} : C.Outcome}
      %Equal.sym(Bool, C.vars_in(C.len(y), c), False{}, vc) :
        {C.chk(_, C.gate(C.flive(C.pf(y), c), C.SParked{}, C.csel(C.truth(C.eval(c, y)), y, ys => C.RStop{C.SFuel{}}))) == C.RStop{C.SCheck{}} : C.Outcome}
      {==}
    case 1n+i:
      %Equal.sym(Bool, C.vars_in(C.len(s), a), True{}, va) :
        {C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))))) == C.RStop{C.SCheck{}} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(s), a), True{}, la) :
        {C.gate(_, C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))))) == C.RStop{C.SCheck{}} : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(a, s)), first, ha) :
        {C.pass(C.beq(_, first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))) == C.RStop{C.SCheck{}} : C.Outcome}
      %Equal.sym(Bool, C.beq(first, first), True{}, beq_refl(first)) :
        {C.pass(_, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))) == C.RStop{C.SCheck{}} : C.Outcome}
      %Equal.sym(C.Outcome, C.exec(ps, j, b, j, True{}, C.ROk{s}), C.ROk{y}, hb) :
        {C.lb(c, _, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))) == C.RStop{C.SCheck{}} : C.Outcome}
      %Equal.sym(Bool, C.vars_in(C.len(y), c), False{}, vc) :
        {C.chk(_, C.gate(C.flive(C.pf(y), c), C.SParked{}, C.csel(C.truth(C.eval(c, y)), y, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))))) == C.RStop{C.SCheck{}} : C.Outcome}
      {==}

def Laws.loop_parked_exit(ps, j, a, b, r, c, it, first, s, y, va, la, ha, hb, vc, ly):
  match it:
    case 0n:
      %Equal.sym(Bool, C.vars_in(C.len(s), a), True{}, va) :
        {C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})))) == C.RStop{C.SParked{}} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(s), a), True{}, la) :
        {C.gate(_, C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}}))) == C.RStop{C.SParked{}} : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(a, s)), first, ha) :
        {C.pass(C.beq(_, first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})) == C.RStop{C.SParked{}} : C.Outcome}
      %Equal.sym(Bool, C.beq(first, first), True{}, beq_refl(first)) :
        {C.pass(_, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})) == C.RStop{C.SParked{}} : C.Outcome}
      %Equal.sym(C.Outcome, C.exec(ps, j, b, j, True{}, C.ROk{s}), C.ROk{y}, hb) :
        {C.lb(c, _, ys => C.RStop{C.SFuel{}}) == C.RStop{C.SParked{}} : C.Outcome}
      %Equal.sym(Bool, C.vars_in(C.len(y), c), True{}, vc) :
        {C.chk(_, C.gate(C.flive(C.pf(y), c), C.SParked{}, C.csel(C.truth(C.eval(c, y)), y, ys => C.RStop{C.SFuel{}}))) == C.RStop{C.SParked{}} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(y), c), False{}, ly) :
        {C.gate(_, C.SParked{}, C.csel(C.truth(C.eval(c, y)), y, ys => C.RStop{C.SFuel{}})) == C.RStop{C.SParked{}} : C.Outcome}
      {==}
    case 1n+i:
      %Equal.sym(Bool, C.vars_in(C.len(s), a), True{}, va) :
        {C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))))) == C.RStop{C.SParked{}} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(s), a), True{}, la) :
        {C.gate(_, C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))))) == C.RStop{C.SParked{}} : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(a, s)), first, ha) :
        {C.pass(C.beq(_, first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))) == C.RStop{C.SParked{}} : C.Outcome}
      %Equal.sym(Bool, C.beq(first, first), True{}, beq_refl(first)) :
        {C.pass(_, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))) == C.RStop{C.SParked{}} : C.Outcome}
      %Equal.sym(C.Outcome, C.exec(ps, j, b, j, True{}, C.ROk{s}), C.ROk{y}, hb) :
        {C.lb(c, _, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))) == C.RStop{C.SParked{}} : C.Outcome}
      %Equal.sym(Bool, C.vars_in(C.len(y), c), True{}, vc) :
        {C.chk(_, C.gate(C.flive(C.pf(y), c), C.SParked{}, C.csel(C.truth(C.eval(c, y)), y, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))))) == C.RStop{C.SParked{}} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(y), c), False{}, ly) :
        {C.gate(_, C.SParked{}, C.csel(C.truth(C.eval(c, y)), y, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))) == C.RStop{C.SParked{}} : C.Outcome}
      {==}

def Laws.loop_done(ps, j, a, b, r, c, it, first, s, y, va, la, ha, hb, vc, ly, hc):
  match it:
    case 0n:
      %Equal.sym(Bool, C.vars_in(C.len(s), a), True{}, va) :
        {C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})))) == C.ROk{y} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(s), a), True{}, la) :
        {C.gate(_, C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}}))) == C.ROk{y} : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(a, s)), first, ha) :
        {C.pass(C.beq(_, first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})) == C.ROk{y} : C.Outcome}
      %Equal.sym(Bool, C.beq(first, first), True{}, beq_refl(first)) :
        {C.pass(_, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})) == C.ROk{y} : C.Outcome}
      %Equal.sym(C.Outcome, C.exec(ps, j, b, j, True{}, C.ROk{s}), C.ROk{y}, hb) :
        {C.lb(c, _, ys => C.RStop{C.SFuel{}}) == C.ROk{y} : C.Outcome}
      %Equal.sym(Bool, C.vars_in(C.len(y), c), True{}, vc) :
        {C.chk(_, C.gate(C.flive(C.pf(y), c), C.SParked{}, C.csel(C.truth(C.eval(c, y)), y, ys => C.RStop{C.SFuel{}}))) == C.ROk{y} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(y), c), True{}, ly) :
        {C.gate(_, C.SParked{}, C.csel(C.truth(C.eval(c, y)), y, ys => C.RStop{C.SFuel{}})) == C.ROk{y} : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(c, y)), True{}, hc) :
        {C.csel(_, y, ys => C.RStop{C.SFuel{}}) == C.ROk{y} : C.Outcome}
      {==}
    case 1n+i:
      %Equal.sym(Bool, C.vars_in(C.len(s), a), True{}, va) :
        {C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))))) == C.ROk{y} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(s), a), True{}, la) :
        {C.gate(_, C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))))) == C.ROk{y} : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(a, s)), first, ha) :
        {C.pass(C.beq(_, first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))) == C.ROk{y} : C.Outcome}
      %Equal.sym(Bool, C.beq(first, first), True{}, beq_refl(first)) :
        {C.pass(_, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))) == C.ROk{y} : C.Outcome}
      %Equal.sym(C.Outcome, C.exec(ps, j, b, j, True{}, C.ROk{s}), C.ROk{y}, hb) :
        {C.lb(c, _, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))) == C.ROk{y} : C.Outcome}
      %Equal.sym(Bool, C.vars_in(C.len(y), c), True{}, vc) :
        {C.chk(_, C.gate(C.flive(C.pf(y), c), C.SParked{}, C.csel(C.truth(C.eval(c, y)), y, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))))) == C.ROk{y} : C.Outcome}
      %Equal.sym(Bool, C.flive(C.pf(y), c), True{}, ly) :
        {C.gate(_, C.SParked{}, C.csel(C.truth(C.eval(c, y)), y, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))) == C.ROk{y} : C.Outcome}
      %Equal.sym(Bool, C.truth(C.eval(c, y)), True{}, hc) :
        {C.csel(_, y, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))) == C.ROk{y} : C.Outcome}
      {==}

def Laws.loop_out(ps, j, a, b, r, c, first, s, y, va, la, ha, hb, vc, ly, hc):
  %Equal.sym(Bool, C.vars_in(C.len(s), a), True{}, va) :
    {C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})))) == C.RStop{C.SFuel{}} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s), a), True{}, la) :
    {C.gate(_, C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}}))) == C.RStop{C.SFuel{}} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(a, s)), first, ha) :
    {C.pass(C.beq(_, first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})) == C.RStop{C.SFuel{}} : C.Outcome}
  %Equal.sym(Bool, C.beq(first, first), True{}, beq_refl(first)) :
    {C.pass(_, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})) == C.RStop{C.SFuel{}} : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, j, b, j, True{}, C.ROk{s}), C.ROk{y}, hb) :
    {C.lb(c, _, ys => C.RStop{C.SFuel{}}) == C.RStop{C.SFuel{}} : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(y), c), True{}, vc) :
    {C.chk(_, C.gate(C.flive(C.pf(y), c), C.SParked{}, C.csel(C.truth(C.eval(c, y)), y, ys => C.RStop{C.SFuel{}}))) == C.RStop{C.SFuel{}} : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(y), c), True{}, ly) :
    {C.gate(_, C.SParked{}, C.csel(C.truth(C.eval(c, y)), y, ys => C.RStop{C.SFuel{}})) == C.RStop{C.SFuel{}} : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, y)), False{}, hc) :
    {C.csel(_, y, ys => C.RStop{C.SFuel{}}) == C.RStop{C.SFuel{}} : C.Outcome}
  {==}

def Laws.loop_again(ps, j, a, b, r, c, first, s, i, y, va, la, ha, hb, vc, ly, hc):
  %Equal.sym(Bool, C.vars_in(C.len(s), a), True{}, va) :
    {C.chk(_, C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))))) == C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y})) : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(s), a), True{}, la) :
    {C.gate(_, C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))))) == C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y})) : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(a, s)), first, ha) :
    {C.pass(C.beq(_, first), C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))) == C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y})) : C.Outcome}
  %Equal.sym(Bool, C.beq(first, first), True{}, beq_refl(first)) :
    {C.pass(_, C.lb(c, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))) == C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y})) : C.Outcome}
  %Equal.sym(C.Outcome, C.exec(ps, j, b, j, True{}, C.ROk{s}), C.ROk{y}, hb) :
    {C.lb(c, _, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))) == C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y})) : C.Outcome}
  %Equal.sym(Bool, C.vars_in(C.len(y), c), True{}, vc) :
    {C.chk(_, C.gate(C.flive(C.pf(y), c), C.SParked{}, C.csel(C.truth(C.eval(c, y)), y, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))))) == C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y})) : C.Outcome}
  %Equal.sym(Bool, C.flive(C.pf(y), c), True{}, ly) :
    {C.gate(_, C.SParked{}, C.csel(C.truth(C.eval(c, y)), y, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))) == C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y})) : C.Outcome}
  %Equal.sym(Bool, C.truth(C.eval(c, y)), False{}, hc) :
    {C.csel(_, y, ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))) == C.exec(ps, 1n+j, C.SLoop{a, b, r, c}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y})) : C.Outcome}
  {==}

def Laws.example_loop_wf():
  {==}

def Laws.example_loop_runs():
  {==}

def Laws.example_loop_back():
  {==}

def Laws.example_loop_def():
  ({==}, {==}, {==})

def Laws.call_step(ps, j, it, p, s, h):
  %Equal.sym(Bool, C.lt(p, C.plen(ps)), True{}, h) :
    {C.chk(_, C.exec(ps, j, C.lookup(ps, p), j, True{}, C.ROk{s})) == C.exec(ps, j, C.lookup(ps, p), j, True{}, C.ROk{s}) : C.Outcome}
  {==}

def Laws.call_missing(ps, j, it, p, s, h):
  %Equal.sym(Bool, C.lt(p, C.plen(ps)), False{}, h) :
    {C.chk(_, C.exec(ps, j, C.lookup(ps, p), j, True{}, C.ROk{s})) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

def Laws.uncall_step(ps, j, it, p, s, h):
  %Equal.sym(Bool, C.lt(p, C.plen(ps)), True{}, h) :
    {C.chk(_, C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s})) == C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s}) : C.Outcome}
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
    case C.StPark{z, h, t}:
      match x:
        case 0n:
          {==}
        case 1n+p:
          Laws.upd_effect(op, t, p, k, b)
    case C.StMem{m}:
      match x:
        case 0n:
          %b : BD(_, {C.get(C.upd(op, C.StMem{m}, 0n, k), 0n) == C.apply(op, C.get(C.StMem{m}, 0n), k) : Word(32n)}, Unit)
          Unit{}
        case 1n+p:
          %b : BD(_, {C.get(C.upd(op, C.StMem{m}, 1n+p, k), 1n+p) == C.apply(op, C.get(C.StMem{m}, 1n+p), k) : Word(32n)}, Unit)
          Unit{}

def Laws.upd_frame(op, s, x, y, k, ne):
  get_upd_other(op, s, x, y, k, ne)

# Length
# ------

def chk_len(b: Bool, -r: C.Outcome, +l: Nat, +h: {Laws.olen(r, l) == l : Nat}) -> {Laws.olen(C.chk(b, r), l) == l : Nat}:
  match b:
    case True{}:
      h
    case False{}:
      {==}

def gate_len(b: Bool, +w: C.Stop, -r: C.Outcome, +l: Nat, +h: {Laws.olen(r, l) == l : Nat}) -> {Laws.olen(C.gate(b, w, r), l) == l : Nat}:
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
      chk_len(C.vars_in(C.len(s1), d), C.gate(C.flive(C.pf(s1), d), C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), expect), s1)), l, gate_len(C.flive(C.pf(s1), d), C.SParked{}, C.keep(C.beq(C.truth(C.eval(d, s1)), expect), s1), l, keep_len(C.beq(C.truth(C.eval(d, s1)), expect), s1, l, h)))
    case C.RStop{w}:
      {==}

def if_len(bc: Bool, +d: C.Exp, +s: C.Store, rt: C.Store -> C.Outcome, rf: C.Store -> C.Outcome, +l: Nat,
  +ht: {Laws.olen(rt(s), l) == l : Nat}, +hf: {Laws.olen(rf(s), l) == l : Nat}) ->
  {Laws.olen(C.ifsel(bc, d, s, rt, rf), l) == l : Nat}:
  match bc:
    case True{}:
      exit_len(True{}, d, rt(s), l, ht)
    case False{}:
      exit_len(False{}, d, rf(s), l, hf)

def upsel_len(b: Bool, +op: C.Op, +s: C.Store, +x: Nat, +e: C.Exp) ->
  {Laws.olen(C.upsel(b, op, s, x, e), C.len(s)) == C.len(s) : Nat}:
  match b:
    case True{}:
      gate_len(C.rlive(s, x, e), C.SParked{}, C.ROk{C.upd(op, s, x, C.eval(e, s))}, C.len(s), len_upd(op, s, x, C.eval(e, s)))
    case False{}:
      {==}

def seq_len(+ps: C.Procs, +k: Nat, +b: C.Stmt, +it: Nat, +first: Bool, r: C.Outcome, +l: Nat,
  +hb: {Laws.olen(C.exec(ps, k, b, it, first, r), Laws.olen(r, 0n)) == Laws.olen(r, 0n) : Nat},
  +ha: {Laws.olen(r, l) == l : Nat}) ->
  {Laws.olen(C.exec(ps, k, b, it, first, r), l) == l : Nat}:
  match r:
    case C.ROk{m}:
      %ha : {Laws.olen(C.exec(ps, k, b, it, first, C.ROk{m}), _) == _ : Nat}
      hb
    case C.RStop{w}:
      %Equal.sym(C.Outcome, C.exec(ps, k, b, it, first, C.RStop{w}), C.RStop{w}, stop_stays(ps, k, b, it, first, w)) :
        {Laws.olen(_, l) == l : Nat}
      {==}

def pass_len(ok: Bool, +x: C.Outcome, +l: Nat, +h: {Laws.olen(x, l) == l : Nat}) -> {Laws.olen(C.pass(ok, x), l) == l : Nat}:
  match ok:
    case True{}:
      h
    case False{}:
      {==}

# k is the loop's continuation; hk gives its length on every store of l
# variables
def csel_len(bc: Bool, +y0: C.Store, -k: C.Store -> C.Outcome, +l: Nat, +h0: {C.len(y0) == l : Nat},
  hk: @y:C.Store -> @h:{C.len(y) == l : Nat} -> {Laws.olen(k(y), l) == l : Nat}) ->
  {Laws.olen(C.csel(bc, y0, k), l) == l : Nat}:
  match bc:
    case True{}:
      h0
    case False{}:
      hk(y0, h0)

def lb_len(+d: C.Exp, +o: C.Outcome, -k: C.Store -> C.Outcome, +l: Nat, +ho: {Laws.olen(o, l) == l : Nat},
  hk: @y:C.Store -> @h:{C.len(y) == l : Nat} -> {Laws.olen(k(y), l) == l : Nat}) ->
  {Laws.olen(C.lb(d, o, k), l) == l : Nat}:
  match o:
    case C.ROk{y0}:
      chk_len(C.vars_in(C.len(y0), d), C.gate(C.flive(C.pf(y0), d), C.SParked{}, C.csel(C.truth(C.eval(d, y0)), y0, k)), l, gate_len(C.flive(C.pf(y0), d), C.SParked{}, C.csel(C.truth(C.eval(d, y0)), y0, k), l, csel_len(C.truth(C.eval(d, y0)), y0, k, l, ho, hk)))
    case C.RStop{w}:
      {==}

def Laws.length_kept(ps, k, c, it, first, st):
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
          seq_len(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st), Laws.olen(st, 0n),
            Laws.length_kept(ps, 1n+j, b, it, True{}, C.exec(ps, 1n+j, a, it, True{}, st)), Laws.length_kept(ps, 1n+j, a, it, True{}, st))
        case C.SIf{c, t, f, d}:
          match st:
            case C.ROk{s}:
              chk_len(C.vars_in(C.len(s), c), C.gate(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs}))), C.len(s), gate_len(C.flive(C.pf(s), c), C.SParked{}, C.ifsel(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs})), C.len(s), if_len(C.truth(C.eval(c, s)), d, s, xs => C.exec(ps, 1n+j, t, it, True{}, C.ROk{xs}), xs => C.exec(ps, 1n+j, f, it, True{}, C.ROk{xs}), C.len(s),
                  Laws.length_kept(ps, 1n+j, t, it, True{}, C.ROk{s}), Laws.length_kept(ps, 1n+j, f, it, True{}, C.ROk{s}))))
            case C.RStop{w}:
              {==}
        case C.SCall{p}:
          match st:
            case C.ROk{s}:
              chk_len(C.lt(p, C.plen(ps)), C.exec(ps, j, C.lookup(ps, p), j, True{}, C.ROk{s}), C.len(s), Laws.length_kept(ps, j, C.lookup(ps, p), j, True{}, C.ROk{s}))
            case C.RStop{w}:
              {==}
        case C.SUncall{p}:
          match st:
            case C.ROk{s}:
              chk_len(C.lt(p, C.plen(ps)), C.exec(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s}), C.len(s), Laws.length_kept(ps, j, C.inv(C.lookup(ps, p)), j, True{}, C.ROk{s}))
            case C.RStop{w}:
              {==}
        case C.SLoop{a, b, r, d}:
          match it:
            case 0n:
              match st:
                case C.ROk{s}:
                  chk_len(C.vars_in(C.len(s), a), C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(d, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}}))), C.len(s), gate_len(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(d, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}})), C.len(s), pass_len(C.beq(C.truth(C.eval(a, s)), first), C.lb(d, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}}), C.len(s),
                      lb_len(d, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.RStop{C.SFuel{}}, C.len(s), Laws.length_kept(ps, j, b, j, True{}, C.ROk{s}), y => h => {==}))))
                case C.RStop{w}:
                  {==}
            case 1n+i:
              match st:
                case C.ROk{s}:
                  chk_len(C.vars_in(C.len(s), a), C.gate(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(d, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))))), C.len(s), gate_len(C.flive(C.pf(s), a), C.SParked{}, C.pass(C.beq(C.truth(C.eval(a, s)), first), C.lb(d, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})))), C.len(s), pass_len(C.beq(C.truth(C.eval(a, s)), first), C.lb(d, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys}))), C.len(s),
                      lb_len(d, C.exec(ps, j, b, j, True{}, C.ROk{s}), ys => C.exec(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{ys})), C.len(s), Laws.length_kept(ps, j, b, j, True{}, C.ROk{s}),
                        +y => +h => seq_len(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y}), C.len(s), Laws.length_kept(ps, 1n+j, C.SLoop{a, b, r, d}, i, False{}, C.exec(ps, j, r, j, True{}, C.ROk{y})), seq_len(ps, j, r, j, True{}, C.ROk{y}, C.len(s), Laws.length_kept(ps, j, r, j, True{}, C.ROk{y}), h))))))
                case C.RStop{w}:
                  {==}
        case C.SExch{x, e}:
          match st:
            case C.ROk{s}:
              chk_len(C.upd_ok(x, e, s), C.gate(C.rlive(s, x, e), C.SParked{}, C.mexch(s, x, C.eval(e, s))), C.len(s), gate_len(C.rlive(s, x, e), C.SParked{}, C.mexch(s, x, C.eval(e, s)), C.len(s), gate_len(C.inmem(s, C.eval(e, s)), C.SMem{}, C.ROk{C.xch(s, x, C.eval(e, s))}, C.len(s), len_xch(s, x, C.eval(e, s)))))
            case C.RStop{w}:
              {==}
        case C.SMxor{x, e}:
          match st:
            case C.ROk{s}:
              chk_len(C.upd_ok(x, e, s), C.gate(C.rlive(s, x, e), C.SParked{}, C.mmxor(s, x, C.eval(e, s))), C.len(s), gate_len(C.rlive(s, x, e), C.SParked{}, C.mmxor(s, x, C.eval(e, s)), C.len(s), gate_len(C.inmem(s, C.eval(e, s)), C.SMem{}, C.ROk{C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)))}, C.len(s), len_upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s))))))
            case C.RStop{w}:
              {==}
        case C.SPark{z, x}:
          match st:
            case C.ROk{s}:
              chk_len(C.lt(x, C.len(s)), C.gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.park(z, s, x)})), C.len(s), gate_len(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.park(z, s, x)}), C.len(s), gate_len(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.park(z, s, x)}, C.len(s), len_park(z, s, x))))
            case C.RStop{w}:
              {==}
        case C.SWake{z, x}:
          match st:
            case C.ROk{s}:
              chk_len(C.lt(x, C.len(s)), C.gate(C.wflag(z, s, x), C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.wake(z, s, x)})), C.len(s), gate_len(C.wflag(z, s, x), C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.wake(z, s, x)}), C.len(s), gate_len(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.wake(z, s, x)}, C.len(s), len_wake(z, s, x))))
            case C.RStop{w}:
              {==}
        case C.SBurn{x}:
          match st:
            case C.ROk{s}:
              chk_len(C.lt(x, C.len(s)), C.gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.ROk{C.vset(s, x, Word.zero(32n))}), C.len(s), gate_len(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.ROk{C.vset(s, x, Word.zero(32n))}, C.len(s), len_vset(s, x, Word.zero(32n))))
            case C.RStop{w}:
              {==}
        case C.SUnburn{x}:
          match st:
            case C.ROk{s}:
              chk_len(C.lt(x, C.len(s)), C.RStop{C.SHorizon{}}, C.len(s), {==})
            case C.RStop{w}:
              {==}

# v0d (#93) definition laws and examples
# --------------------------------------

def Laws.shift_def(p, w):
  ({==}, {==}, {==}, {==}, {==}, {==})

def Laws.sar1_def(b, t):
  {==}

def Laws.rot_def(p, b, h, t, u, w):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Laws.rotr1_def(b, t):
  {==}

def Laws.amt_def(n, m, h, t, w, v):
  ({==}, {==}, {==})

def Laws.shamt_def(n, m, h, t, w, v):
  ({==}, {==}, {==}, {==}, {==})

def Laws.shamt_high(w, h):
  %Equal.sym(Bool, C.nonzero(27n, C.whi(5n, 27n, w)), True{}, h) : {C.shsel(_, w) == 32n : Nat}
  {==}

def Laws.shamt_low(w, h):
  %Equal.sym(Bool, C.nonzero(27n, C.whi(5n, 27n, w)), False{}, h) : {C.shsel(_, w) == C.amt(w) : Nat}
  {==}

def peel0(+w: Word(0n), P: Word(0n) -> Type, f: P(WNil{})) -> P(w):
  match w:
    case WNil{}:
      f

def peel8(-n: Nat, +w: Word(8n+n), P: Word(8n+n) -> Type,
  f: @b0:Bool -> @b1:Bool -> @b2:Bool -> @b3:Bool -> @b4:Bool -> @b5:Bool -> @b6:Bool -> @b7:Bool -> @r:Word(n) ->
    P(WCon{b0, WCon{b1, WCon{b2, WCon{b3, WCon{b4, WCon{b5, WCon{b6, WCon{b7, r}}}}}}}})) -> P(w):
  match w:
    case WCon{b0, t1}:
      match t1:
        case WCon{b1, t2}:
          match t2:
            case WCon{b2, t3}:
              match t3:
                case WCon{b3, t4}:
                  match t4:
                    case WCon{b4, t5}:
                      match t5:
                        case WCon{b5, t6}:
                          match t6:
                            case WCon{b6, t7}:
                              match t7:
                                case WCon{b7, r}:
                                  f(b0, b1, b2, b3, b4, b5, b6, b7, r)

def w32_sat_ty(+a: Word(32n)) -> Type:
  {C.shlk(32n, a) == Word.zero(32n) : Word(32n)} &
    {C.shrk(32n, a) == Word.zero(32n) : Word(32n)} &
    {C.sark(32n, a) == Laws.wfill(32n, C.wlast(31n, a)) : Word(32n)} &
    {C.sark(31n, a) == Laws.wfill(32n, C.wlast(31n, a)) : Word(32n)}

def w32_sat(+a: Word(32n)) -> w32_sat_ty(a):
  peel8(24n, a, w => w32_sat_ty(w),
    +b0 => +b1 => +b2 => +b3 => +b4 => +b5 => +b6 => +b7 => +r1 =>
      peel8(16n, r1, r => w32_sat_ty(WCon{b0, WCon{b1, WCon{b2, WCon{b3, WCon{b4, WCon{b5, WCon{b6, WCon{b7, r}}}}}}}}),
        +b8 => +b9 => +b10 => +b11 => +b12 => +b13 => +b14 => +b15 => +r2 =>
          peel8(8n, r2, r => w32_sat_ty(WCon{b0, WCon{b1, WCon{b2, WCon{b3, WCon{b4, WCon{b5, WCon{b6, WCon{b7, WCon{b8, WCon{b9, WCon{b10, WCon{b11, WCon{b12, WCon{b13, WCon{b14, WCon{b15, r}}}}}}}}}}}}}}}}),
            +b16 => +b17 => +b18 => +b19 => +b20 => +b21 => +b22 => +b23 => +r3 =>
              peel8(0n, r3, r => w32_sat_ty(WCon{b0, WCon{b1, WCon{b2, WCon{b3, WCon{b4, WCon{b5, WCon{b6, WCon{b7, WCon{b8, WCon{b9, WCon{b10, WCon{b11, WCon{b12, WCon{b13, WCon{b14, WCon{b15, WCon{b16, WCon{b17, WCon{b18, WCon{b19, WCon{b20, WCon{b21, WCon{b22, WCon{b23, r}}}}}}}}}}}}}}}}}}}}}}}}),
                +b24 => +b25 => +b26 => +b27 => +b28 => +b29 => +b30 => +b31 => +r4 =>
                  peel0(r4, r => w32_sat_ty(WCon{b0, WCon{b1, WCon{b2, WCon{b3, WCon{b4, WCon{b5, WCon{b6, WCon{b7, WCon{b8, WCon{b9, WCon{b10, WCon{b11, WCon{b12, WCon{b13, WCon{b14, WCon{b15, WCon{b16, WCon{b17, WCon{b18, WCon{b19, WCon{b20, WCon{b21, WCon{b22, WCon{b23, WCon{b24, WCon{b25, WCon{b26, WCon{b27, WCon{b28, WCon{b29, WCon{b30, WCon{b31, r}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}}),
                    ({==}, {==}, {==}, {==}))))))

def Laws.wshift_sat(a, k, h):
  %Equal.sym(Bool, C.nonzero(27n, C.whi(5n, 27n, k)), True{}, h) :
    {C.shlk(C.shsel(_, k), a) == Word.zero(32n) : Word(32n)} &
      {C.shrk(C.shsel(_, k), a) == Word.zero(32n) : Word(32n)} &
      {C.sark(C.shsel(_, k), a) == Laws.wfill(32n, C.wlast(31n, a)) : Word(32n)} &
      {C.sark(31n, a) == Laws.wfill(32n, C.wlast(31n, a)) : Word(32n)}
  w32_sat(a)

def Laws.wshift_runs():
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Laws.example_mac_def(x, y, z):
  ({==}, {==}, {==}, {==})

def Laws.example_mac_wf():
  {==}

def Laws.example_mac_runs():
  {==}

def Laws.example_mac_back():
  {==}

def Laws.example_qr_def(a, b, d, r):
  ({==}, {==}, {==})

def Laws.example_qr_wf():
  {==}

def Laws.example_qr_runs():
  {==}

def Laws.example_qr_back():
  {==}

def Laws.example_shift_def():
  ({==}, {==})

def Laws.example_shift_wf():
  {==}

def Laws.example_shift_runs():
  {==}


# v0d (#93): memory, park and burn
# --------------------------------

def Laws.exch_step(ps, j, it, x, e, s, h, hl, hb):
  %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, h) : {C.chk(_, C.gate(C.rlive(s, x, e), C.SParked{}, C.mexch(s, x, C.eval(e, s)))) == C.ROk{C.xch(s, x, C.eval(e, s))} : C.Outcome}
  %Equal.sym(Bool, C.rlive(s, x, e), True{}, hl) : {C.gate(_, C.SParked{}, C.mexch(s, x, C.eval(e, s))) == C.ROk{C.xch(s, x, C.eval(e, s))} : C.Outcome}
  %Equal.sym(Bool, C.inmem(s, C.eval(e, s)), True{}, hb) : {C.gate(_, C.SMem{}, C.ROk{C.xch(s, x, C.eval(e, s))}) == C.ROk{C.xch(s, x, C.eval(e, s))} : C.Outcome}
  {==}

def Laws.exch_trap(ps, j, it, x, e, s, h):
  %Equal.sym(Bool, C.upd_ok(x, e, s), False{}, h) : {C.chk(_, C.gate(C.rlive(s, x, e), C.SParked{}, C.mexch(s, x, C.eval(e, s)))) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

def Laws.exch_parked(ps, j, it, x, e, s, h, hl):
  %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, h) : {C.chk(_, C.gate(C.rlive(s, x, e), C.SParked{}, C.mexch(s, x, C.eval(e, s)))) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(Bool, C.rlive(s, x, e), False{}, hl) : {C.gate(_, C.SParked{}, C.mexch(s, x, C.eval(e, s))) == C.RStop{C.SParked{}} : C.Outcome}
  {==}

def Laws.exch_bounds(ps, j, it, x, e, s, h, hl, hb):
  %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, h) : {C.chk(_, C.gate(C.rlive(s, x, e), C.SParked{}, C.mexch(s, x, C.eval(e, s)))) == C.RStop{C.SMem{}} : C.Outcome}
  %Equal.sym(Bool, C.rlive(s, x, e), True{}, hl) : {C.gate(_, C.SParked{}, C.mexch(s, x, C.eval(e, s))) == C.RStop{C.SMem{}} : C.Outcome}
  %Equal.sym(Bool, C.inmem(s, C.eval(e, s)), False{}, hb) : {C.gate(_, C.SMem{}, C.ROk{C.xch(s, x, C.eval(e, s))}) == C.RStop{C.SMem{}} : C.Outcome}
  {==}

def Laws.mxor_step(ps, j, it, x, e, s, h, hl, hb):
  %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, h) : {C.chk(_, C.gate(C.rlive(s, x, e), C.SParked{}, C.mmxor(s, x, C.eval(e, s)))) == C.ROk{C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)))} : C.Outcome}
  %Equal.sym(Bool, C.rlive(s, x, e), True{}, hl) : {C.gate(_, C.SParked{}, C.mmxor(s, x, C.eval(e, s))) == C.ROk{C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)))} : C.Outcome}
  %Equal.sym(Bool, C.inmem(s, C.eval(e, s)), True{}, hb) : {C.gate(_, C.SMem{}, C.ROk{C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)))}) == C.ROk{C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)))} : C.Outcome}
  {==}

def Laws.mxor_trap(ps, j, it, x, e, s, h):
  %Equal.sym(Bool, C.upd_ok(x, e, s), False{}, h) : {C.chk(_, C.gate(C.rlive(s, x, e), C.SParked{}, C.mmxor(s, x, C.eval(e, s)))) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

def Laws.mxor_parked(ps, j, it, x, e, s, h, hl):
  %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, h) : {C.chk(_, C.gate(C.rlive(s, x, e), C.SParked{}, C.mmxor(s, x, C.eval(e, s)))) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(Bool, C.rlive(s, x, e), False{}, hl) : {C.gate(_, C.SParked{}, C.mmxor(s, x, C.eval(e, s))) == C.RStop{C.SParked{}} : C.Outcome}
  {==}

def Laws.mxor_bounds(ps, j, it, x, e, s, h, hl, hb):
  %Equal.sym(Bool, C.upd_ok(x, e, s), True{}, h) : {C.chk(_, C.gate(C.rlive(s, x, e), C.SParked{}, C.mmxor(s, x, C.eval(e, s)))) == C.RStop{C.SMem{}} : C.Outcome}
  %Equal.sym(Bool, C.rlive(s, x, e), True{}, hl) : {C.gate(_, C.SParked{}, C.mmxor(s, x, C.eval(e, s))) == C.RStop{C.SMem{}} : C.Outcome}
  %Equal.sym(Bool, C.inmem(s, C.eval(e, s)), False{}, hb) : {C.gate(_, C.SMem{}, C.ROk{C.upd(C.OXor{}, s, x, C.mget(s, C.eval(e, s)))}) == C.RStop{C.SMem{}} : C.Outcome}
  {==}

def Laws.park_step(ps, j, it, z, x, s, hx, hl, hz):
  %Equal.sym(Bool, C.lt(x, C.len(s)), True{}, hx) : {C.chk(_, C.gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.park(z, s, x)}))) == C.ROk{C.park(z, s, x)} : C.Outcome}
  %Equal.sym(Bool, Bool.not(C.fparked(C.pf(s), x)), True{}, hl) : {C.gate(_, C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.park(z, s, x)})) == C.ROk{C.park(z, s, x)} : C.Outcome}
  %Equal.sym(Bool, C.zok(z, C.get(s, x)), True{}, hz) : {C.gate(_, C.SNull{}, C.ROk{C.park(z, s, x)}) == C.ROk{C.park(z, s, x)} : C.Outcome}
  {==}

def Laws.park_parked(ps, j, it, z, x, s, hx, hl):
  %Equal.sym(Bool, C.lt(x, C.len(s)), True{}, hx) : {C.chk(_, C.gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.park(z, s, x)}))) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(Bool, Bool.not(C.fparked(C.pf(s), x)), False{}, hl) : {C.gate(_, C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.park(z, s, x)})) == C.RStop{C.SParked{}} : C.Outcome}
  {==}

def Laws.park_null(ps, j, it, z, x, s, hx, hl, hz):
  %Equal.sym(Bool, C.lt(x, C.len(s)), True{}, hx) : {C.chk(_, C.gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.park(z, s, x)}))) == C.RStop{C.SNull{}} : C.Outcome}
  %Equal.sym(Bool, Bool.not(C.fparked(C.pf(s), x)), True{}, hl) : {C.gate(_, C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.park(z, s, x)})) == C.RStop{C.SNull{}} : C.Outcome}
  %Equal.sym(Bool, C.zok(z, C.get(s, x)), False{}, hz) : {C.gate(_, C.SNull{}, C.ROk{C.park(z, s, x)}) == C.RStop{C.SNull{}} : C.Outcome}
  {==}

def Laws.park_missing(ps, j, it, z, x, s, hx):
  %Equal.sym(Bool, C.lt(x, C.len(s)), False{}, hx) : {C.chk(_, C.gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.park(z, s, x)}))) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

def Laws.wake_step(ps, j, it, z, x, s, hx, hw, hz):
  %Equal.sym(Bool, C.lt(x, C.len(s)), True{}, hx) : {C.chk(_, C.gate(C.wflag(z, s, x), C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.wake(z, s, x)}))) == C.ROk{C.wake(z, s, x)} : C.Outcome}
  %Equal.sym(Bool, C.wflag(z, s, x), True{}, hw) : {C.gate(_, C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.wake(z, s, x)})) == C.ROk{C.wake(z, s, x)} : C.Outcome}
  %Equal.sym(Bool, C.zok(z, C.get(s, x)), True{}, hz) : {C.gate(_, C.SNull{}, C.ROk{C.wake(z, s, x)}) == C.ROk{C.wake(z, s, x)} : C.Outcome}
  {==}

def Laws.wake_flag(ps, j, it, z, x, s, hx, hw):
  %Equal.sym(Bool, C.lt(x, C.len(s)), True{}, hx) : {C.chk(_, C.gate(C.wflag(z, s, x), C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.wake(z, s, x)}))) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(Bool, C.wflag(z, s, x), False{}, hw) : {C.gate(_, C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.wake(z, s, x)})) == C.RStop{C.SParked{}} : C.Outcome}
  {==}

def Laws.wake_null(ps, j, it, z, x, s, hx, hw, hz):
  %Equal.sym(Bool, C.lt(x, C.len(s)), True{}, hx) : {C.chk(_, C.gate(C.wflag(z, s, x), C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.wake(z, s, x)}))) == C.RStop{C.SNull{}} : C.Outcome}
  %Equal.sym(Bool, C.wflag(z, s, x), True{}, hw) : {C.gate(_, C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.wake(z, s, x)})) == C.RStop{C.SNull{}} : C.Outcome}
  %Equal.sym(Bool, C.zok(z, C.get(s, x)), False{}, hz) : {C.gate(_, C.SNull{}, C.ROk{C.wake(z, s, x)}) == C.RStop{C.SNull{}} : C.Outcome}
  {==}

def Laws.wake_missing(ps, j, it, z, x, s, hx):
  %Equal.sym(Bool, C.lt(x, C.len(s)), False{}, hx) : {C.chk(_, C.gate(C.wflag(z, s, x), C.SParked{}, C.gate(C.zok(z, C.get(s, x)), C.SNull{}, C.ROk{C.wake(z, s, x)}))) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

def Laws.burn_step(ps, j, it, x, s, hx, hl):
  %Equal.sym(Bool, C.lt(x, C.len(s)), True{}, hx) : {C.chk(_, C.gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.ROk{C.vset(s, x, Word.zero(32n))})) == C.ROk{C.vset(s, x, Word.zero(32n))} : C.Outcome}
  %Equal.sym(Bool, Bool.not(C.fparked(C.pf(s), x)), True{}, hl) : {C.gate(_, C.SParked{}, C.ROk{C.vset(s, x, Word.zero(32n))}) == C.ROk{C.vset(s, x, Word.zero(32n))} : C.Outcome}
  {==}

def Laws.burn_parked(ps, j, it, x, s, hx, hl):
  %Equal.sym(Bool, C.lt(x, C.len(s)), True{}, hx) : {C.chk(_, C.gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.ROk{C.vset(s, x, Word.zero(32n))})) == C.RStop{C.SParked{}} : C.Outcome}
  %Equal.sym(Bool, Bool.not(C.fparked(C.pf(s), x)), False{}, hl) : {C.gate(_, C.SParked{}, C.ROk{C.vset(s, x, Word.zero(32n))}) == C.RStop{C.SParked{}} : C.Outcome}
  {==}

def Laws.burn_missing(ps, j, it, x, s, hx):
  %Equal.sym(Bool, C.lt(x, C.len(s)), False{}, hx) : {C.chk(_, C.gate(Bool.not(C.fparked(C.pf(s), x)), C.SParked{}, C.ROk{C.vset(s, x, Word.zero(32n))})) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

def Laws.burn_back(ps, j, it, x, s, hx):
  %Equal.sym(Bool, C.lt(x, C.len(s)), True{}, hx) : {C.chk(_, C.RStop{C.SHorizon{}}) == C.RStop{C.SHorizon{}} : C.Outcome}
  {==}

def Laws.burn_back_missing(ps, j, it, x, s, hx):
  %Equal.sym(Bool, C.lt(x, C.len(s)), False{}, hx) : {C.chk(_, C.RStop{C.SHorizon{}}) == C.RStop{C.SCheck{}} : C.Outcome}
  {==}

def exch_eff(+s: C.Store, +x: Nat, +a: Word(32n), +hx: {C.lt(x, C.len(s)) == True{} : Bool}, +ha: {C.inmem(s, a) == True{} : Bool}) ->
  {C.get(C.xch(s, x, a), x) == C.mget(s, a) : Word(32n)} & {C.mget(C.xch(s, x, a), a) == C.get(s, x) : Word(32n)}:
  (Equal.trans(Word(32n), C.get(C.xch(s, x, a), x), C.get(C.vset(s, x, C.mget(s, a)), x), C.mget(s, a),
     get_mset(C.vset(s, x, C.mget(s, a)), a, C.get(s, x), x), get_vset_same(s, x, C.mget(s, a), hx)),
   mget_mset_same(C.vset(s, x, C.mget(s, a)), a, C.get(s, x), inmem_vs(s, x, a, ha)))

def Laws.exch_effect(s, x, a, hx, ha):
  exch_eff(s, x, a, hx, ha)

def exch_frm(+s: C.Store, +x: Nat, +a: Word(32n), +y: Nat, +ny: {C.same(x, y) == False{} : Bool}) ->
  {C.get(C.xch(s, x, a), y) == C.get(s, y) : Word(32n)} & {C.pf(C.xch(s, x, a)) == C.pf(s) : C.Flags}:
  (Equal.trans(Word(32n), C.get(C.xch(s, x, a), y), C.get(C.vset(s, x, C.mget(s, a)), y), C.get(s, y),
     get_mset(C.vset(s, x, C.mget(s, a)), a, C.get(s, x), y), get_vset_other(s, x, y, C.mget(s, a), ny)),
   pf_xch(s, x, a))

def Laws.exch_frame(s, x, a, y, ny):
  exch_frm(s, x, a, y, ny)

def Laws.mem_def(h, t, w, v, nz):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Laws.mstore_def(z, h, t, m, w, v):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Laws.vset_def(z, h, t, m, p, x, w):
  ({==}, {==}, {==}, {==}, {==}, {==})

def Laws.exch_def(s, x, a):
  {==}

def Laws.flags_def(z, h, t, m, p, f, q, y, x, v, a, b, k, e, s):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Laws.park_def(z, y, h, t, m, p, x):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Laws.hfree_def(op, x, p, e, c, d, a, b, z, t):
  ({==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==}, {==})

def Laws.example_mem_def(t, i, j):
  ({==}, {==}, {==})

def Laws.example_park_def():
  ({==}, {==}, {==}, {==}, {==})

def Laws.example_burn_def():
  ({==}, {==})

def Laws.example_mem_wf():
  {==}

def Laws.example_mem_runs():
  {==}

def Laws.example_mem_back():
  {==}

def Laws.example_park_wf():
  {==}

def Laws.example_park_runs():
  {==}

def Laws.example_park_back():
  {==}

def Laws.example_park_cross():
  {==}

def Laws.example_park_null():
  {==}

def Laws.example_park_read():
  {==}

def Laws.example_burn_wf():
  {==}

def Laws.example_burn_runs():
  {==}

def Laws.example_burn_back():
  {==}

def Laws.example_shift_back():
  {==}


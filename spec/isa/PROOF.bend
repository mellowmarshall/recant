# Recant PISA-T v0.1: proofs of the laws in LAWS.bend.

import Base
import ./isa.bend as I
import ./LAWS.bend as Laws
import ./DEFS_PROOF.bend as DefsProof

def BD(b: Bool, t: Type, f: Type) -> Type:
  match b:
    case True{}:
      t
    case False{}:
      f

# Word lemmas (every width n)
# ---------------------------

# an add with carry-in c is undone by a subtract with carry-in (not c)

# Word lemmas (every width n)
# ---------------------------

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

# Decoding an encoded instruction
# -------------------------------

def de_IHalt() -> {I.decode_raw(I.encode(I.IHalt{})) == I.IHalt{} : I.Instr}:
  {==}

def de_IAdd(+d: Word(5n), +s: Word(5n)) -> {I.decode_raw(I.encode(I.IAdd{d, s})) == I.IAdd{d, s} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          match s:
                            case WCon{s_b0, s_1}:
                              match s_1:
                                case WCon{s_b1, s_2}:
                                  match s_2:
                                    case WCon{s_b2, s_3}:
                                      match s_3:
                                        case WCon{s_b3, s_4}:
                                          match s_4:
                                            case WCon{s_b4, s_5}:
                                              match s_5:
                                                case WNil{}:
                                                  {==}

def de_ISub(+d: Word(5n), +s: Word(5n)) -> {I.decode_raw(I.encode(I.ISub{d, s})) == I.ISub{d, s} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          match s:
                            case WCon{s_b0, s_1}:
                              match s_1:
                                case WCon{s_b1, s_2}:
                                  match s_2:
                                    case WCon{s_b2, s_3}:
                                      match s_3:
                                        case WCon{s_b3, s_4}:
                                          match s_4:
                                            case WCon{s_b4, s_5}:
                                              match s_5:
                                                case WNil{}:
                                                  {==}

def de_IXor(+d: Word(5n), +s: Word(5n)) -> {I.decode_raw(I.encode(I.IXor{d, s})) == I.IXor{d, s} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          match s:
                            case WCon{s_b0, s_1}:
                              match s_1:
                                case WCon{s_b1, s_2}:
                                  match s_2:
                                    case WCon{s_b2, s_3}:
                                      match s_3:
                                        case WCon{s_b3, s_4}:
                                          match s_4:
                                            case WCon{s_b4, s_5}:
                                              match s_5:
                                                case WNil{}:
                                                  {==}

def de_INeg(+d: Word(5n)) -> {I.decode_raw(I.encode(I.INeg{d})) == I.INeg{d} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          {==}

def de_IAddi(+d: Word(5n), +imm: Word(16n)) -> {I.decode_raw(I.encode(I.IAddi{d, imm})) == I.IAddi{d, imm} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          match imm:
                            case WCon{imm_b0, imm_1}:
                              match imm_1:
                                case WCon{imm_b1, imm_2}:
                                  match imm_2:
                                    case WCon{imm_b2, imm_3}:
                                      match imm_3:
                                        case WCon{imm_b3, imm_4}:
                                          match imm_4:
                                            case WCon{imm_b4, imm_5}:
                                              match imm_5:
                                                case WCon{imm_b5, imm_6}:
                                                  match imm_6:
                                                    case WCon{imm_b6, imm_7}:
                                                      match imm_7:
                                                        case WCon{imm_b7, imm_8}:
                                                          match imm_8:
                                                            case WCon{imm_b8, imm_9}:
                                                              match imm_9:
                                                                case WCon{imm_b9, imm_10}:
                                                                  match imm_10:
                                                                    case WCon{imm_b10, imm_11}:
                                                                      match imm_11:
                                                                        case WCon{imm_b11, imm_12}:
                                                                          match imm_12:
                                                                            case WCon{imm_b12, imm_13}:
                                                                              match imm_13:
                                                                                case WCon{imm_b13, imm_14}:
                                                                                  match imm_14:
                                                                                    case WCon{imm_b14, imm_15}:
                                                                                      match imm_15:
                                                                                        case WCon{imm_b15, imm_16}:
                                                                                          match imm_16:
                                                                                            case WNil{}:
                                                                                              {==}

def de_IXori(+d: Word(5n), +imm: Word(16n)) -> {I.decode_raw(I.encode(I.IXori{d, imm})) == I.IXori{d, imm} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          match imm:
                            case WCon{imm_b0, imm_1}:
                              match imm_1:
                                case WCon{imm_b1, imm_2}:
                                  match imm_2:
                                    case WCon{imm_b2, imm_3}:
                                      match imm_3:
                                        case WCon{imm_b3, imm_4}:
                                          match imm_4:
                                            case WCon{imm_b4, imm_5}:
                                              match imm_5:
                                                case WCon{imm_b5, imm_6}:
                                                  match imm_6:
                                                    case WCon{imm_b6, imm_7}:
                                                      match imm_7:
                                                        case WCon{imm_b7, imm_8}:
                                                          match imm_8:
                                                            case WCon{imm_b8, imm_9}:
                                                              match imm_9:
                                                                case WCon{imm_b9, imm_10}:
                                                                  match imm_10:
                                                                    case WCon{imm_b10, imm_11}:
                                                                      match imm_11:
                                                                        case WCon{imm_b11, imm_12}:
                                                                          match imm_12:
                                                                            case WCon{imm_b12, imm_13}:
                                                                              match imm_13:
                                                                                case WCon{imm_b13, imm_14}:
                                                                                  match imm_14:
                                                                                    case WCon{imm_b14, imm_15}:
                                                                                      match imm_15:
                                                                                        case WCon{imm_b15, imm_16}:
                                                                                          match imm_16:
                                                                                            case WNil{}:
                                                                                              {==}

def de_IAndx(+d: Word(5n), +a: Word(5n), +b: Word(5n)) -> {I.decode_raw(I.encode(I.IAndx{d, a, b})) == I.IAndx{d, a, b} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          match a:
                            case WCon{a_b0, a_1}:
                              match a_1:
                                case WCon{a_b1, a_2}:
                                  match a_2:
                                    case WCon{a_b2, a_3}:
                                      match a_3:
                                        case WCon{a_b3, a_4}:
                                          match a_4:
                                            case WCon{a_b4, a_5}:
                                              match a_5:
                                                case WNil{}:
                                                  match b:
                                                    case WCon{b_b0, b_1}:
                                                      match b_1:
                                                        case WCon{b_b1, b_2}:
                                                          match b_2:
                                                            case WCon{b_b2, b_3}:
                                                              match b_3:
                                                                case WCon{b_b3, b_4}:
                                                                  match b_4:
                                                                    case WCon{b_b4, b_5}:
                                                                      match b_5:
                                                                        case WNil{}:
                                                                          {==}

def de_IOrx(+d: Word(5n), +a: Word(5n), +b: Word(5n)) -> {I.decode_raw(I.encode(I.IOrx{d, a, b})) == I.IOrx{d, a, b} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          match a:
                            case WCon{a_b0, a_1}:
                              match a_1:
                                case WCon{a_b1, a_2}:
                                  match a_2:
                                    case WCon{a_b2, a_3}:
                                      match a_3:
                                        case WCon{a_b3, a_4}:
                                          match a_4:
                                            case WCon{a_b4, a_5}:
                                              match a_5:
                                                case WNil{}:
                                                  match b:
                                                    case WCon{b_b0, b_1}:
                                                      match b_1:
                                                        case WCon{b_b1, b_2}:
                                                          match b_2:
                                                            case WCon{b_b2, b_3}:
                                                              match b_3:
                                                                case WCon{b_b3, b_4}:
                                                                  match b_4:
                                                                    case WCon{b_b4, b_5}:
                                                                      match b_5:
                                                                        case WNil{}:
                                                                          {==}

def de_IMac(+d: Word(5n), +a: Word(5n), +b: Word(5n)) -> {I.decode_raw(I.encode(I.IMac{d, a, b})) == I.IMac{d, a, b} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          match a:
                            case WCon{a_b0, a_1}:
                              match a_1:
                                case WCon{a_b1, a_2}:
                                  match a_2:
                                    case WCon{a_b2, a_3}:
                                      match a_3:
                                        case WCon{a_b3, a_4}:
                                          match a_4:
                                            case WCon{a_b4, a_5}:
                                              match a_5:
                                                case WNil{}:
                                                  match b:
                                                    case WCon{b_b0, b_1}:
                                                      match b_1:
                                                        case WCon{b_b1, b_2}:
                                                          match b_2:
                                                            case WCon{b_b2, b_3}:
                                                              match b_3:
                                                                case WCon{b_b3, b_4}:
                                                                  match b_4:
                                                                    case WCon{b_b4, b_5}:
                                                                      match b_5:
                                                                        case WNil{}:
                                                                          {==}

def de_ISllx(+d: Word(5n), +a: Word(5n), +sh: Word(5n)) -> {I.decode_raw(I.encode(I.ISllx{d, a, sh})) == I.ISllx{d, a, sh} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          match a:
                            case WCon{a_b0, a_1}:
                              match a_1:
                                case WCon{a_b1, a_2}:
                                  match a_2:
                                    case WCon{a_b2, a_3}:
                                      match a_3:
                                        case WCon{a_b3, a_4}:
                                          match a_4:
                                            case WCon{a_b4, a_5}:
                                              match a_5:
                                                case WNil{}:
                                                  match sh:
                                                    case WCon{sh_b0, sh_1}:
                                                      match sh_1:
                                                        case WCon{sh_b1, sh_2}:
                                                          match sh_2:
                                                            case WCon{sh_b2, sh_3}:
                                                              match sh_3:
                                                                case WCon{sh_b3, sh_4}:
                                                                  match sh_4:
                                                                    case WCon{sh_b4, sh_5}:
                                                                      match sh_5:
                                                                        case WNil{}:
                                                                          {==}

def de_ISrlx(+d: Word(5n), +a: Word(5n), +sh: Word(5n)) -> {I.decode_raw(I.encode(I.ISrlx{d, a, sh})) == I.ISrlx{d, a, sh} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          match a:
                            case WCon{a_b0, a_1}:
                              match a_1:
                                case WCon{a_b1, a_2}:
                                  match a_2:
                                    case WCon{a_b2, a_3}:
                                      match a_3:
                                        case WCon{a_b3, a_4}:
                                          match a_4:
                                            case WCon{a_b4, a_5}:
                                              match a_5:
                                                case WNil{}:
                                                  match sh:
                                                    case WCon{sh_b0, sh_1}:
                                                      match sh_1:
                                                        case WCon{sh_b1, sh_2}:
                                                          match sh_2:
                                                            case WCon{sh_b2, sh_3}:
                                                              match sh_3:
                                                                case WCon{sh_b3, sh_4}:
                                                                  match sh_4:
                                                                    case WCon{sh_b4, sh_5}:
                                                                      match sh_5:
                                                                        case WNil{}:
                                                                          {==}

def de_ISwap(+a: Word(5n), +b: Word(5n)) -> {I.decode_raw(I.encode(I.ISwap{a, b})) == I.ISwap{a, b} : I.Instr}:
  match a:
    case WCon{a_b0, a_1}:
      match a_1:
        case WCon{a_b1, a_2}:
          match a_2:
            case WCon{a_b2, a_3}:
              match a_3:
                case WCon{a_b3, a_4}:
                  match a_4:
                    case WCon{a_b4, a_5}:
                      match a_5:
                        case WNil{}:
                          match b:
                            case WCon{b_b0, b_1}:
                              match b_1:
                                case WCon{b_b1, b_2}:
                                  match b_2:
                                    case WCon{b_b2, b_3}:
                                      match b_3:
                                        case WCon{b_b3, b_4}:
                                          match b_4:
                                            case WCon{b_b4, b_5}:
                                              match b_5:
                                                case WNil{}:
                                                  {==}

def de_ICswap(+c: Word(5n), +a: Word(5n), +b: Word(5n)) -> {I.decode_raw(I.encode(I.ICswap{c, a, b})) == I.ICswap{c, a, b} : I.Instr}:
  match c:
    case WCon{c_b0, c_1}:
      match c_1:
        case WCon{c_b1, c_2}:
          match c_2:
            case WCon{c_b2, c_3}:
              match c_3:
                case WCon{c_b3, c_4}:
                  match c_4:
                    case WCon{c_b4, c_5}:
                      match c_5:
                        case WNil{}:
                          match a:
                            case WCon{a_b0, a_1}:
                              match a_1:
                                case WCon{a_b1, a_2}:
                                  match a_2:
                                    case WCon{a_b2, a_3}:
                                      match a_3:
                                        case WCon{a_b3, a_4}:
                                          match a_4:
                                            case WCon{a_b4, a_5}:
                                              match a_5:
                                                case WNil{}:
                                                  match b:
                                                    case WCon{b_b0, b_1}:
                                                      match b_1:
                                                        case WCon{b_b1, b_2}:
                                                          match b_2:
                                                            case WCon{b_b2, b_3}:
                                                              match b_3:
                                                                case WCon{b_b3, b_4}:
                                                                  match b_4:
                                                                    case WCon{b_b4, b_5}:
                                                                      match b_5:
                                                                        case WNil{}:
                                                                          {==}

def de_IExch(+d: Word(5n), +a: Word(5n)) -> {I.decode_raw(I.encode(I.IExch{d, a})) == I.IExch{d, a} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          match a:
                            case WCon{a_b0, a_1}:
                              match a_1:
                                case WCon{a_b1, a_2}:
                                  match a_2:
                                    case WCon{a_b2, a_3}:
                                      match a_3:
                                        case WCon{a_b3, a_4}:
                                          match a_4:
                                            case WCon{a_b4, a_5}:
                                              match a_5:
                                                case WNil{}:
                                                  {==}

def de_IMxor(+d: Word(5n), +a: Word(5n)) -> {I.decode_raw(I.encode(I.IMxor{d, a})) == I.IMxor{d, a} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          match a:
                            case WCon{a_b0, a_1}:
                              match a_1:
                                case WCon{a_b1, a_2}:
                                  match a_2:
                                    case WCon{a_b2, a_3}:
                                      match a_3:
                                        case WCon{a_b3, a_4}:
                                          match a_4:
                                            case WCon{a_b4, a_5}:
                                              match a_5:
                                                case WNil{}:
                                                  {==}

def de_IBnz(+s: Word(5n), +off: Word(16n)) -> {I.decode_raw(I.encode(I.IBnz{s, off})) == I.IBnz{s, off} : I.Instr}:
  match s:
    case WCon{s_b0, s_1}:
      match s_1:
        case WCon{s_b1, s_2}:
          match s_2:
            case WCon{s_b2, s_3}:
              match s_3:
                case WCon{s_b3, s_4}:
                  match s_4:
                    case WCon{s_b4, s_5}:
                      match s_5:
                        case WNil{}:
                          match off:
                            case WCon{off_b0, off_1}:
                              match off_1:
                                case WCon{off_b1, off_2}:
                                  match off_2:
                                    case WCon{off_b2, off_3}:
                                      match off_3:
                                        case WCon{off_b3, off_4}:
                                          match off_4:
                                            case WCon{off_b4, off_5}:
                                              match off_5:
                                                case WCon{off_b5, off_6}:
                                                  match off_6:
                                                    case WCon{off_b6, off_7}:
                                                      match off_7:
                                                        case WCon{off_b7, off_8}:
                                                          match off_8:
                                                            case WCon{off_b8, off_9}:
                                                              match off_9:
                                                                case WCon{off_b9, off_10}:
                                                                  match off_10:
                                                                    case WCon{off_b10, off_11}:
                                                                      match off_11:
                                                                        case WCon{off_b11, off_12}:
                                                                          match off_12:
                                                                            case WCon{off_b12, off_13}:
                                                                              match off_13:
                                                                                case WCon{off_b13, off_14}:
                                                                                  match off_14:
                                                                                    case WCon{off_b14, off_15}:
                                                                                      match off_15:
                                                                                        case WCon{off_b15, off_16}:
                                                                                          match off_16:
                                                                                            case WNil{}:
                                                                                              {==}

def de_ICbnz(+s: Word(5n), +off: Word(16n)) -> {I.decode_raw(I.encode(I.ICbnz{s, off})) == I.ICbnz{s, off} : I.Instr}:
  match s:
    case WCon{s_b0, s_1}:
      match s_1:
        case WCon{s_b1, s_2}:
          match s_2:
            case WCon{s_b2, s_3}:
              match s_3:
                case WCon{s_b3, s_4}:
                  match s_4:
                    case WCon{s_b4, s_5}:
                      match s_5:
                        case WNil{}:
                          match off:
                            case WCon{off_b0, off_1}:
                              match off_1:
                                case WCon{off_b1, off_2}:
                                  match off_2:
                                    case WCon{off_b2, off_3}:
                                      match off_3:
                                        case WCon{off_b3, off_4}:
                                          match off_4:
                                            case WCon{off_b4, off_5}:
                                              match off_5:
                                                case WCon{off_b5, off_6}:
                                                  match off_6:
                                                    case WCon{off_b6, off_7}:
                                                      match off_7:
                                                        case WCon{off_b7, off_8}:
                                                          match off_8:
                                                            case WCon{off_b8, off_9}:
                                                              match off_9:
                                                                case WCon{off_b9, off_10}:
                                                                  match off_10:
                                                                    case WCon{off_b10, off_11}:
                                                                      match off_11:
                                                                        case WCon{off_b11, off_12}:
                                                                          match off_12:
                                                                            case WCon{off_b12, off_13}:
                                                                              match off_13:
                                                                                case WCon{off_b13, off_14}:
                                                                                  match off_14:
                                                                                    case WCon{off_b14, off_15}:
                                                                                      match off_15:
                                                                                        case WCon{off_b15, off_16}:
                                                                                          match off_16:
                                                                                            case WNil{}:
                                                                                              {==}

def de_IBgtz(+s: Word(5n), +off: Word(16n)) -> {I.decode_raw(I.encode(I.IBgtz{s, off})) == I.IBgtz{s, off} : I.Instr}:
  match s:
    case WCon{s_b0, s_1}:
      match s_1:
        case WCon{s_b1, s_2}:
          match s_2:
            case WCon{s_b2, s_3}:
              match s_3:
                case WCon{s_b3, s_4}:
                  match s_4:
                    case WCon{s_b4, s_5}:
                      match s_5:
                        case WNil{}:
                          match off:
                            case WCon{off_b0, off_1}:
                              match off_1:
                                case WCon{off_b1, off_2}:
                                  match off_2:
                                    case WCon{off_b2, off_3}:
                                      match off_3:
                                        case WCon{off_b3, off_4}:
                                          match off_4:
                                            case WCon{off_b4, off_5}:
                                              match off_5:
                                                case WCon{off_b5, off_6}:
                                                  match off_6:
                                                    case WCon{off_b6, off_7}:
                                                      match off_7:
                                                        case WCon{off_b7, off_8}:
                                                          match off_8:
                                                            case WCon{off_b8, off_9}:
                                                              match off_9:
                                                                case WCon{off_b9, off_10}:
                                                                  match off_10:
                                                                    case WCon{off_b10, off_11}:
                                                                      match off_11:
                                                                        case WCon{off_b11, off_12}:
                                                                          match off_12:
                                                                            case WCon{off_b12, off_13}:
                                                                              match off_13:
                                                                                case WCon{off_b13, off_14}:
                                                                                  match off_14:
                                                                                    case WCon{off_b14, off_15}:
                                                                                      match off_15:
                                                                                        case WCon{off_b15, off_16}:
                                                                                          match off_16:
                                                                                            case WNil{}:
                                                                                              {==}

def de_ICbgtz(+s: Word(5n), +off: Word(16n)) -> {I.decode_raw(I.encode(I.ICbgtz{s, off})) == I.ICbgtz{s, off} : I.Instr}:
  match s:
    case WCon{s_b0, s_1}:
      match s_1:
        case WCon{s_b1, s_2}:
          match s_2:
            case WCon{s_b2, s_3}:
              match s_3:
                case WCon{s_b3, s_4}:
                  match s_4:
                    case WCon{s_b4, s_5}:
                      match s_5:
                        case WNil{}:
                          match off:
                            case WCon{off_b0, off_1}:
                              match off_1:
                                case WCon{off_b1, off_2}:
                                  match off_2:
                                    case WCon{off_b2, off_3}:
                                      match off_3:
                                        case WCon{off_b3, off_4}:
                                          match off_4:
                                            case WCon{off_b4, off_5}:
                                              match off_5:
                                                case WCon{off_b5, off_6}:
                                                  match off_6:
                                                    case WCon{off_b6, off_7}:
                                                      match off_7:
                                                        case WCon{off_b7, off_8}:
                                                          match off_8:
                                                            case WCon{off_b8, off_9}:
                                                              match off_9:
                                                                case WCon{off_b9, off_10}:
                                                                  match off_10:
                                                                    case WCon{off_b10, off_11}:
                                                                      match off_11:
                                                                        case WCon{off_b11, off_12}:
                                                                          match off_12:
                                                                            case WCon{off_b12, off_13}:
                                                                              match off_13:
                                                                                case WCon{off_b13, off_14}:
                                                                                  match off_14:
                                                                                    case WCon{off_b14, off_15}:
                                                                                      match off_15:
                                                                                        case WCon{off_b15, off_16}:
                                                                                          match off_16:
                                                                                            case WNil{}:
                                                                                              {==}

def de_IBra(+off: Word(26n)) -> {I.decode_raw(I.encode(I.IBra{off})) == I.IBra{off} : I.Instr}:
  match off:
    case WCon{off_b0, off_1}:
      match off_1:
        case WCon{off_b1, off_2}:
          match off_2:
            case WCon{off_b2, off_3}:
              match off_3:
                case WCon{off_b3, off_4}:
                  match off_4:
                    case WCon{off_b4, off_5}:
                      match off_5:
                        case WCon{off_b5, off_6}:
                          match off_6:
                            case WCon{off_b6, off_7}:
                              match off_7:
                                case WCon{off_b7, off_8}:
                                  match off_8:
                                    case WCon{off_b8, off_9}:
                                      match off_9:
                                        case WCon{off_b9, off_10}:
                                          match off_10:
                                            case WCon{off_b10, off_11}:
                                              match off_11:
                                                case WCon{off_b11, off_12}:
                                                  match off_12:
                                                    case WCon{off_b12, off_13}:
                                                      match off_13:
                                                        case WCon{off_b13, off_14}:
                                                          match off_14:
                                                            case WCon{off_b14, off_15}:
                                                              match off_15:
                                                                case WCon{off_b15, off_16}:
                                                                  match off_16:
                                                                    case WCon{off_b16, off_17}:
                                                                      match off_17:
                                                                        case WCon{off_b17, off_18}:
                                                                          match off_18:
                                                                            case WCon{off_b18, off_19}:
                                                                              match off_19:
                                                                                case WCon{off_b19, off_20}:
                                                                                  match off_20:
                                                                                    case WCon{off_b20, off_21}:
                                                                                      match off_21:
                                                                                        case WCon{off_b21, off_22}:
                                                                                          match off_22:
                                                                                            case WCon{off_b22, off_23}:
                                                                                              match off_23:
                                                                                                case WCon{off_b23, off_24}:
                                                                                                  match off_24:
                                                                                                    case WCon{off_b24, off_25}:
                                                                                                      match off_25:
                                                                                                        case WCon{off_b25, off_26}:
                                                                                                          match off_26:
                                                                                                            case WNil{}:
                                                                                                              {==}

def de_ICbra(+off: Word(26n)) -> {I.decode_raw(I.encode(I.ICbra{off})) == I.ICbra{off} : I.Instr}:
  match off:
    case WCon{off_b0, off_1}:
      match off_1:
        case WCon{off_b1, off_2}:
          match off_2:
            case WCon{off_b2, off_3}:
              match off_3:
                case WCon{off_b3, off_4}:
                  match off_4:
                    case WCon{off_b4, off_5}:
                      match off_5:
                        case WCon{off_b5, off_6}:
                          match off_6:
                            case WCon{off_b6, off_7}:
                              match off_7:
                                case WCon{off_b7, off_8}:
                                  match off_8:
                                    case WCon{off_b8, off_9}:
                                      match off_9:
                                        case WCon{off_b9, off_10}:
                                          match off_10:
                                            case WCon{off_b10, off_11}:
                                              match off_11:
                                                case WCon{off_b11, off_12}:
                                                  match off_12:
                                                    case WCon{off_b12, off_13}:
                                                      match off_13:
                                                        case WCon{off_b13, off_14}:
                                                          match off_14:
                                                            case WCon{off_b14, off_15}:
                                                              match off_15:
                                                                case WCon{off_b15, off_16}:
                                                                  match off_16:
                                                                    case WCon{off_b16, off_17}:
                                                                      match off_17:
                                                                        case WCon{off_b17, off_18}:
                                                                          match off_18:
                                                                            case WCon{off_b18, off_19}:
                                                                              match off_19:
                                                                                case WCon{off_b19, off_20}:
                                                                                  match off_20:
                                                                                    case WCon{off_b20, off_21}:
                                                                                      match off_21:
                                                                                        case WCon{off_b21, off_22}:
                                                                                          match off_22:
                                                                                            case WCon{off_b22, off_23}:
                                                                                              match off_23:
                                                                                                case WCon{off_b23, off_24}:
                                                                                                  match off_24:
                                                                                                    case WCon{off_b24, off_25}:
                                                                                                      match off_25:
                                                                                                        case WCon{off_b25, off_26}:
                                                                                                          match off_26:
                                                                                                            case WNil{}:
                                                                                                              {==}

def de_ISwapbr(+d: Word(5n)) -> {I.decode_raw(I.encode(I.ISwapbr{d})) == I.ISwapbr{d} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          {==}

def de_IPark(+d: Word(5n)) -> {I.decode_raw(I.encode(I.IPark{d})) == I.IPark{d} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          {==}

def de_IWake(+d: Word(5n)) -> {I.decode_raw(I.encode(I.IWake{d})) == I.IWake{d} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          {==}

def de_IParkz(+d: Word(5n)) -> {I.decode_raw(I.encode(I.IParkz{d})) == I.IParkz{d} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          {==}

def de_IWakez(+d: Word(5n)) -> {I.decode_raw(I.encode(I.IWakez{d})) == I.IWakez{d} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          {==}

def de_IBurn(+d: Word(5n)) -> {I.decode_raw(I.encode(I.IBurn{d})) == I.IBurn{d} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          {==}

def de_IIn(+d: Word(5n)) -> {I.decode_raw(I.encode(I.IIn{d})) == I.IIn{d} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          {==}

def de_IOut(+s: Word(5n)) -> {I.decode_raw(I.encode(I.IOut{s})) == I.IOut{s} : I.Instr}:
  match s:
    case WCon{s_b0, s_1}:
      match s_1:
        case WCon{s_b1, s_2}:
          match s_2:
            case WCon{s_b2, s_3}:
              match s_3:
                case WCon{s_b3, s_4}:
                  match s_4:
                    case WCon{s_b4, s_5}:
                      match s_5:
                        case WNil{}:
                          {==}

def de_IIllegal() -> {I.decode_raw(I.encode(I.IIllegal{})) == I.IIllegal{} : I.Instr}:
  {==}

def de_IRotl(+d: Word(5n), +sh: Word(5n)) -> {I.decode_raw(I.encode(I.IRotl{d, sh})) == I.IRotl{d, sh} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          match sh:
                            case WCon{sh_b0, sh_1}:
                              match sh_1:
                                case WCon{sh_b1, sh_2}:
                                  match sh_2:
                                    case WCon{sh_b2, sh_3}:
                                      match sh_3:
                                        case WCon{sh_b3, sh_4}:
                                          match sh_4:
                                            case WCon{sh_b4, sh_5}:
                                              match sh_5:
                                                case WNil{}:
                                                  {==}

def de_IRotr(+d: Word(5n), +sh: Word(5n)) -> {I.decode_raw(I.encode(I.IRotr{d, sh})) == I.IRotr{d, sh} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          match sh:
                            case WCon{sh_b0, sh_1}:
                              match sh_1:
                                case WCon{sh_b1, sh_2}:
                                  match sh_2:
                                    case WCon{sh_b2, sh_3}:
                                      match sh_3:
                                        case WCon{sh_b3, sh_4}:
                                          match sh_4:
                                            case WCon{sh_b4, sh_5}:
                                              match sh_5:
                                                case WNil{}:
                                                  {==}

def de_ISltux(+d: Word(5n), +a: Word(5n), +b: Word(5n)) -> {I.decode_raw(I.encode(I.ISltux{d, a, b})) == I.ISltux{d, a, b} : I.Instr}:
  match d:
    case WCon{d_b0, d_1}:
      match d_1:
        case WCon{d_b1, d_2}:
          match d_2:
            case WCon{d_b2, d_3}:
              match d_3:
                case WCon{d_b3, d_4}:
                  match d_4:
                    case WCon{d_b4, d_5}:
                      match d_5:
                        case WNil{}:
                          match a:
                            case WCon{a_b0, a_1}:
                              match a_1:
                                case WCon{a_b1, a_2}:
                                  match a_2:
                                    case WCon{a_b2, a_3}:
                                      match a_3:
                                        case WCon{a_b3, a_4}:
                                          match a_4:
                                            case WCon{a_b4, a_5}:
                                              match a_5:
                                                case WNil{}:
                                                  match b:
                                                    case WCon{b_b0, b_1}:
                                                      match b_1:
                                                        case WCon{b_b1, b_2}:
                                                          match b_2:
                                                            case WCon{b_b2, b_3}:
                                                              match b_3:
                                                                case WCon{b_b3, b_4}:
                                                                  match b_4:
                                                                    case WCon{b_b4, b_5}:
                                                                      match b_5:
                                                                        case WNil{}:
                                                                          {==}

def raw_enc(+i: I.Instr) -> {I.decode_raw(I.encode(i)) == i : I.Instr}:
  match i:
    case I.IHalt{}:
      de_IHalt()
    case I.IAdd{d, s}:
      de_IAdd(d, s)
    case I.ISub{d, s}:
      de_ISub(d, s)
    case I.IXor{d, s}:
      de_IXor(d, s)
    case I.INeg{d}:
      de_INeg(d)
    case I.IAddi{d, imm}:
      de_IAddi(d, imm)
    case I.IXori{d, imm}:
      de_IXori(d, imm)
    case I.IAndx{d, a, b}:
      de_IAndx(d, a, b)
    case I.IOrx{d, a, b}:
      de_IOrx(d, a, b)
    case I.IMac{d, a, b}:
      de_IMac(d, a, b)
    case I.ISllx{d, a, sh}:
      de_ISllx(d, a, sh)
    case I.ISrlx{d, a, sh}:
      de_ISrlx(d, a, sh)
    case I.ISwap{a, b}:
      de_ISwap(a, b)
    case I.ICswap{c, a, b}:
      de_ICswap(c, a, b)
    case I.IExch{d, a}:
      de_IExch(d, a)
    case I.IMxor{d, a}:
      de_IMxor(d, a)
    case I.IBnz{s, off}:
      de_IBnz(s, off)
    case I.ICbnz{s, off}:
      de_ICbnz(s, off)
    case I.IBgtz{s, off}:
      de_IBgtz(s, off)
    case I.ICbgtz{s, off}:
      de_ICbgtz(s, off)
    case I.IBra{off}:
      de_IBra(off)
    case I.ICbra{off}:
      de_ICbra(off)
    case I.ISwapbr{d}:
      de_ISwapbr(d)
    case I.IPark{d}:
      de_IPark(d)
    case I.IWake{d}:
      de_IWake(d)
    case I.IParkz{d}:
      de_IParkz(d)
    case I.IWakez{d}:
      de_IWakez(d)
    case I.IBurn{d}:
      de_IBurn(d)
    case I.IIn{d}:
      de_IIn(d)
    case I.IOut{s}:
      de_IOut(s)
    case I.IRotl{d, sh}:
      de_IRotl(d, sh)
    case I.IRotr{d, sh}:
      de_IRotr(d, sh)
    case I.ISltux{d, a, b}:
      de_ISltux(d, a, b)
    case I.IIllegal{}:
      de_IIllegal()

# Examples and horizons
# ---------------------

def Laws.example_runs():
  {==}

def Laws.example_back():
  {==}

def Laws.example_call_runs():
  {==}

def Laws.example_call_back():
  {==}

def Laws.example_nest_runs():
  {==}

def Laws.example_nest_back():
  {==}

def Laws.horizon_bwd(i, m, h):
  match i:
    case I.IHalt{}:
      %h : BD(_, {I.bwd(I.IHalt{}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IAdd{d, s}:
      %h : BD(_, {I.bwd(I.IAdd{d, s}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.ISub{d, s}:
      %h : BD(_, {I.bwd(I.ISub{d, s}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IXor{d, s}:
      %h : BD(_, {I.bwd(I.IXor{d, s}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.INeg{d}:
      %h : BD(_, {I.bwd(I.INeg{d}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IAddi{d, imm}:
      %h : BD(_, {I.bwd(I.IAddi{d, imm}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IXori{d, imm}:
      %h : BD(_, {I.bwd(I.IXori{d, imm}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IAndx{d, a, b}:
      %h : BD(_, {I.bwd(I.IAndx{d, a, b}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IOrx{d, a, b}:
      %h : BD(_, {I.bwd(I.IOrx{d, a, b}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IMac{d, a, b}:
      %h : BD(_, {I.bwd(I.IMac{d, a, b}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.ISllx{d, a, sh}:
      %h : BD(_, {I.bwd(I.ISllx{d, a, sh}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.ISrlx{d, a, sh}:
      %h : BD(_, {I.bwd(I.ISrlx{d, a, sh}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.ISwap{a, b}:
      %h : BD(_, {I.bwd(I.ISwap{a, b}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.ICswap{c, a, b}:
      %h : BD(_, {I.bwd(I.ICswap{c, a, b}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IExch{d, a}:
      %h : BD(_, {I.bwd(I.IExch{d, a}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IMxor{d, a}:
      %h : BD(_, {I.bwd(I.IMxor{d, a}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IBnz{s, off}:
      %h : BD(_, {I.bwd(I.IBnz{s, off}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.ICbnz{s, off}:
      %h : BD(_, {I.bwd(I.ICbnz{s, off}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IBgtz{s, off}:
      %h : BD(_, {I.bwd(I.IBgtz{s, off}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.ICbgtz{s, off}:
      %h : BD(_, {I.bwd(I.ICbgtz{s, off}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IBra{off}:
      %h : BD(_, {I.bwd(I.IBra{off}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.ICbra{off}:
      %h : BD(_, {I.bwd(I.ICbra{off}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.ISwapbr{d}:
      %h : BD(_, {I.bwd(I.ISwapbr{d}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IPark{d}:
      %h : BD(_, {I.bwd(I.IPark{d}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IWake{d}:
      %h : BD(_, {I.bwd(I.IWake{d}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IParkz{d}:
      %h : BD(_, {I.bwd(I.IParkz{d}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IWakez{d}:
      %h : BD(_, {I.bwd(I.IWakez{d}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IBurn{d}:
      {==}
    case I.IIn{d}:
      {==}
    case I.IOut{s}:
      {==}
    case I.IRotl{d, sh}:
      %h : BD(_, {I.bwd(I.IRotl{d, sh}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IRotr{d, sh}:
      %h : BD(_, {I.bwd(I.IRotr{d, sh}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.ISltux{d, a, b}:
      %h : BD(_, {I.bwd(I.ISltux{d, a, b}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}
    case I.IIllegal{}:
      %h : BD(_, {I.bwd(I.IIllegal{}, m) == I.Stop{I.THorizon{}, m} : I.Res}, Unit)
      Unit{}

# Bool, Nat and word facts
# ------------------------

def not_false(b: Bool, +h: {Bool.not(b) == False{} : Bool}) -> {b == True{} : Bool}:
  match b:
    case True{}:
      {==}
    case False{}:
      %h : BD(_, Unit, {False{} == True{} : Bool})
      Unit{}

def or_false_r(a: Bool, -b: Bool, +h: {Bool.or(a, b) == False{} : Bool}) -> {b == False{} : Bool}:
  match a:
    case False{}:
      h
    case True{}:
      %h : BD(_, Unit, {b == False{} : Bool})
      Unit{}

def beq_refl(b: Bool) -> {I.beq(b, b) == True{} : Bool}:
  match b:
    case True{}:
      {==}
    case False{}:
      {==}

def beq_sound(x: Bool, y: Bool, +h: {I.beq(x, y) == True{} : Bool}) -> {x == y : Bool}:
  match x y:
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

def weq_refl(+n: Nat, +w: Word(n)) -> {I.weq(n, w, w) == True{} : Bool}:
  match n:
    case 0n:
      {==}
    case 1n+p:
      match w:
        case WCon{b, t}:
          %Equal.sym(Bool, I.beq(b, b), True{}, beq_refl(b)) : {Bool.and(_, I.weq(p, t, t)) == True{} : Bool}
          weq_refl(p, t)

def weq_sound(+n: Nat, +a: Word(n), +b: Word(n), +h: {I.weq(n, a, b) == True{} : Bool}) -> {a == b : Word(n)}:
  match n:
    case 0n:
      match a b:
        case WNil{} WNil{}:
          {==}
    case 1n+p:
      match a b:
        case WCon{x, s} WCon{y, t}:
          %beq_sound(x, y, and_true_l(I.beq(x, y), I.weq(p, s, t), h)) : {WCon{x, s} == WCon{_, t} : Word(1n+p)}
          %weq_sound(p, s, t, and_true_r(I.beq(x, y), I.weq(p, s, t), h)) : {WCon{x, s} == WCon{x, _} : Word(1n+p)}
          {==}

def nz_false(+n: Nat, +w: Word(n), +h: {I.nonzero(n, w) == False{} : Bool}) -> {w == Word.zero(n) : Word(n)}:
  match n:
    case 0n:
      match w:
        case WNil{}:
          {==}
    case 1n+p:
      match w:
        case WCon{b, t}:
          %Equal.sym(Bool, b, False{}, or_false_l(b, I.nonzero(p, t), h)) : {WCon{_, t} == Word.zero(1n+p) : Word(1n+p)}
          %Equal.sym(Word(p), t, Word.zero(p), nz_false(p, t, or_false_r(b, I.nonzero(p, t), h))) : {WCon{False{}, _} == Word.zero(1n+p) : Word(1n+p)}
          {==}

def isz_sound(+w: Word(32n), +h: {I.isz(w) == True{} : Bool}) -> {w == Word.zero(32n) : Word(32n)}:
  nz_false(32n, w, not_true(I.nonzero(32n, w), h))

def double_nz(+x: Nat, +h: {I.same(x, 0n) == False{} : Bool}) -> {I.same(Nat.double(x), 0n) == False{} : Bool}:
  match x:
    case 0n:
      %h : BD(_, Unit, {I.same(0n, 0n) == False{} : Bool})
      Unit{}
    case 1n+p:
      {==}

def nz_to_nat(+n: Nat, +w: Word(n), +h: {I.nonzero(n, w) == True{} : Bool}) -> {I.same(Word.to_nat(n, w), 0n) == False{} : Bool}:
  match n:
    case 0n:
      match w:
        case WNil{}:
          %h : BD(_, {I.same(0n, 0n) == False{} : Bool}, Unit)
          Unit{}
    case 1n+p:
      match w:
        case WCon{b, t}:
          match b:
            case True{}:
              {==}
            case False{}:
              double_nz(Word.to_nat(p, t), nz_to_nat(p, t, h))

# a register field that is not r0 has a non-zero number
def reg_nz(+r: Word(5n), +h: {I.zero_reg(r) == False{} : Bool}) -> {I.same(I.rn(r), 0n) == False{} : Bool}:
  nz_to_nat(5n, r, not_false(I.nonzero(5n, r), h))

def same_refl(+x: Nat) -> {I.same(x, x) == True{} : Bool}:
  match x:
    case 0n:
      {==}
    case 1n+p:
      same_refl(p)

def same_sym(+x: Nat, +y: Nat) -> {I.same(x, y) == I.same(y, x) : Bool}:
  match x y:
    case 0n 0n:
      {==}
    case 0n 1n+q:
      {==}
    case 1n+p 0n:
      {==}
    case 1n+p 1n+q:
      same_sym(p, q)

# Lists of words
# --------------

def get_set(+s: I.WList, +i: Nat, +v: Word(32n), +h: {I.lt(i, I.len(s)) == True{} : Bool}) -> {I.get(I.set(s, i, v), i) == v : Word(32n)}:
  match s:
    case I.WNil0{}:
      match i:
        case 0n:
          %h : BD(_, {I.get(I.set(I.WNil0{}, 0n, v), 0n) == v : Word(32n)}, Unit)
          Unit{}
        case 1n+p:
          %h : BD(_, {I.get(I.set(I.WNil0{}, 1n+p, v), 1n+p) == v : Word(32n)}, Unit)
          Unit{}
    case I.WCons{x, t}:
      match i:
        case 0n:
          {==}
        case 1n+p:
          get_set(t, p, v, h)

def get_set_other(+s: I.WList, +x: Nat, +y: Nat, +v: Word(32n), +ne: {I.same(x, y) == False{} : Bool}) -> {I.get(I.set(s, x, v), y) == I.get(s, y) : Word(32n)}:
  match s:
    case I.WNil0{}:
      {==}
    case I.WCons{h, t}:
      match x y:
        case 0n 0n:
          %ne : BD(_, Unit, {I.get(I.set(I.WCons{h, t}, 0n, v), 0n) == I.get(I.WCons{h, t}, 0n) : Word(32n)})
          Unit{}
        case 0n 1n+q:
          {==}
        case 1n+p 0n:
          {==}
        case 1n+p 1n+q:
          get_set_other(t, p, q, v, ne)

def set_set(+s: I.WList, +i: Nat, +v: Word(32n), +w: Word(32n)) -> {I.set(I.set(s, i, v), i, w) == I.set(s, i, w) : I.WList}:
  match s:
    case I.WNil0{}:
      {==}
    case I.WCons{h, t}:
      match i:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(I.WList, I.WList, r => I.WCons{h, r}, I.set(I.set(t, p, v), p, w), I.set(t, p, w), set_set(t, p, v, w))

def set_get(+s: I.WList, +i: Nat) -> {I.set(s, i, I.get(s, i)) == s : I.WList}:
  match s:
    case I.WNil0{}:
      {==}
    case I.WCons{h, t}:
      match i:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(I.WList, I.WList, r => I.WCons{h, r}, I.set(t, p, I.get(t, p)), t, set_get(t, p))

def set_comm(+s: I.WList, +x: Nat, +y: Nat, +v: Word(32n), +w: Word(32n), +ne: {I.same(x, y) == False{} : Bool}) ->
  {I.set(I.set(s, x, v), y, w) == I.set(I.set(s, y, w), x, v) : I.WList}:
  match s:
    case I.WNil0{}:
      {==}
    case I.WCons{h, t}:
      match x y:
        case 0n 0n:
          %ne : BD(_, Unit, {I.set(I.set(I.WCons{h, t}, 0n, v), 0n, w) == I.set(I.set(I.WCons{h, t}, 0n, w), 0n, v) : I.WList})
          Unit{}
        case 0n 1n+q:
          {==}
        case 1n+p 0n:
          {==}
        case 1n+p 1n+q:
          Equal.cong(I.WList, I.WList, r => I.WCons{h, r}, I.set(I.set(t, p, v), q, w), I.set(I.set(t, q, w), p, v), set_comm(t, p, q, v, w, ne))

def len_set(+s: I.WList, +i: Nat, +v: Word(32n)) -> {I.len(I.set(s, i, v)) == I.len(s) : Nat}:
  match s:
    case I.WNil0{}:
      {==}
    case I.WCons{h, t}:
      match i:
        case 0n:
          {==}
        case 1n+p:
          Equal.cong(Nat, Nat, n => 1n+n, I.len(I.set(t, p, v)), I.len(t), len_set(t, p, v))

# registers: r0 reads 0
def rget_set(+s: I.WList, +i: Nat, +v: Word(32n), +h: {I.lt(i, I.len(s)) == True{} : Bool}, +nz: {I.same(i, 0n) == False{} : Bool}) ->
  {I.rget(I.set(s, i, v), i) == v : Word(32n)}:
  match i:
    case 0n:
      %nz : BD(_, Unit, {I.rget(I.set(s, 0n, v), 0n) == v : Word(32n)})
      Unit{}
    case 1n+p:
      get_set(s, 1n+p, v, h)

def rget_set_other(+s: I.WList, +x: Nat, +y: Nat, +v: Word(32n), +ne: {I.same(x, y) == False{} : Bool}) ->
  {I.rget(I.set(s, x, v), y) == I.rget(s, y) : Word(32n)}:
  match y:
    case 0n:
      {==}
    case 1n+q:
      get_set_other(s, x, 1n+q, v, ne)

def set_rget(+s: I.WList, +i: Nat, +nz: {I.same(i, 0n) == False{} : Bool}) -> {I.set(s, i, I.rget(s, i)) == s : I.WList}:
  match i:
    case 0n:
      %nz : BD(_, Unit, {I.set(s, 0n, I.rget(s, 0n)) == s : I.WList})
      Unit{}
    case 1n+p:
      set_get(s, 1n+p)

# Decoding an encoded instruction (canonical check)
def Laws.decode_encode(i):
  %Equal.sym(I.Instr, I.decode_raw(I.encode(i)), i, raw_enc(i)) : {I.canon(I.weq(32n, I.encode(_), I.encode(i)), _) == i : I.Instr}
  %Equal.sym(Bool, I.weq(32n, I.encode(i), I.encode(i)), True{}, weq_refl(32n, I.encode(i))) : {I.canon(_, i) == i : I.Instr}
  {==}

# The machine
# -----------

def reg_setreg(+m: I.Mach, +r: Word(5n), +v: Word(32n), +ex: {I.rexists(m, r) == True{} : Bool}, +nz: {I.zero_reg(r) == False{} : Bool}) ->
  {I.reg(I.setreg(m, r, v), r) == v : Word(32n)}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      rget_set(regs, I.rn(r), v, and_true_l(I.lt(I.rn(r), I.len(regs)), I.lt(I.rn(r), I.len(pk)), ex), reg_nz(r, nz))

def reg_setreg_other(+m: I.Mach, +x: Word(5n), +y: Word(5n), +v: Word(32n), +ne: {I.rsame(x, y) == False{} : Bool}) ->
  {I.reg(I.setreg(m, x, v), y) == I.reg(m, y) : Word(32n)}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      rget_set_other(regs, I.rn(x), I.rn(y), v, ne)

def setreg_setreg(+m: I.Mach, +r: Word(5n), +v: Word(32n), +w: Word(32n)) -> {I.setreg(I.setreg(m, r, v), r, w) == I.setreg(m, r, w) : I.Mach}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Equal.cong(I.WList, I.Mach, x => I.Mach{pc, br, dir, x, pk, mem, prog, inp, out}, I.set(I.set(regs, I.rn(r), v), I.rn(r), w), I.set(regs, I.rn(r), w), set_set(regs, I.rn(r), v, w))

def setreg_reg(+m: I.Mach, +r: Word(5n), +nz: {I.zero_reg(r) == False{} : Bool}) -> {I.setreg(m, r, I.reg(m, r)) == m : I.Mach}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Equal.cong(I.WList, I.Mach, x => I.Mach{pc, br, dir, x, pk, mem, prog, inp, out}, I.set(regs, I.rn(r), I.rget(regs, I.rn(r))), regs, set_rget(regs, I.rn(r), reg_nz(r, nz)))

def setreg_comm(+m: I.Mach, +x: Word(5n), +y: Word(5n), +v: Word(32n), +w: Word(32n), +ne: {I.rsame(x, y) == False{} : Bool}) ->
  {I.setreg(I.setreg(m, x, v), y, w) == I.setreg(I.setreg(m, y, w), x, v) : I.Mach}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Equal.cong(I.WList, I.Mach, z => I.Mach{pc, br, dir, z, pk, mem, prog, inp, out}, I.set(I.set(regs, I.rn(x), v), I.rn(y), w), I.set(I.set(regs, I.rn(y), w), I.rn(x), v), set_comm(regs, I.rn(x), I.rn(y), v, w, ne))

# writing a register back to its own value after any write restores it
def undo(+m: I.Mach, +r: Word(5n), +x: Word(32n), +y: Word(32n), +nz: {I.zero_reg(r) == False{} : Bool}, +e: {y == I.reg(m, r) : Word(32n)}) ->
  {I.setreg(I.setreg(m, r, x), r, y) == m : I.Mach}:
  %Equal.sym(I.Mach, I.setreg(I.setreg(m, r, x), r, y), I.setreg(m, r, y), setreg_setreg(m, r, x, y)) : {_ == m : I.Mach}
  %Equal.sym(Word(32n), y, I.reg(m, r), e) : {I.setreg(m, r, _) == m : I.Mach}
  setreg_reg(m, r, nz)

def reg_setmem(+m: I.Mach, +a: Nat, +v: Word(32n), +r: Word(5n)) -> {I.reg(I.setmem(m, a, v), r) == I.reg(m, r) : Word(32n)}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def mget_setreg(+m: I.Mach, +r: Word(5n), +v: Word(32n), +a: Nat) -> {I.mget(I.setreg(m, r, v), a) == I.mget(m, a) : Word(32n)}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def mlen_setreg(+m: I.Mach, +r: Word(5n), +v: Word(32n)) -> {I.mlen(I.setreg(m, r, v)) == I.mlen(m) : Nat}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def mlen_setmem(+m: I.Mach, +a: Nat, +v: Word(32n)) -> {I.mlen(I.setmem(m, a, v)) == I.mlen(m) : Nat}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      len_set(mem, a, v)

def mget_setmem(+m: I.Mach, +a: Nat, +v: Word(32n), +h: {I.lt(a, I.mlen(m)) == True{} : Bool}) -> {I.mget(I.setmem(m, a, v), a) == v : Word(32n)}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      get_set(mem, a, v, h)

def setmem_setmem(+m: I.Mach, +a: Nat, +v: Word(32n), +w: Word(32n)) -> {I.setmem(I.setmem(m, a, v), a, w) == I.setmem(m, a, w) : I.Mach}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Equal.cong(I.WList, I.Mach, x => I.Mach{pc, br, dir, regs, pk, x, prog, inp, out}, I.set(I.set(mem, a, v), a, w), I.set(mem, a, w), set_set(mem, a, v, w))

def setmem_mget(+m: I.Mach, +a: Nat) -> {I.setmem(m, a, I.mget(m, a)) == m : I.Mach}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Equal.cong(I.WList, I.Mach, x => I.Mach{pc, br, dir, regs, pk, x, prog, inp, out}, I.set(mem, a, I.get(mem, a)), mem, set_get(mem, a))

def setmem_setreg(+m: I.Mach, +a: Nat, +v: Word(32n), +r: Word(5n), +w: Word(32n)) -> {I.setmem(I.setreg(m, r, w), a, v) == I.setreg(I.setmem(m, a, v), r, w) : I.Mach}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def reg_setbr(+m: I.Mach, +v: Word(32n), +r: Word(5n)) -> {I.reg(I.setbr(m, v), r) == I.reg(m, r) : Word(32n)}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def reg_setpk(+m: I.Mach, +d: Word(5n), +v: Word(32n), +r: Word(5n)) -> {I.reg(I.setpk(m, d, v), r) == I.reg(m, r) : Word(32n)}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def setbr_setbr(+m: I.Mach, +v: Word(32n), +w: Word(32n)) -> {I.setbr(I.setbr(m, v), w) == I.setbr(m, w) : I.Mach}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def setbr_brof(+m: I.Mach) -> {I.setbr(m, I.brof(m)) == m : I.Mach}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def brof_setbr(+m: I.Mach, +v: Word(32n)) -> {I.brof(I.setbr(m, v)) == v : Word(32n)}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def setreg_setbr(+m: I.Mach, +r: Word(5n), +v: Word(32n), +b: Word(32n)) -> {I.setreg(I.setbr(m, b), r, v) == I.setbr(I.setreg(m, r, v), b) : I.Mach}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def brof_setreg(+m: I.Mach, +r: Word(5n), +v: Word(32n)) -> {I.brof(I.setreg(m, r, v)) == I.brof(m) : Word(32n)}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

# Frames: the parts of the state the PC, fetch and register checks read
# ---------------------------------------------------------------------

type F0 is Data:
  F0{pc: Word(32n), prog: I.WList, lr: Nat, lp: Nat, lm: Nat}

def f0(+m: I.Mach) -> F0:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      F0{pc, prog, I.len(regs), I.len(pk), I.len(mem)}

def pkof(+m: I.Mach) -> I.WList:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      pk

def f0pcok(+f: F0) -> Bool:
  match f:
    case F0{pc, prog, lr, lp, lm}:
      I.lt(Word.to_nat(32n, pc), I.len(prog))

def f0fetch(+f: F0) -> I.Instr:
  match f:
    case F0{pc, prog, lr, lp, lm}:
      I.decode(I.get(prog, Word.to_nat(32n, pc)))

def f0all_go(+lr: Nat, +lp: Nat, +rs: I.Regs) -> Bool:
  match rs:
    case I.RNil{}:
      True{}
    case I.RCons{r, t}:
      Bool.and(Bool.and(I.lt(I.rn(r), lr), I.lt(I.rn(r), lp)), f0all_go(lr, lp, t))

def f0all(+f: F0, +rs: I.Regs) -> Bool:
  match f:
    case F0{pc, prog, lr, lp, lm}:
      f0all_go(lr, lp, rs)

def pknp(+pk: I.WList, +rs: I.Regs) -> Bool:
  match rs:
    case I.RNil{}:
      True{}
    case I.RCons{r, t}:
      Bool.and(Bool.not(I.nonzero(32n, I.get(pk, I.rn(r)))), pknp(pk, t))

def pcok_f0(+m: I.Mach) -> {I.pc_ok(m, I.pcof(m)) == f0pcok(f0(m)) : Bool}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def fetch_f0(+m: I.Mach) -> {I.fetch(m) == f0fetch(f0(m)) : I.Instr}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def all_go(+pc: Word(32n), +br: Word(32n), +dir: Bool, +regs: I.WList, +pk: I.WList, +mem: I.WList, +prog: I.WList, +inp: I.WList, +out: I.WList, +rs: I.Regs) ->
  {I.all_exist(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}, rs) == f0all_go(I.len(regs), I.len(pk), rs) : Bool}:
  match rs:
    case I.RNil{}:
      {==}
    case I.RCons{r, t}:
      %Equal.sym(Bool, I.all_exist(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}, t), f0all_go(I.len(regs), I.len(pk), t), all_go(pc, br, dir, regs, pk, mem, prog, inp, out, t)) :
        {Bool.and(Bool.and(I.lt(I.rn(r), I.len(regs)), I.lt(I.rn(r), I.len(pk))), _) == f0all_go(I.len(regs), I.len(pk), I.RCons{r, t}) : Bool}
      {==}

def all_f0(+m: I.Mach, +rs: I.Regs) -> {I.all_exist(m, rs) == f0all(f0(m), rs) : Bool}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      all_go(pc, br, dir, regs, pk, mem, prog, inp, out, rs)

def np_go(+pc: Word(32n), +br: Word(32n), +dir: Bool, +regs: I.WList, +pk: I.WList, +mem: I.WList, +prog: I.WList, +inp: I.WList, +out: I.WList, +rs: I.Regs) ->
  {I.none_parked(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}, rs) == pknp(pk, rs) : Bool}:
  match rs:
    case I.RNil{}:
      {==}
    case I.RCons{r, t}:
      %Equal.sym(Bool, I.none_parked(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}, t), pknp(pk, t), np_go(pc, br, dir, regs, pk, mem, prog, inp, out, t)) :
        {Bool.and(Bool.not(I.nonzero(32n, I.get(pk, I.rn(r)))), _) == pknp(pk, I.RCons{r, t}) : Bool}
      {==}

def np_pk(+m: I.Mach, +rs: I.Regs) -> {I.none_parked(m, rs) == pknp(pkof(m), rs) : Bool}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      np_go(pc, br, dir, regs, pk, mem, prog, inp, out, rs)

# transfers between machines with the same frame
def xfer_pcok(+m1: I.Mach, +m: I.Mach, +e: {f0(m1) == f0(m) : F0}) -> {I.pc_ok(m1, I.pcof(m1)) == I.pc_ok(m, I.pcof(m)) : Bool}:
  Equal.trans(Bool, I.pc_ok(m1, I.pcof(m1)), f0pcok(f0(m)), I.pc_ok(m, I.pcof(m)),
    Equal.trans(Bool, I.pc_ok(m1, I.pcof(m1)), f0pcok(f0(m1)), f0pcok(f0(m)), pcok_f0(m1), Equal.cong(F0, Bool, f => f0pcok(f), f0(m1), f0(m), e)),
    Equal.sym(Bool, I.pc_ok(m, I.pcof(m)), f0pcok(f0(m)), pcok_f0(m)))

def xfer_fetch(+m1: I.Mach, +m: I.Mach, +e: {f0(m1) == f0(m) : F0}) -> {I.fetch(m1) == I.fetch(m) : I.Instr}:
  Equal.trans(I.Instr, I.fetch(m1), f0fetch(f0(m)), I.fetch(m),
    Equal.trans(I.Instr, I.fetch(m1), f0fetch(f0(m1)), f0fetch(f0(m)), fetch_f0(m1), Equal.cong(F0, I.Instr, f => f0fetch(f), f0(m1), f0(m), e)),
    Equal.sym(I.Instr, I.fetch(m), f0fetch(f0(m)), fetch_f0(m)))

def xfer_all(+m1: I.Mach, +m: I.Mach, +rs: I.Regs, +e: {f0(m1) == f0(m) : F0}) -> {I.all_exist(m1, rs) == I.all_exist(m, rs) : Bool}:
  Equal.trans(Bool, I.all_exist(m1, rs), f0all(f0(m), rs), I.all_exist(m, rs),
    Equal.trans(Bool, I.all_exist(m1, rs), f0all(f0(m1), rs), f0all(f0(m), rs), all_f0(m1, rs), Equal.cong(F0, Bool, f => f0all(f, rs), f0(m1), f0(m), e)),
    Equal.sym(Bool, I.all_exist(m, rs), f0all(f0(m), rs), all_f0(m, rs)))

def xfer_np(+m1: I.Mach, +m: I.Mach, +rs: I.Regs, +e: {pkof(m1) == pkof(m) : I.WList}) -> {I.none_parked(m1, rs) == I.none_parked(m, rs) : Bool}:
  Equal.trans(Bool, I.none_parked(m1, rs), pknp(pkof(m), rs), I.none_parked(m, rs),
    Equal.trans(Bool, I.none_parked(m1, rs), pknp(pkof(m1), rs), pknp(pkof(m), rs), np_pk(m1, rs), Equal.cong(I.WList, Bool, p => pknp(p, rs), pkof(m1), pkof(m), e)),
    Equal.sym(Bool, I.none_parked(m, rs), pknp(pkof(m), rs), np_pk(m, rs)))

# frame facts of the state setters
def f0_setreg(+m: I.Mach, +r: Word(5n), +v: Word(32n)) -> {f0(I.setreg(m, r, v)) == f0(m) : F0}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Equal.cong(Nat, F0, n => F0{pc, prog, n, I.len(pk), I.len(mem)}, I.len(I.set(regs, I.rn(r), v)), I.len(regs), len_set(regs, I.rn(r), v))

def f0_setmem(+m: I.Mach, +a: Nat, +v: Word(32n)) -> {f0(I.setmem(m, a, v)) == f0(m) : F0}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Equal.cong(Nat, F0, n => F0{pc, prog, I.len(regs), I.len(pk), n}, I.len(I.set(mem, a, v)), I.len(mem), len_set(mem, a, v))

def f0_setpk(+m: I.Mach, +r: Word(5n), +v: Word(32n)) -> {f0(I.setpk(m, r, v)) == f0(m) : F0}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Equal.cong(Nat, F0, n => F0{pc, prog, I.len(regs), n, I.len(mem)}, I.len(I.set(pk, I.rn(r), v)), I.len(pk), len_set(pk, I.rn(r), v))

def f0_setbr(+m: I.Mach, +v: Word(32n)) -> {f0(I.setbr(m, v)) == f0(m) : F0}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def pk_setreg(+m: I.Mach, +r: Word(5n), +v: Word(32n)) -> {pkof(I.setreg(m, r, v)) == pkof(m) : I.WList}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def pk_setmem(+m: I.Mach, +a: Nat, +v: Word(32n)) -> {pkof(I.setmem(m, a, v)) == pkof(m) : I.WList}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def pk_setbr(+m: I.Mach, +v: Word(32n)) -> {pkof(I.setbr(m, v)) == pkof(m) : I.WList}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def br_setmem(+m: I.Mach, +a: Nat, +v: Word(32n)) -> {I.brof(I.setmem(m, a, v)) == I.brof(m) : Word(32n)}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

# Steps
# -----

# a forward PC advance is undone by the backward step's PC retreat
def bstep_adv(+m1: I.Mach) ->
  {I.bstep(I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1))))) == I.bstep_at(m1, I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1))))) : I.Res}:
  match m1:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      %Equal.sym(Word(32n), Word.sub(32n, Word.add(32n, pc, I.delta(br)), I.delta(br)), pc, add_sub_go(32n, pc, I.delta(br), False{})) :
        {I.bstep_at(I.Mach{_, br, dir, regs, pk, mem, prog, inp, out}, I.Mach{Word.add(32n, pc, I.delta(br)), br, dir, regs, pk, mem, prog, inp, out})
          == I.bstep_at(I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}, I.Mach{Word.add(32n, pc, I.delta(br)), br, dir, regs, pk, mem, prog, inp, out}) : I.Res}
      {==}

# a backward step's PC retreat is undone by the forward advance
def setpc_back(+m2: I.Mach, +pc: Word(32n), +eb: {I.brof(m2) == I.brof(I.setpc(m2, pc)) : Word(32n)}) ->
  {I.setpc(m2, Word.add(32n, Word.sub(32n, pc, I.delta(I.brof(m2))), I.delta(I.brof(m2)))) == I.setpc(m2, pc) : I.Mach}:
  %Equal.sym(Word(32n), Word.add(32n, Word.sub(32n, pc, I.delta(I.brof(m2))), I.delta(I.brof(m2))), pc, sub_add_go(32n, pc, I.delta(I.brof(m2)), True{})) :
    {I.setpc(m2, _) == I.setpc(m2, pc) : I.Mach}
  {==}

# a backward step from a state whose instruction checks pass and whose
# backward effect gives m
def bat(+m1: I.Mach, +m2: I.Mach, +i: I.Instr, +m: I.Mach, +e_pc: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool}, +e_f: {I.fetch(m1) == i : I.Instr},
  +e_a: {I.all_exist(m1, I.operands(i)) == True{} : Bool}, +e_p: {I.bpark_ok(m1, i) == True{} : Bool}, +e_b: {I.bwd(i, m1) == I.Run{m} : I.Res}) ->
  {I.bstep_at(m1, m2) == I.Run{m} : I.Res}:
  %Equal.sym(Bool, I.pc_ok(m1, I.pcof(m1)), True{}, e_pc) : {I.restop(I.chk(_, I.TPc{}, m2, I.bopchk(m1, I.fetch(m1), I.bwd(I.fetch(m1), m1))), m2) == I.Run{m} : I.Res}
  %Equal.sym(I.Instr, I.fetch(m1), i, e_f) : {I.restop(I.chk(True{}, I.TPc{}, m2, I.bopchk(m1, _, I.bwd(_, m1))), m2) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.all_exist(m1, I.operands(i)), True{}, e_a) : {I.restop(I.chk(_, I.TReg{}, m1, I.chk(I.bpark_ok(m1, i), I.TPark{}, m1, I.bwd(i, m1))), m2) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.bpark_ok(m1, i), True{}, e_p) : {I.restop(I.chk(True{}, I.TReg{}, m1, I.chk(_, I.TPark{}, m1, I.bwd(i, m1))), m2) == I.Run{m} : I.Res}
  %Equal.sym(I.Res, I.bwd(i, m1), I.Run{m}, e_b) : {I.restop(_, m2) == I.Run{m} : I.Res}
  {==}

# the backward half of fwd_then_bwd, once the forward effect gave m1
def back_ok(+i: I.Instr, +m: I.Mach, +m1: I.Mach, +fr: {f0(m1) == f0(m) : F0}, +ef: {I.fetch(m) == i : I.Instr}, +e: {I.pc_ok(m, I.pcof(m)) == True{} : Bool},
  +e2: {I.all_exist(m, I.operands(i)) == True{} : Bool}, +bp: {I.bpark_ok(m1, i) == True{} : Bool}, +bw: {I.bwd(i, m1) == I.Run{m} : I.Res}) ->
  {Laws.bres(I.advance(I.Run{m1})) == I.Run{m} : I.Res}:
  %Equal.sym(I.Res, I.bstep(I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1))))), I.bstep_at(m1, I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1))))), bstep_adv(m1)) :
    {_ == I.Run{m} : I.Res}
  bat(m1, I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))), i, m,
    Equal.trans(Bool, I.pc_ok(m1, I.pcof(m1)), I.pc_ok(m, I.pcof(m)), True{}, xfer_pcok(m1, m, fr), e),
    Equal.trans(I.Instr, I.fetch(m1), I.fetch(m), i, xfer_fetch(m1, m, fr), ef),
    Equal.trans(Bool, I.all_exist(m1, I.operands(i)), I.all_exist(m, I.operands(i)), True{}, xfer_all(m1, m, I.operands(i), fr), e2),
    bp, bw)

# the park check of the backward step, for an instruction that does not
# change the park flags or name a parked register in either direction
def bpark_same(+m1: I.Mach, +m: I.Mach, +i: I.Instr, +frp: {pkof(m1) == pkof(m) : I.WList}, +nw: {I.wakes(i) == False{} : Bool}, +nb: {I.bwakes(i) == False{} : Bool},
  +e3: {I.park_ok(m, i) == True{} : Bool}) -> {I.bpark_ok(m1, i) == True{} : Bool}:
  %Equal.sym(Bool, I.bwakes(i), False{}, nb) : {Bool.or(_, I.none_parked(m1, I.operands(i))) == True{} : Bool}
  %Equal.sym(Bool, I.none_parked(m1, I.operands(i)), I.none_parked(m, I.operands(i)), xfer_np(m1, m, I.operands(i), frp)) : {Bool.or(False{}, _) == True{} : Bool}
  %nw : {Bool.or(_, I.none_parked(m, I.operands(i))) == True{} : Bool}
  e3

# Guards
# ------

def chk_ok(c: I.Chk) -> Bool:
  match c:
    case I.Ok{}:
      True{}
    case I.Bad{why}:
      False{}

def first_ok(ok: Bool, +why: I.Why, +rest: I.Chk, +h: {I.first(ok, why, rest) == I.Ok{} : I.Chk}) -> {ok == True{} : Bool}:
  match ok:
    case True{}:
      {==}
    case False{}:
      %Equal.cong(I.Chk, Bool, c => chk_ok(c), I.Bad{why}, I.Ok{}, h) : BD(_, {False{} == True{} : Bool}, Unit)
      Unit{}

def first_rest(ok: Bool, +why: I.Why, +rest: I.Chk, +h: {I.first(ok, why, rest) == I.Ok{} : I.Chk}) -> {rest == I.Ok{} : I.Chk}:
  match ok:
    case True{}:
      h
    case False{}:
      %Equal.cong(I.Chk, Bool, c => chk_ok(c), I.Bad{why}, I.Ok{}, h) : BD(_, {rest == I.Ok{} : I.Chk}, Unit)
      Unit{}

def g1_br(+m: I.Mach, +d: Word(5n), +alias: Bool, +rest: I.Chk, +h: {I.g1(m, d, alias, rest) == I.Ok{} : I.Chk}) -> {I.isz(I.brof(m)) == True{} : Bool}:
  first_ok(I.isz(I.brof(m)), I.TCome{}, I.first(Bool.not(I.zero_reg(d)), I.TZero{}, I.first(Bool.not(alias), I.TAlias{}, rest)), h)

def g1_in(+m: I.Mach, +d: Word(5n), +alias: Bool, +rest: I.Chk, +h: {I.g1(m, d, alias, rest) == I.Ok{} : I.Chk}) ->
  {I.first(Bool.not(I.zero_reg(d)), I.TZero{}, I.first(Bool.not(alias), I.TAlias{}, rest)) == I.Ok{} : I.Chk}:
  first_rest(I.isz(I.brof(m)), I.TCome{}, I.first(Bool.not(I.zero_reg(d)), I.TZero{}, I.first(Bool.not(alias), I.TAlias{}, rest)), h)

def g1_d(+m: I.Mach, +d: Word(5n), +alias: Bool, +rest: I.Chk, +h: {I.g1(m, d, alias, rest) == I.Ok{} : I.Chk}) -> {I.zero_reg(d) == False{} : Bool}:
  not_true(I.zero_reg(d), first_ok(Bool.not(I.zero_reg(d)), I.TZero{}, I.first(Bool.not(alias), I.TAlias{}, rest), g1_in(m, d, alias, rest, h)))

def g1_in2(+m: I.Mach, +d: Word(5n), +alias: Bool, +rest: I.Chk, +h: {I.g1(m, d, alias, rest) == I.Ok{} : I.Chk}) ->
  {I.first(Bool.not(alias), I.TAlias{}, rest) == I.Ok{} : I.Chk}:
  first_rest(Bool.not(I.zero_reg(d)), I.TZero{}, I.first(Bool.not(alias), I.TAlias{}, rest), g1_in(m, d, alias, rest, h))

def g1_alias(+m: I.Mach, +d: Word(5n), +alias: Bool, +rest: I.Chk, +h: {I.g1(m, d, alias, rest) == I.Ok{} : I.Chk}) -> {alias == False{} : Bool}:
  not_true(alias, first_ok(Bool.not(alias), I.TAlias{}, rest, g1_in2(m, d, alias, rest, h)))

def g1_rest(+m: I.Mach, +d: Word(5n), +alias: Bool, +rest: I.Chk, +h: {I.g1(m, d, alias, rest) == I.Ok{} : I.Chk}) -> {rest == I.Ok{} : I.Chk}:
  first_rest(Bool.not(alias), I.TAlias{}, rest, g1_in2(m, d, alias, rest, h))

# the guard reads only BR (and, for memory instructions, the address)
def g1_xfer(+m1: I.Mach, +m: I.Mach, +d: Word(5n), +alias: Bool, +rest: I.Chk, +e: {I.brof(m1) == I.brof(m) : Word(32n)}) ->
  {I.g1(m1, d, alias, rest) == I.g1(m, d, alias, rest) : I.Chk}:
  %Equal.sym(Word(32n), I.brof(m1), I.brof(m), e) : {I.first(I.isz(_), I.TCome{}, I.first(Bool.not(I.zero_reg(d)), I.TZero{}, I.first(Bool.not(alias), I.TAlias{}, rest))) == I.g1(m, d, alias, rest) : I.Chk}
  {==}

def g1m_xfer(+m1: I.Mach, +m: I.Mach, +d: Word(5n), +alias: Bool, +a: Word(5n), +e: {I.brof(m1) == I.brof(m) : Word(32n)}, +ea: {I.addr_ok(m1, a) == I.addr_ok(m, a) : Bool}) ->
  {I.g1(m1, d, alias, I.first(I.addr_ok(m1, a), I.TMem{}, I.Ok{})) == I.g1(m, d, alias, I.first(I.addr_ok(m, a), I.TMem{}, I.Ok{})) : I.Chk}:
  %Equal.sym(Bool, I.addr_ok(m1, a), I.addr_ok(m, a), ea) : {I.g1(m1, d, alias, I.first(_, I.TMem{}, I.Ok{})) == I.g1(m, d, alias, I.first(I.addr_ok(m, a), I.TMem{}, I.Ok{})) : I.Chk}
  g1_xfer(m1, m, d, alias, I.first(I.addr_ok(m, a), I.TMem{}, I.Ok{}), e)

# Undoing a register update
# -------------------------

def e_add(+m: I.Mach, +d: Word(5n), +v: Word(32n), +v1: Word(32n), +ex: {I.rexists(m, d) == True{} : Bool}, +nz: {I.zero_reg(d) == False{} : Bool}, +ev: {v1 == v : Word(32n)}) ->
  {Word.sub(32n, I.reg(I.addv(m, d, v), d), v1) == I.reg(m, d) : Word(32n)}:
  %Equal.sym(Word(32n), I.reg(I.addv(m, d, v), d), Word.add(32n, I.reg(m, d), v), reg_setreg(m, d, Word.add(32n, I.reg(m, d), v), ex, nz)) : {Word.sub(32n, _, v1) == I.reg(m, d) : Word(32n)}
  %Equal.sym(Word(32n), v1, v, ev) : {Word.sub(32n, Word.add(32n, I.reg(m, d), v), _) == I.reg(m, d) : Word(32n)}
  add_sub_go(32n, I.reg(m, d), v, False{})

def e_sub(+m: I.Mach, +d: Word(5n), +v: Word(32n), +v1: Word(32n), +ex: {I.rexists(m, d) == True{} : Bool}, +nz: {I.zero_reg(d) == False{} : Bool}, +ev: {v1 == v : Word(32n)}) ->
  {Word.add(32n, I.reg(I.subv(m, d, v), d), v1) == I.reg(m, d) : Word(32n)}:
  %Equal.sym(Word(32n), I.reg(I.subv(m, d, v), d), Word.sub(32n, I.reg(m, d), v), reg_setreg(m, d, Word.sub(32n, I.reg(m, d), v), ex, nz)) : {Word.add(32n, _, v1) == I.reg(m, d) : Word(32n)}
  %Equal.sym(Word(32n), v1, v, ev) : {Word.add(32n, Word.sub(32n, I.reg(m, d), v), _) == I.reg(m, d) : Word(32n)}
  sub_add_go(32n, I.reg(m, d), v, True{})

def e_xor(+m: I.Mach, +d: Word(5n), +v: Word(32n), +v1: Word(32n), +ex: {I.rexists(m, d) == True{} : Bool}, +nz: {I.zero_reg(d) == False{} : Bool}, +ev: {v1 == v : Word(32n)}) ->
  {Word.xor(32n, I.reg(I.xorv(m, d, v), d), v1) == I.reg(m, d) : Word(32n)}:
  %Equal.sym(Word(32n), I.reg(I.xorv(m, d, v), d), Word.xor(32n, I.reg(m, d), v), reg_setreg(m, d, Word.xor(32n, I.reg(m, d), v), ex, nz)) : {Word.xor(32n, _, v1) == I.reg(m, d) : Word(32n)}
  %Equal.sym(Word(32n), v1, v, ev) : {Word.xor(32n, Word.xor(32n, I.reg(m, d), v), _) == I.reg(m, d) : Word(32n)}
  xor_cancel(32n, I.reg(m, d), v)

def undo_add(+m: I.Mach, +d: Word(5n), +v: Word(32n), +v1: Word(32n), +ex: {I.rexists(m, d) == True{} : Bool}, +nz: {I.zero_reg(d) == False{} : Bool}, +ev: {v1 == v : Word(32n)}) ->
  {I.subv(I.addv(m, d, v), d, v1) == m : I.Mach}:
  undo(m, d, Word.add(32n, I.reg(m, d), v), Word.sub(32n, I.reg(I.addv(m, d, v), d), v1), nz, e_add(m, d, v, v1, ex, nz, ev))

def undo_sub(+m: I.Mach, +d: Word(5n), +v: Word(32n), +v1: Word(32n), +ex: {I.rexists(m, d) == True{} : Bool}, +nz: {I.zero_reg(d) == False{} : Bool}, +ev: {v1 == v : Word(32n)}) ->
  {I.addv(I.subv(m, d, v), d, v1) == m : I.Mach}:
  undo(m, d, Word.sub(32n, I.reg(m, d), v), Word.add(32n, I.reg(I.subv(m, d, v), d), v1), nz, e_sub(m, d, v, v1, ex, nz, ev))

def undo_xor(+m: I.Mach, +d: Word(5n), +v: Word(32n), +v1: Word(32n), +ex: {I.rexists(m, d) == True{} : Bool}, +nz: {I.zero_reg(d) == False{} : Bool}, +ev: {v1 == v : Word(32n)}) ->
  {I.xorv(I.xorv(m, d, v), d, v1) == m : I.Mach}:
  undo(m, d, Word.xor(32n, I.reg(m, d), v), Word.xor(32n, I.reg(I.xorv(m, d, v), d), v1), nz, e_xor(m, d, v, v1, ex, nz, ev))

# 0 - (0 - r) = r
def neg_neg(+r: Word(32n)) -> {Word.sub(32n, Word.zero(32n), Word.sub(32n, Word.zero(32n), r)) == r : Word(32n)}:
  %sub_add_go(32n, Word.zero(32n), r, True{}) : {Word.sub(32n, _, Word.sub(32n, Word.zero(32n), r)) == r : Word(32n)}
  %Word.add_comm.go(32n, r, Word.sub(32n, Word.zero(32n), r), False{}) : {Word.sub(32n, _, Word.sub(32n, Word.zero(32n), r)) == r : Word(32n)}
  add_sub_go(32n, r, Word.sub(32n, Word.zero(32n), r), False{})

def undo_neg(+m: I.Mach, +d: Word(5n), +ex: {I.rexists(m, d) == True{} : Bool}, +nz: {I.zero_reg(d) == False{} : Bool}) ->
  {I.setreg(I.setreg(m, d, Word.sub(32n, Word.zero(32n), I.reg(m, d))), d, Word.sub(32n, Word.zero(32n), I.reg(I.setreg(m, d, Word.sub(32n, Word.zero(32n), I.reg(m, d))), d))) == m : I.Mach}:
  undo(m, d, Word.sub(32n, Word.zero(32n), I.reg(m, d)), Word.sub(32n, Word.zero(32n), I.reg(I.setreg(m, d, Word.sub(32n, Word.zero(32n), I.reg(m, d))), d)), nz,
    %Equal.sym(Word(32n), I.reg(I.setreg(m, d, Word.sub(32n, Word.zero(32n), I.reg(m, d))), d), Word.sub(32n, Word.zero(32n), I.reg(m, d)), reg_setreg(m, d, Word.sub(32n, Word.zero(32n), I.reg(m, d)), ex, nz)) :
      {Word.sub(32n, Word.zero(32n), _) == I.reg(m, d) : Word(32n)}
    neg_neg(I.reg(m, d)))

# Rotations: rotating right undoes rotating left, and back
# --------------------------------------------------------

def snoc_init_last(+n: Nat, +w: Word(1n+n)) -> {I.wsnoc(n, I.winit(n, w), I.wlast(n, w)) == w : Word(1n+n)}:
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
          Equal.cong(Word(1n+p), Word(2n+p), x => WCon{b, x}, I.wsnoc(p, I.winit(p, t), I.wlast(p, t)), t, snoc_init_last(p, t))

def last_snoc(+n: Nat, +t: Word(n), +b: Bool) -> {I.wlast(n, I.wsnoc(n, t, b)) == b : Bool}:
  match n:
    case 0n:
      match t:
        case WNil{}:
          {==}
    case 1n+p:
      match t:
        case WCon{h, r}:
          last_snoc(p, r, b)

def init_snoc(+n: Nat, +t: Word(n), +b: Bool) -> {I.winit(n, I.wsnoc(n, t, b)) == t : Word(n)}:
  match n:
    case 0n:
      match t:
        case WNil{}:
          {==}
    case 1n+p:
      match t:
        case WCon{h, r}:
          Equal.cong(Word(p), Word(1n+p), x => WCon{h, x}, I.winit(p, I.wsnoc(p, r, b)), r, init_snoc(p, r, b))

def rotr1_rotl1(+w: Word(32n)) -> {I.rotr1(I.rotl1(w)) == w : Word(32n)}:
  snoc_init_last(31n, w)

def rotl1_rotr1(+w: Word(32n)) -> {I.rotl1(I.rotr1(w)) == w : Word(32n)}:
  match w:
    case WCon{b, t}:
      %Equal.sym(Bool, I.wlast(31n, I.wsnoc(31n, t, b)), b, last_snoc(31n, t, b)) : {WCon{_, I.winit(31n, I.wsnoc(31n, t, b))} == WCon{b, t} : Word(32n)}
      %Equal.sym(Word(31n), I.winit(31n, I.wsnoc(31n, t, b)), t, init_snoc(31n, t, b)) : {WCon{b, _} == WCon{b, t} : Word(32n)}
      {==}

def rotr_rotl(+k: Nat, +w: Word(32n)) -> {I.rotrk(k, I.rotlk(k, w)) == w : Word(32n)}:
  match k:
    case 0n:
      {==}
    case 1n+p:
      %Equal.sym(Word(32n), I.rotr1(I.rotl1(I.rotlk(p, w))), I.rotlk(p, w), rotr1_rotl1(I.rotlk(p, w))) : {I.rotrk(p, _) == w : Word(32n)}
      rotr_rotl(p, w)

def rotl_rotr(+k: Nat, +w: Word(32n)) -> {I.rotlk(k, I.rotrk(k, w)) == w : Word(32n)}:
  match k:
    case 0n:
      {==}
    case 1n+p:
      %Equal.sym(Word(32n), I.rotlk(p, I.rotrk(p, I.rotr1(w))), I.rotr1(w), rotl_rotr(p, I.rotr1(w))) : {I.rotl1(_) == w : Word(32n)}
      rotl1_rotr1(w)

# ROTR undoes ROTL on a register, and ROTL undoes ROTR
def undo_rl(+m: I.Mach, +d: Word(5n), +k: Nat, +ex: {I.rexists(m, d) == True{} : Bool}, +nz: {I.zero_reg(d) == False{} : Bool}) ->
  {I.setreg(I.setreg(m, d, I.rotlk(k, I.reg(m, d))), d, I.rotrk(k, I.reg(I.setreg(m, d, I.rotlk(k, I.reg(m, d))), d))) == m : I.Mach}:
  undo(m, d, I.rotlk(k, I.reg(m, d)), I.rotrk(k, I.reg(I.setreg(m, d, I.rotlk(k, I.reg(m, d))), d)), nz,
    %Equal.sym(Word(32n), I.reg(I.setreg(m, d, I.rotlk(k, I.reg(m, d))), d), I.rotlk(k, I.reg(m, d)), reg_setreg(m, d, I.rotlk(k, I.reg(m, d)), ex, nz)) :
      {I.rotrk(k, _) == I.reg(m, d) : Word(32n)}
    rotr_rotl(k, I.reg(m, d)))

def undo_lr(+m: I.Mach, +d: Word(5n), +k: Nat, +ex: {I.rexists(m, d) == True{} : Bool}, +nz: {I.zero_reg(d) == False{} : Bool}) ->
  {I.setreg(I.setreg(m, d, I.rotrk(k, I.reg(m, d))), d, I.rotlk(k, I.reg(I.setreg(m, d, I.rotrk(k, I.reg(m, d))), d))) == m : I.Mach}:
  undo(m, d, I.rotrk(k, I.reg(m, d)), I.rotlk(k, I.reg(I.setreg(m, d, I.rotrk(k, I.reg(m, d))), d)), nz,
    %Equal.sym(Word(32n), I.reg(I.setreg(m, d, I.rotrk(k, I.reg(m, d))), d), I.rotrk(k, I.reg(m, d)), reg_setreg(m, d, I.rotrk(k, I.reg(m, d)), ex, nz)) :
      {I.rotlk(k, _) == I.reg(m, d) : Word(32n)}
    rotl_rotr(k, I.reg(m, d)))

def rex_setreg(+m: I.Mach, +r: Word(5n), +v: Word(32n), +b: Word(5n)) -> {I.rexists(I.setreg(m, r, v), b) == I.rexists(m, b) : Bool}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      %Equal.sym(Nat, I.len(I.set(regs, I.rn(r), v)), I.len(regs), len_set(regs, I.rn(r), v)) :
        {Bool.and(I.lt(I.rn(b), _), I.lt(I.rn(b), I.len(pk))) == Bool.and(I.lt(I.rn(b), I.len(regs)), I.lt(I.rn(b), I.len(pk))) : Bool}
      {==}

def rex_setmem(+m: I.Mach, +a: Nat, +v: Word(32n), +b: Word(5n)) -> {I.rexists(I.setmem(m, a, v), b) == I.rexists(m, b) : Bool}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def rsame_sym(+a: Word(5n), +b: Word(5n), +ne: {I.rsame(a, b) == False{} : Bool}) -> {I.rsame(b, a) == False{} : Bool}:
  Equal.trans(Bool, I.rsame(b, a), I.rsame(a, b), False{}, same_sym(I.rn(b), I.rn(a)), ne)

# a swap is its own inverse
def undo_swap(+m: I.Mach, +a: Word(5n), +b: Word(5n), +exa: {I.rexists(m, a) == True{} : Bool}, +exb: {I.rexists(m, b) == True{} : Bool},
  +nza: {I.zero_reg(a) == False{} : Bool}, +nzb: {I.zero_reg(b) == False{} : Bool}, +ne: {I.rsame(a, b) == False{} : Bool}) ->
  {I.swapregs(I.swapregs(m, a, b), a, b) == m : I.Mach}:
  %Equal.sym(Word(32n), I.reg(I.setreg(I.setreg(m, a, I.reg(m, b)), b, I.reg(m, a)), b), I.reg(m, a),
      reg_setreg(I.setreg(m, a, I.reg(m, b)), b, I.reg(m, a), Equal.trans(Bool, I.rexists(I.setreg(m, a, I.reg(m, b)), b), I.rexists(m, b), True{}, rex_setreg(m, a, I.reg(m, b), b), exb), nzb)) :
    {I.setreg(I.setreg(I.setreg(I.setreg(m, a, I.reg(m, b)), b, I.reg(m, a)), a, _), b, I.reg(I.setreg(I.setreg(m, a, I.reg(m, b)), b, I.reg(m, a)), a)) == m : I.Mach}
  %Equal.sym(Word(32n), I.reg(I.setreg(I.setreg(m, a, I.reg(m, b)), b, I.reg(m, a)), a), I.reg(m, b),
      Equal.trans(Word(32n), I.reg(I.setreg(I.setreg(m, a, I.reg(m, b)), b, I.reg(m, a)), a), I.reg(I.setreg(m, a, I.reg(m, b)), a), I.reg(m, b),
        reg_setreg_other(I.setreg(m, a, I.reg(m, b)), b, a, I.reg(m, a), rsame_sym(a, b, ne)),
        reg_setreg(m, a, I.reg(m, b), exa, nza))) :
    {I.setreg(I.setreg(I.setreg(I.setreg(m, a, I.reg(m, b)), b, I.reg(m, a)), a, I.reg(m, a)), b, _) == m : I.Mach}
  %Equal.sym(I.Mach, I.setreg(I.setreg(I.setreg(m, a, I.reg(m, b)), b, I.reg(m, a)), a, I.reg(m, a)), I.setreg(I.setreg(I.setreg(m, a, I.reg(m, b)), a, I.reg(m, a)), b, I.reg(m, a)),
      setreg_comm(I.setreg(m, a, I.reg(m, b)), b, a, I.reg(m, a), I.reg(m, a), rsame_sym(a, b, ne))) :
    {I.setreg(_, b, I.reg(m, b)) == m : I.Mach}
  %Equal.sym(I.Mach, I.setreg(I.setreg(I.setreg(I.setreg(m, a, I.reg(m, b)), a, I.reg(m, a)), b, I.reg(m, a)), b, I.reg(m, b)), I.setreg(I.setreg(I.setreg(m, a, I.reg(m, b)), a, I.reg(m, a)), b, I.reg(m, b)),
      setreg_setreg(I.setreg(I.setreg(m, a, I.reg(m, b)), a, I.reg(m, a)), b, I.reg(m, a), I.reg(m, b))) :
    {_ == m : I.Mach}
  %Equal.sym(I.Mach, I.setreg(I.setreg(m, a, I.reg(m, b)), a, I.reg(m, a)), m,
      Equal.trans(I.Mach, I.setreg(I.setreg(m, a, I.reg(m, b)), a, I.reg(m, a)), I.setreg(m, a, I.reg(m, a)), m, setreg_setreg(m, a, I.reg(m, b), I.reg(m, a)), setreg_reg(m, a, nza))) :
    {I.setreg(_, b, I.reg(m, b)) == m : I.Mach}
  setreg_reg(m, b, nzb)

def reg_swap_other(+m: I.Mach, +a: Word(5n), +b: Word(5n), +c: Word(5n), +nac: {I.rsame(a, c) == False{} : Bool}, +nbc: {I.rsame(b, c) == False{} : Bool}) ->
  {I.reg(I.swapregs(m, a, b), c) == I.reg(m, c) : Word(32n)}:
  Equal.trans(Word(32n), I.reg(I.swapregs(m, a, b), c), I.reg(I.setreg(m, a, I.reg(m, b)), c), I.reg(m, c),
    reg_setreg_other(I.setreg(m, a, I.reg(m, b)), b, c, I.reg(m, a), nbc),
    reg_setreg_other(m, a, c, I.reg(m, b), nac))

# a conditional swap, controlled by a register it does not touch, is its own
# inverse
def undo_cswap(bit: Bool, +m: I.Mach, +a: Word(5n), +b: Word(5n), +c: Word(5n), +eb: {I.nonzero(32n, I.reg(m, c)) == bit : Bool},
  +exa: {I.rexists(m, a) == True{} : Bool}, +exb: {I.rexists(m, b) == True{} : Bool}, +nza: {I.zero_reg(a) == False{} : Bool}, +nzb: {I.zero_reg(b) == False{} : Bool},
  +ne: {I.rsame(a, b) == False{} : Bool}, +nac: {I.rsame(a, c) == False{} : Bool}, +nbc: {I.rsame(b, c) == False{} : Bool}) ->
  {I.cswap_sel(I.nonzero(32n, I.reg(I.cswap_sel(bit, m, a, b), c)), I.cswap_sel(bit, m, a, b), a, b) == m : I.Mach}:
  match bit:
    case True{}:
      %Equal.sym(Word(32n), I.reg(I.swapregs(m, a, b), c), I.reg(m, c), reg_swap_other(m, a, b, c, nac, nbc)) :
        {I.cswap_sel(I.nonzero(32n, _), I.swapregs(m, a, b), a, b) == m : I.Mach}
      %Equal.sym(Bool, I.nonzero(32n, I.reg(m, c)), True{}, eb) : {I.cswap_sel(_, I.swapregs(m, a, b), a, b) == m : I.Mach}
      undo_swap(m, a, b, exa, exb, nza, nzb, ne)
    case False{}:
      %Equal.sym(Bool, I.nonzero(32n, I.reg(m, c)), False{}, eb) : {I.cswap_sel(_, m, a, b) == m : I.Mach}
      {==}

def f0_cswap(bit: Bool, +m: I.Mach, +a: Word(5n), +b: Word(5n)) -> {f0(I.cswap_sel(bit, m, a, b)) == f0(m) : F0}:
  match bit:
    case True{}:
      Equal.trans(F0, f0(I.swapregs(m, a, b)), f0(I.setreg(m, a, I.reg(m, b))), f0(m), f0_setreg(I.setreg(m, a, I.reg(m, b)), b, I.reg(m, a)), f0_setreg(m, a, I.reg(m, b)))
    case False{}:
      {==}

def br_cswap(bit: Bool, +m: I.Mach, +a: Word(5n), +b: Word(5n)) -> {I.brof(I.cswap_sel(bit, m, a, b)) == I.brof(m) : Word(32n)}:
  match bit:
    case True{}:
      Equal.trans(Word(32n), I.brof(I.swapregs(m, a, b)), I.brof(I.setreg(m, a, I.reg(m, b))), I.brof(m), brof_setreg(I.setreg(m, a, I.reg(m, b)), b, I.reg(m, a)), brof_setreg(m, a, I.reg(m, b)))
    case False{}:
      {==}

def pk_cswap(bit: Bool, +m: I.Mach, +a: Word(5n), +b: Word(5n)) -> {pkof(I.cswap_sel(bit, m, a, b)) == pkof(m) : I.WList}:
  match bit:
    case True{}:
      Equal.trans(I.WList, pkof(I.swapregs(m, a, b)), pkof(I.setreg(m, a, I.reg(m, b))), pkof(m), pk_setreg(I.setreg(m, a, I.reg(m, b)), b, I.reg(m, a)), pk_setreg(m, a, I.reg(m, b)))
    case False{}:
      {==}

# EXCH is its own inverse
def undo_exch(+m: I.Mach, +d: Word(5n), +a: Word(5n), +exd: {I.rexists(m, d) == True{} : Bool}, +nzd: {I.zero_reg(d) == False{} : Bool},
  +ne: {I.rsame(d, a) == False{} : Bool}, +aok: {I.addr_ok(m, a) == True{} : Bool}) ->
  {I.exch(I.exch(m, d, a), d, a) == m : I.Mach}:
  %Equal.sym(Word(32n), I.reg(I.exch(m, d, a), a), I.reg(m, a),
      Equal.trans(Word(32n), I.reg(I.exch(m, d, a), a), I.reg(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), a), I.reg(m, a),
        reg_setreg_other(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), d, a, I.mget(m, Word.to_nat(32n, I.reg(m, a))), ne),
        reg_setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d), a))) :
    {I.setreg(I.setmem(I.exch(m, d, a), Word.to_nat(32n, _), I.reg(I.exch(m, d, a), d)), d, I.mget(I.exch(m, d, a), Word.to_nat(32n, _))) == m : I.Mach}
  %Equal.sym(Word(32n), I.reg(I.exch(m, d, a), d), I.mget(m, Word.to_nat(32n, I.reg(m, a))),
      reg_setreg(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), d, I.mget(m, Word.to_nat(32n, I.reg(m, a))),
        Equal.trans(Bool, I.rexists(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), d), I.rexists(m, d), True{}, rex_setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d), d), exd), nzd)) :
    {I.setreg(I.setmem(I.exch(m, d, a), Word.to_nat(32n, I.reg(m, a)), _), d, I.mget(I.exch(m, d, a), Word.to_nat(32n, I.reg(m, a)))) == m : I.Mach}
  %Equal.sym(Word(32n), I.mget(I.exch(m, d, a), Word.to_nat(32n, I.reg(m, a))), I.reg(m, d),
      Equal.trans(Word(32n), I.mget(I.exch(m, d, a), Word.to_nat(32n, I.reg(m, a))), I.mget(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), Word.to_nat(32n, I.reg(m, a))), I.reg(m, d),
        mget_setreg(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), d, I.mget(m, Word.to_nat(32n, I.reg(m, a))), Word.to_nat(32n, I.reg(m, a))),
        mget_setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d), aok))) :
    {I.setreg(I.setmem(I.exch(m, d, a), Word.to_nat(32n, I.reg(m, a)), I.mget(m, Word.to_nat(32n, I.reg(m, a)))), d, _) == m : I.Mach}
  %Equal.sym(I.Mach, I.setmem(I.exch(m, d, a), Word.to_nat(32n, I.reg(m, a)), I.mget(m, Word.to_nat(32n, I.reg(m, a)))),
      I.setreg(I.setmem(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), Word.to_nat(32n, I.reg(m, a)), I.mget(m, Word.to_nat(32n, I.reg(m, a)))), d, I.mget(m, Word.to_nat(32n, I.reg(m, a)))),
      setmem_setreg(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), Word.to_nat(32n, I.reg(m, a)), I.mget(m, Word.to_nat(32n, I.reg(m, a))), d, I.mget(m, Word.to_nat(32n, I.reg(m, a))))) :
    {I.setreg(_, d, I.reg(m, d)) == m : I.Mach}
  %Equal.sym(I.Mach, I.setreg(I.setreg(I.setmem(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), Word.to_nat(32n, I.reg(m, a)), I.mget(m, Word.to_nat(32n, I.reg(m, a)))), d, I.mget(m, Word.to_nat(32n, I.reg(m, a)))), d, I.reg(m, d)),
      I.setreg(I.setmem(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), Word.to_nat(32n, I.reg(m, a)), I.mget(m, Word.to_nat(32n, I.reg(m, a)))), d, I.reg(m, d)),
      setreg_setreg(I.setmem(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), Word.to_nat(32n, I.reg(m, a)), I.mget(m, Word.to_nat(32n, I.reg(m, a)))), d, I.mget(m, Word.to_nat(32n, I.reg(m, a))), I.reg(m, d))) :
    {_ == m : I.Mach}
  %Equal.sym(I.Mach, I.setmem(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), Word.to_nat(32n, I.reg(m, a)), I.mget(m, Word.to_nat(32n, I.reg(m, a)))), m,
      Equal.trans(I.Mach, I.setmem(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), Word.to_nat(32n, I.reg(m, a)), I.mget(m, Word.to_nat(32n, I.reg(m, a)))),
        I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.mget(m, Word.to_nat(32n, I.reg(m, a)))), m,
        setmem_setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d), I.mget(m, Word.to_nat(32n, I.reg(m, a)))),
        setmem_mget(m, Word.to_nat(32n, I.reg(m, a))))) :
    {I.setreg(_, d, I.reg(m, d)) == m : I.Mach}
  setreg_reg(m, d, nzd)

# the address check after an update that kept the address register and the
# memory size
def ea_xfer(+x: I.Mach, +m: I.Mach, +a: Word(5n), +er: {I.reg(x, a) == I.reg(m, a) : Word(32n)}, +el: {I.mlen(x) == I.mlen(m) : Nat}) ->
  {I.addr_ok(x, a) == I.addr_ok(m, a) : Bool}:
  %Equal.sym(Word(32n), I.reg(x, a), I.reg(m, a), er) : {I.lt(Word.to_nat(32n, _), I.mlen(x)) == I.addr_ok(m, a) : Bool}
  %Equal.sym(Nat, I.mlen(x), I.mlen(m), el) : {I.lt(Word.to_nat(32n, I.reg(m, a)), _) == I.addr_ok(m, a) : Bool}
  {==}

def chk_fb(b: Bool, +why: I.Why, +m: I.Mach, +r: I.Res, k: @h:{b == True{} : Bool} -> {Laws.bres(I.advance(r)) == Laws.restored(I.advance(r), m) : I.Res}) ->
  {Laws.bres(I.advance(I.chk(b, why, m, r))) == Laws.restored(I.advance(I.chk(b, why, m, r)), m) : I.Res}:
  match b:
    case True{}:
      k({==})
    case False{}:
      {==}

def unplain_ok(+i: I.Instr, +m1: I.Mach, +m: I.Mach, +g: {I.guard(i, m1) == I.Ok{} : I.Chk}, +u: {I.unapply(i, m1) == m : I.Mach}) -> {I.unplain(i, m1) == I.Run{m} : I.Res}:
  %Equal.sym(I.Chk, I.guard(i, m1), I.Ok{}, g) : {I.gate(_, m1, I.Run{I.unapply(i, m1)}) == I.Run{m} : I.Res}
  %Equal.sym(I.Mach, I.unapply(i, m1), m, u) : {I.Run{_} == I.Run{m} : I.Res}
  {==}

# fwd_then_bwd for a plain instruction
def plain_fb(+i: I.Instr, +m: I.Mach, g: I.Chk, +eg: {I.guard(i, m) == g : I.Chk}, +ef: {I.fetch(m) == i : I.Instr}, +e: {I.pc_ok(m, I.pcof(m)) == True{} : Bool},
  +e2: {I.all_exist(m, I.operands(i)) == True{} : Bool}, +e3: {I.park_ok(m, i) == True{} : Bool}, +nw: {I.wakes(i) == False{} : Bool}, +nb: {I.bwakes(i) == False{} : Bool},
  +fr0: {f0(I.apply(i, m)) == f0(m) : F0}, +frp: {pkof(I.apply(i, m)) == pkof(m) : I.WList}, +bw: {I.bwd(i, I.apply(i, m)) == I.unplain(i, I.apply(i, m)) : I.Res},
  gi: @h:{I.guard(i, m) == I.Ok{} : I.Chk} -> {I.guard(i, I.apply(i, m)) == I.Ok{} : I.Chk},
  ui: @h:{I.guard(i, m) == I.Ok{} : I.Chk} -> {I.unapply(i, I.apply(i, m)) == m : I.Mach}) ->
  {Laws.bres(I.advance(I.gate(g, m, I.Run{I.apply(i, m)}))) == Laws.restored(I.advance(I.gate(g, m, I.Run{I.apply(i, m)})), m) : I.Res}:
  match g:
    case I.Bad{w}:
      {==}
    case I.Ok{}:
      back_ok(i, m, I.apply(i, m), fr0, ef, e, e2, bpark_same(I.apply(i, m), m, i, frp, nw, nb, e3),
        Equal.trans(I.Res, I.bwd(i, I.apply(i, m)), I.unplain(i, I.apply(i, m)), I.Run{m}, bw, unplain_ok(i, I.apply(i, m), m, gi(eg), ui(eg))))

# an operand register other than the target keeps its value
def ev_bin_and(+m: I.Mach, +d: Word(5n), +x: Word(32n), +a: Word(5n), +b: Word(5n), +nea: {I.rsame(d, a) == False{} : Bool}, +neb: {I.rsame(d, b) == False{} : Bool}) ->
  {Word.and(32n, I.reg(I.setreg(m, d, x), a), I.reg(I.setreg(m, d, x), b)) == Word.and(32n, I.reg(m, a), I.reg(m, b)) : Word(32n)}:
  %Equal.sym(Word(32n), I.reg(I.setreg(m, d, x), a), I.reg(m, a), reg_setreg_other(m, d, a, x, nea)) : {Word.and(32n, _, I.reg(I.setreg(m, d, x), b)) == Word.and(32n, I.reg(m, a), I.reg(m, b)) : Word(32n)}
  %Equal.sym(Word(32n), I.reg(I.setreg(m, d, x), b), I.reg(m, b), reg_setreg_other(m, d, b, x, neb)) : {Word.and(32n, I.reg(m, a), _) == Word.and(32n, I.reg(m, a), I.reg(m, b)) : Word(32n)}
  {==}

def ev_bin_ltu(+m: I.Mach, +d: Word(5n), +x: Word(32n), +a: Word(5n), +b: Word(5n), +nea: {I.rsame(d, a) == False{} : Bool}, +neb: {I.rsame(d, b) == False{} : Bool}) ->
  {I.ltu(I.reg(I.setreg(m, d, x), a), I.reg(I.setreg(m, d, x), b)) == I.ltu(I.reg(m, a), I.reg(m, b)) : Word(32n)}:
  %Equal.sym(Word(32n), I.reg(I.setreg(m, d, x), a), I.reg(m, a), reg_setreg_other(m, d, a, x, nea)) : {I.ltu(_, I.reg(I.setreg(m, d, x), b)) == I.ltu(I.reg(m, a), I.reg(m, b)) : Word(32n)}
  %Equal.sym(Word(32n), I.reg(I.setreg(m, d, x), b), I.reg(m, b), reg_setreg_other(m, d, b, x, neb)) : {I.ltu(I.reg(m, a), _) == I.ltu(I.reg(m, a), I.reg(m, b)) : Word(32n)}
  {==}

def ev_bin_or(+m: I.Mach, +d: Word(5n), +x: Word(32n), +a: Word(5n), +b: Word(5n), +nea: {I.rsame(d, a) == False{} : Bool}, +neb: {I.rsame(d, b) == False{} : Bool}) ->
  {Word.or(32n, I.reg(I.setreg(m, d, x), a), I.reg(I.setreg(m, d, x), b)) == Word.or(32n, I.reg(m, a), I.reg(m, b)) : Word(32n)}:
  %Equal.sym(Word(32n), I.reg(I.setreg(m, d, x), a), I.reg(m, a), reg_setreg_other(m, d, a, x, nea)) : {Word.or(32n, _, I.reg(I.setreg(m, d, x), b)) == Word.or(32n, I.reg(m, a), I.reg(m, b)) : Word(32n)}
  %Equal.sym(Word(32n), I.reg(I.setreg(m, d, x), b), I.reg(m, b), reg_setreg_other(m, d, b, x, neb)) : {Word.or(32n, I.reg(m, a), _) == Word.or(32n, I.reg(m, a), I.reg(m, b)) : Word(32n)}
  {==}

def ev_bin_mul(+m: I.Mach, +d: Word(5n), +x: Word(32n), +a: Word(5n), +b: Word(5n), +nea: {I.rsame(d, a) == False{} : Bool}, +neb: {I.rsame(d, b) == False{} : Bool}) ->
  {Word.mul(32n, I.reg(I.setreg(m, d, x), a), I.reg(I.setreg(m, d, x), b)) == Word.mul(32n, I.reg(m, a), I.reg(m, b)) : Word(32n)}:
  %Equal.sym(Word(32n), I.reg(I.setreg(m, d, x), a), I.reg(m, a), reg_setreg_other(m, d, a, x, nea)) : {Word.mul(32n, _, I.reg(I.setreg(m, d, x), b)) == Word.mul(32n, I.reg(m, a), I.reg(m, b)) : Word(32n)}
  %Equal.sym(Word(32n), I.reg(I.setreg(m, d, x), b), I.reg(m, b), reg_setreg_other(m, d, b, x, neb)) : {Word.mul(32n, I.reg(m, a), _) == Word.mul(32n, I.reg(m, a), I.reg(m, b)) : Word(32n)}
  {==}

def ev_mx(+m: I.Mach, +d: Word(5n), +x: Word(32n), +a: Word(5n), +ne: {I.rsame(d, a) == False{} : Bool}) ->
  {I.mget(I.setreg(m, d, x), Word.to_nat(32n, I.reg(I.setreg(m, d, x), a))) == I.mget(m, Word.to_nat(32n, I.reg(m, a))) : Word(32n)}:
  %Equal.sym(Word(32n), I.reg(I.setreg(m, d, x), a), I.reg(m, a), reg_setreg_other(m, d, a, x, ne)) : {I.mget(I.setreg(m, d, x), Word.to_nat(32n, _)) == I.mget(m, Word.to_nat(32n, I.reg(m, a))) : Word(32n)}
  mget_setreg(m, d, x, Word.to_nat(32n, I.reg(m, a)))
def f0_ap(+i: I.Instr, +m: I.Mach) -> {f0(I.apply(i, m)) == f0(m) : F0}:
  match i:
    case I.IHalt{}:
      {==}
    case I.IAdd{d, s}:
      f0_setreg(m, d, Word.add(32n, I.reg(m, d), I.reg(m, s)))
    case I.ISub{d, s}:
      f0_setreg(m, d, Word.sub(32n, I.reg(m, d), I.reg(m, s)))
    case I.IXor{d, s}:
      f0_setreg(m, d, Word.xor(32n, I.reg(m, d), I.reg(m, s)))
    case I.INeg{d}:
      f0_setreg(m, d, Word.sub(32n, Word.zero(32n), I.reg(m, d)))
    case I.IAddi{d, imm}:
      f0_setreg(m, d, Word.add(32n, I.reg(m, d), I.sext16(imm)))
    case I.IXori{d, imm}:
      f0_setreg(m, d, Word.xor(32n, I.reg(m, d), I.zext16(imm)))
    case I.IAndx{d, a, b}:
      f0_setreg(m, d, Word.xor(32n, I.reg(m, d), Word.and(32n, I.reg(m, a), I.reg(m, b))))
    case I.IOrx{d, a, b}:
      f0_setreg(m, d, Word.xor(32n, I.reg(m, d), Word.or(32n, I.reg(m, a), I.reg(m, b))))
    case I.IMac{d, a, b}:
      f0_setreg(m, d, Word.add(32n, I.reg(m, d), Word.mul(32n, I.reg(m, a), I.reg(m, b))))
    case I.ISllx{d, a, sh}:
      f0_setreg(m, d, Word.xor(32n, I.reg(m, d), I.shlk(I.rn(sh), I.reg(m, a))))
    case I.ISrlx{d, a, sh}:
      f0_setreg(m, d, Word.xor(32n, I.reg(m, d), I.shrk(I.rn(sh), I.reg(m, a))))
    case I.ISwap{a, b}:
      Equal.trans(F0, f0(I.swapregs(m, a, b)), f0(I.setreg(m, a, I.reg(m, b))), f0(m), f0_setreg(I.setreg(m, a, I.reg(m, b)), b, I.reg(m, a)), f0_setreg(m, a, I.reg(m, b)))
    case I.ICswap{c, a, b}:
      f0_cswap(I.nonzero(32n, I.reg(m, c)), m, a, b)
    case I.IExch{d, a}:
      Equal.trans(F0, f0(I.exch(m, d, a)), f0(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d))), f0(m), f0_setreg(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), d, I.mget(m, Word.to_nat(32n, I.reg(m, a)))), f0_setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)))
    case I.IMxor{d, a}:
      f0_setreg(m, d, Word.xor(32n, I.reg(m, d), I.mget(m, Word.to_nat(32n, I.reg(m, a)))))
    case I.IBnz{s, off}:
      {==}
    case I.ICbnz{s, off}:
      {==}
    case I.IBgtz{s, off}:
      {==}
    case I.ICbgtz{s, off}:
      {==}
    case I.IBra{off}:
      {==}
    case I.ICbra{off}:
      {==}
    case I.ISwapbr{d}:
      {==}
    case I.IPark{d}:
      {==}
    case I.IWake{d}:
      {==}
    case I.IParkz{d}:
      {==}
    case I.IWakez{d}:
      {==}
    case I.IBurn{d}:
      {==}
    case I.IIn{d}:
      {==}
    case I.IOut{s}:
      {==}
    case I.IRotl{d, sh}:
      f0_setreg(m, d, I.rotlk(I.rn(sh), I.reg(m, d)))
    case I.IRotr{d, sh}:
      f0_setreg(m, d, I.rotrk(I.rn(sh), I.reg(m, d)))
    case I.ISltux{d, a, b}:
      f0_setreg(m, d, Word.xor(32n, I.reg(m, d), I.ltu(I.reg(m, a), I.reg(m, b))))
    case I.IIllegal{}:
      {==}

def pk_ap(+i: I.Instr, +m: I.Mach) -> {pkof(I.apply(i, m)) == pkof(m) : I.WList}:
  match i:
    case I.IHalt{}:
      {==}
    case I.IAdd{d, s}:
      pk_setreg(m, d, Word.add(32n, I.reg(m, d), I.reg(m, s)))
    case I.ISub{d, s}:
      pk_setreg(m, d, Word.sub(32n, I.reg(m, d), I.reg(m, s)))
    case I.IXor{d, s}:
      pk_setreg(m, d, Word.xor(32n, I.reg(m, d), I.reg(m, s)))
    case I.INeg{d}:
      pk_setreg(m, d, Word.sub(32n, Word.zero(32n), I.reg(m, d)))
    case I.IAddi{d, imm}:
      pk_setreg(m, d, Word.add(32n, I.reg(m, d), I.sext16(imm)))
    case I.IXori{d, imm}:
      pk_setreg(m, d, Word.xor(32n, I.reg(m, d), I.zext16(imm)))
    case I.IAndx{d, a, b}:
      pk_setreg(m, d, Word.xor(32n, I.reg(m, d), Word.and(32n, I.reg(m, a), I.reg(m, b))))
    case I.IOrx{d, a, b}:
      pk_setreg(m, d, Word.xor(32n, I.reg(m, d), Word.or(32n, I.reg(m, a), I.reg(m, b))))
    case I.IMac{d, a, b}:
      pk_setreg(m, d, Word.add(32n, I.reg(m, d), Word.mul(32n, I.reg(m, a), I.reg(m, b))))
    case I.ISllx{d, a, sh}:
      pk_setreg(m, d, Word.xor(32n, I.reg(m, d), I.shlk(I.rn(sh), I.reg(m, a))))
    case I.ISrlx{d, a, sh}:
      pk_setreg(m, d, Word.xor(32n, I.reg(m, d), I.shrk(I.rn(sh), I.reg(m, a))))
    case I.ISwap{a, b}:
      Equal.trans(I.WList, pkof(I.swapregs(m, a, b)), pkof(I.setreg(m, a, I.reg(m, b))), pkof(m), pk_setreg(I.setreg(m, a, I.reg(m, b)), b, I.reg(m, a)), pk_setreg(m, a, I.reg(m, b)))
    case I.ICswap{c, a, b}:
      pk_cswap(I.nonzero(32n, I.reg(m, c)), m, a, b)
    case I.IExch{d, a}:
      Equal.trans(I.WList, pkof(I.exch(m, d, a)), pkof(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d))), pkof(m), pk_setreg(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), d, I.mget(m, Word.to_nat(32n, I.reg(m, a)))), pk_setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)))
    case I.IMxor{d, a}:
      pk_setreg(m, d, Word.xor(32n, I.reg(m, d), I.mget(m, Word.to_nat(32n, I.reg(m, a)))))
    case I.IBnz{s, off}:
      {==}
    case I.ICbnz{s, off}:
      {==}
    case I.IBgtz{s, off}:
      {==}
    case I.ICbgtz{s, off}:
      {==}
    case I.IBra{off}:
      {==}
    case I.ICbra{off}:
      {==}
    case I.ISwapbr{d}:
      {==}
    case I.IPark{d}:
      {==}
    case I.IWake{d}:
      {==}
    case I.IParkz{d}:
      {==}
    case I.IWakez{d}:
      {==}
    case I.IBurn{d}:
      {==}
    case I.IIn{d}:
      {==}
    case I.IOut{s}:
      {==}
    case I.IRotl{d, sh}:
      pk_setreg(m, d, I.rotlk(I.rn(sh), I.reg(m, d)))
    case I.IRotr{d, sh}:
      pk_setreg(m, d, I.rotrk(I.rn(sh), I.reg(m, d)))
    case I.ISltux{d, a, b}:
      pk_setreg(m, d, Word.xor(32n, I.reg(m, d), I.ltu(I.reg(m, a), I.reg(m, b))))
    case I.IIllegal{}:
      {==}

def br_ap(+i: I.Instr, +m: I.Mach) -> {I.brof(I.apply(i, m)) == I.brof(m) : Word(32n)}:
  match i:
    case I.IHalt{}:
      {==}
    case I.IAdd{d, s}:
      brof_setreg(m, d, Word.add(32n, I.reg(m, d), I.reg(m, s)))
    case I.ISub{d, s}:
      brof_setreg(m, d, Word.sub(32n, I.reg(m, d), I.reg(m, s)))
    case I.IXor{d, s}:
      brof_setreg(m, d, Word.xor(32n, I.reg(m, d), I.reg(m, s)))
    case I.INeg{d}:
      brof_setreg(m, d, Word.sub(32n, Word.zero(32n), I.reg(m, d)))
    case I.IAddi{d, imm}:
      brof_setreg(m, d, Word.add(32n, I.reg(m, d), I.sext16(imm)))
    case I.IXori{d, imm}:
      brof_setreg(m, d, Word.xor(32n, I.reg(m, d), I.zext16(imm)))
    case I.IAndx{d, a, b}:
      brof_setreg(m, d, Word.xor(32n, I.reg(m, d), Word.and(32n, I.reg(m, a), I.reg(m, b))))
    case I.IOrx{d, a, b}:
      brof_setreg(m, d, Word.xor(32n, I.reg(m, d), Word.or(32n, I.reg(m, a), I.reg(m, b))))
    case I.IMac{d, a, b}:
      brof_setreg(m, d, Word.add(32n, I.reg(m, d), Word.mul(32n, I.reg(m, a), I.reg(m, b))))
    case I.ISllx{d, a, sh}:
      brof_setreg(m, d, Word.xor(32n, I.reg(m, d), I.shlk(I.rn(sh), I.reg(m, a))))
    case I.ISrlx{d, a, sh}:
      brof_setreg(m, d, Word.xor(32n, I.reg(m, d), I.shrk(I.rn(sh), I.reg(m, a))))
    case I.ISwap{a, b}:
      Equal.trans(Word(32n), I.brof(I.swapregs(m, a, b)), I.brof(I.setreg(m, a, I.reg(m, b))), I.brof(m), brof_setreg(I.setreg(m, a, I.reg(m, b)), b, I.reg(m, a)), brof_setreg(m, a, I.reg(m, b)))
    case I.ICswap{c, a, b}:
      br_cswap(I.nonzero(32n, I.reg(m, c)), m, a, b)
    case I.IExch{d, a}:
      Equal.trans(Word(32n), I.brof(I.exch(m, d, a)), I.brof(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d))), I.brof(m), brof_setreg(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), d, I.mget(m, Word.to_nat(32n, I.reg(m, a)))), br_setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)))
    case I.IMxor{d, a}:
      brof_setreg(m, d, Word.xor(32n, I.reg(m, d), I.mget(m, Word.to_nat(32n, I.reg(m, a)))))
    case I.IBnz{s, off}:
      {==}
    case I.ICbnz{s, off}:
      {==}
    case I.IBgtz{s, off}:
      {==}
    case I.ICbgtz{s, off}:
      {==}
    case I.IBra{off}:
      {==}
    case I.ICbra{off}:
      {==}
    case I.ISwapbr{d}:
      {==}
    case I.IPark{d}:
      {==}
    case I.IWake{d}:
      {==}
    case I.IParkz{d}:
      {==}
    case I.IWakez{d}:
      {==}
    case I.IBurn{d}:
      {==}
    case I.IIn{d}:
      {==}
    case I.IOut{s}:
      {==}
    case I.IRotl{d, sh}:
      brof_setreg(m, d, I.rotlk(I.rn(sh), I.reg(m, d)))
    case I.IRotr{d, sh}:
      brof_setreg(m, d, I.rotrk(I.rn(sh), I.reg(m, d)))
    case I.ISltux{d, a, b}:
      brof_setreg(m, d, Word.xor(32n, I.reg(m, d), I.ltu(I.reg(m, a), I.reg(m, b))))
    case I.IIllegal{}:
      {==}

def gi_IAdd(+d: Word(5n), +s: Word(5n), +m: I.Mach, +h: {I.guard(I.IAdd{d, s}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.IAdd{d, s}, I.apply(I.IAdd{d, s}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.IAdd{d, s}, I.apply(I.IAdd{d, s}, m)), I.guard(I.IAdd{d, s}, m), I.Ok{}, g1_xfer(I.apply(I.IAdd{d, s}, m), m, d, I.rsame(d, s), I.Ok{}, br_ap(I.IAdd{d, s}, m)), h)

def ui_IAdd(+d: Word(5n), +s: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.IAdd{d, s})) == True{} : Bool}, +h: {I.guard(I.IAdd{d, s}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.IAdd{d, s}, I.apply(I.IAdd{d, s}, m)) == m : I.Mach}:
  undo_add(m, d, I.reg(m, s), I.reg(I.addv(m, d, I.reg(m, s)), s), and_true_l(I.rexists(m, d), I.all_exist(m, I.RCons{s, I.RNil{}}), ex), g1_d(m, d, I.rsame(d, s), I.Ok{}, h), reg_setreg_other(m, d, s, Word.add(32n, I.reg(m, d), I.reg(m, s)), g1_alias(m, d, I.rsame(d, s), I.Ok{}, h)))

def gi_ISub(+d: Word(5n), +s: Word(5n), +m: I.Mach, +h: {I.guard(I.ISub{d, s}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.ISub{d, s}, I.apply(I.ISub{d, s}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.ISub{d, s}, I.apply(I.ISub{d, s}, m)), I.guard(I.ISub{d, s}, m), I.Ok{}, g1_xfer(I.apply(I.ISub{d, s}, m), m, d, I.rsame(d, s), I.Ok{}, br_ap(I.ISub{d, s}, m)), h)

def ui_ISub(+d: Word(5n), +s: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.ISub{d, s})) == True{} : Bool}, +h: {I.guard(I.ISub{d, s}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.ISub{d, s}, I.apply(I.ISub{d, s}, m)) == m : I.Mach}:
  undo_sub(m, d, I.reg(m, s), I.reg(I.subv(m, d, I.reg(m, s)), s), and_true_l(I.rexists(m, d), I.all_exist(m, I.RCons{s, I.RNil{}}), ex), g1_d(m, d, I.rsame(d, s), I.Ok{}, h), reg_setreg_other(m, d, s, Word.sub(32n, I.reg(m, d), I.reg(m, s)), g1_alias(m, d, I.rsame(d, s), I.Ok{}, h)))

def gi_IXor(+d: Word(5n), +s: Word(5n), +m: I.Mach, +h: {I.guard(I.IXor{d, s}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.IXor{d, s}, I.apply(I.IXor{d, s}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.IXor{d, s}, I.apply(I.IXor{d, s}, m)), I.guard(I.IXor{d, s}, m), I.Ok{}, g1_xfer(I.apply(I.IXor{d, s}, m), m, d, I.rsame(d, s), I.Ok{}, br_ap(I.IXor{d, s}, m)), h)

def ui_IXor(+d: Word(5n), +s: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.IXor{d, s})) == True{} : Bool}, +h: {I.guard(I.IXor{d, s}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.IXor{d, s}, I.apply(I.IXor{d, s}, m)) == m : I.Mach}:
  undo_xor(m, d, I.reg(m, s), I.reg(I.xorv(m, d, I.reg(m, s)), s), and_true_l(I.rexists(m, d), I.all_exist(m, I.RCons{s, I.RNil{}}), ex), g1_d(m, d, I.rsame(d, s), I.Ok{}, h), reg_setreg_other(m, d, s, Word.xor(32n, I.reg(m, d), I.reg(m, s)), g1_alias(m, d, I.rsame(d, s), I.Ok{}, h)))

def gi_INeg(+d: Word(5n), +m: I.Mach, +h: {I.guard(I.INeg{d}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.INeg{d}, I.apply(I.INeg{d}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.INeg{d}, I.apply(I.INeg{d}, m)), I.guard(I.INeg{d}, m), I.Ok{}, g1_xfer(I.apply(I.INeg{d}, m), m, d, False{}, I.Ok{}, br_ap(I.INeg{d}, m)), h)

def ui_INeg(+d: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.INeg{d})) == True{} : Bool}, +h: {I.guard(I.INeg{d}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.INeg{d}, I.apply(I.INeg{d}, m)) == m : I.Mach}:
  undo_neg(m, d, and_true_l(I.rexists(m, d), I.all_exist(m, I.RNil{}), ex), g1_d(m, d, False{}, I.Ok{}, h))

def gi_IAddi(+d: Word(5n), +imm: Word(16n), +m: I.Mach, +h: {I.guard(I.IAddi{d, imm}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.IAddi{d, imm}, I.apply(I.IAddi{d, imm}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.IAddi{d, imm}, I.apply(I.IAddi{d, imm}, m)), I.guard(I.IAddi{d, imm}, m), I.Ok{}, g1_xfer(I.apply(I.IAddi{d, imm}, m), m, d, False{}, I.Ok{}, br_ap(I.IAddi{d, imm}, m)), h)

def ui_IAddi(+d: Word(5n), +imm: Word(16n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.IAddi{d, imm})) == True{} : Bool}, +h: {I.guard(I.IAddi{d, imm}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.IAddi{d, imm}, I.apply(I.IAddi{d, imm}, m)) == m : I.Mach}:
  undo_add(m, d, I.sext16(imm), I.sext16(imm), and_true_l(I.rexists(m, d), I.all_exist(m, I.RNil{}), ex), g1_d(m, d, False{}, I.Ok{}, h), {==})

def gi_IXori(+d: Word(5n), +imm: Word(16n), +m: I.Mach, +h: {I.guard(I.IXori{d, imm}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.IXori{d, imm}, I.apply(I.IXori{d, imm}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.IXori{d, imm}, I.apply(I.IXori{d, imm}, m)), I.guard(I.IXori{d, imm}, m), I.Ok{}, g1_xfer(I.apply(I.IXori{d, imm}, m), m, d, False{}, I.Ok{}, br_ap(I.IXori{d, imm}, m)), h)

def ui_IXori(+d: Word(5n), +imm: Word(16n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.IXori{d, imm})) == True{} : Bool}, +h: {I.guard(I.IXori{d, imm}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.IXori{d, imm}, I.apply(I.IXori{d, imm}, m)) == m : I.Mach}:
  undo_xor(m, d, I.zext16(imm), I.zext16(imm), and_true_l(I.rexists(m, d), I.all_exist(m, I.RNil{}), ex), g1_d(m, d, False{}, I.Ok{}, h), {==})

def gi_IAndx(+d: Word(5n), +a: Word(5n), +b: Word(5n), +m: I.Mach, +h: {I.guard(I.IAndx{d, a, b}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.IAndx{d, a, b}, I.apply(I.IAndx{d, a, b}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.IAndx{d, a, b}, I.apply(I.IAndx{d, a, b}, m)), I.guard(I.IAndx{d, a, b}, m), I.Ok{}, g1_xfer(I.apply(I.IAndx{d, a, b}, m), m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, br_ap(I.IAndx{d, a, b}, m)), h)

def ui_IAndx(+d: Word(5n), +a: Word(5n), +b: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.IAndx{d, a, b})) == True{} : Bool}, +h: {I.guard(I.IAndx{d, a, b}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.IAndx{d, a, b}, I.apply(I.IAndx{d, a, b}, m)) == m : I.Mach}:
  undo_xor(m, d, Word.and(32n, I.reg(m, a), I.reg(m, b)), Word.and(32n, I.reg(I.setreg(m, d, Word.xor(32n, I.reg(m, d), Word.and(32n, I.reg(m, a), I.reg(m, b)))), a), I.reg(I.setreg(m, d, Word.xor(32n, I.reg(m, d), Word.and(32n, I.reg(m, a), I.reg(m, b)))), b)), and_true_l(I.rexists(m, d), I.all_exist(m, I.RCons{a, I.RCons{b, I.RNil{}}}), ex), g1_d(m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, h), ev_bin_and(m, d, Word.xor(32n, I.reg(m, d), Word.and(32n, I.reg(m, a), I.reg(m, b))), a, b, or_false_l(I.rsame(d, a), I.rsame(d, b), g1_alias(m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, h)), or_false_r(I.rsame(d, a), I.rsame(d, b), g1_alias(m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, h))))

def gi_IOrx(+d: Word(5n), +a: Word(5n), +b: Word(5n), +m: I.Mach, +h: {I.guard(I.IOrx{d, a, b}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.IOrx{d, a, b}, I.apply(I.IOrx{d, a, b}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.IOrx{d, a, b}, I.apply(I.IOrx{d, a, b}, m)), I.guard(I.IOrx{d, a, b}, m), I.Ok{}, g1_xfer(I.apply(I.IOrx{d, a, b}, m), m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, br_ap(I.IOrx{d, a, b}, m)), h)

def ui_IOrx(+d: Word(5n), +a: Word(5n), +b: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.IOrx{d, a, b})) == True{} : Bool}, +h: {I.guard(I.IOrx{d, a, b}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.IOrx{d, a, b}, I.apply(I.IOrx{d, a, b}, m)) == m : I.Mach}:
  undo_xor(m, d, Word.or(32n, I.reg(m, a), I.reg(m, b)), Word.or(32n, I.reg(I.setreg(m, d, Word.xor(32n, I.reg(m, d), Word.or(32n, I.reg(m, a), I.reg(m, b)))), a), I.reg(I.setreg(m, d, Word.xor(32n, I.reg(m, d), Word.or(32n, I.reg(m, a), I.reg(m, b)))), b)), and_true_l(I.rexists(m, d), I.all_exist(m, I.RCons{a, I.RCons{b, I.RNil{}}}), ex), g1_d(m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, h), ev_bin_or(m, d, Word.xor(32n, I.reg(m, d), Word.or(32n, I.reg(m, a), I.reg(m, b))), a, b, or_false_l(I.rsame(d, a), I.rsame(d, b), g1_alias(m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, h)), or_false_r(I.rsame(d, a), I.rsame(d, b), g1_alias(m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, h))))

def gi_IMac(+d: Word(5n), +a: Word(5n), +b: Word(5n), +m: I.Mach, +h: {I.guard(I.IMac{d, a, b}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.IMac{d, a, b}, I.apply(I.IMac{d, a, b}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.IMac{d, a, b}, I.apply(I.IMac{d, a, b}, m)), I.guard(I.IMac{d, a, b}, m), I.Ok{}, g1_xfer(I.apply(I.IMac{d, a, b}, m), m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, br_ap(I.IMac{d, a, b}, m)), h)

def ui_IMac(+d: Word(5n), +a: Word(5n), +b: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.IMac{d, a, b})) == True{} : Bool}, +h: {I.guard(I.IMac{d, a, b}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.IMac{d, a, b}, I.apply(I.IMac{d, a, b}, m)) == m : I.Mach}:
  undo_add(m, d, Word.mul(32n, I.reg(m, a), I.reg(m, b)), Word.mul(32n, I.reg(I.setreg(m, d, Word.add(32n, I.reg(m, d), Word.mul(32n, I.reg(m, a), I.reg(m, b)))), a), I.reg(I.setreg(m, d, Word.add(32n, I.reg(m, d), Word.mul(32n, I.reg(m, a), I.reg(m, b)))), b)), and_true_l(I.rexists(m, d), I.all_exist(m, I.RCons{a, I.RCons{b, I.RNil{}}}), ex), g1_d(m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, h), ev_bin_mul(m, d, Word.add(32n, I.reg(m, d), Word.mul(32n, I.reg(m, a), I.reg(m, b))), a, b, or_false_l(I.rsame(d, a), I.rsame(d, b), g1_alias(m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, h)), or_false_r(I.rsame(d, a), I.rsame(d, b), g1_alias(m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, h))))

def gi_ISllx(+d: Word(5n), +a: Word(5n), +sh: Word(5n), +m: I.Mach, +h: {I.guard(I.ISllx{d, a, sh}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.ISllx{d, a, sh}, I.apply(I.ISllx{d, a, sh}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.ISllx{d, a, sh}, I.apply(I.ISllx{d, a, sh}, m)), I.guard(I.ISllx{d, a, sh}, m), I.Ok{}, g1_xfer(I.apply(I.ISllx{d, a, sh}, m), m, d, I.rsame(d, a), I.Ok{}, br_ap(I.ISllx{d, a, sh}, m)), h)

def ui_ISllx(+d: Word(5n), +a: Word(5n), +sh: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.ISllx{d, a, sh})) == True{} : Bool}, +h: {I.guard(I.ISllx{d, a, sh}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.ISllx{d, a, sh}, I.apply(I.ISllx{d, a, sh}, m)) == m : I.Mach}:
  undo_xor(m, d, I.shlk(I.rn(sh), I.reg(m, a)), I.shlk(I.rn(sh), I.reg(I.setreg(m, d, Word.xor(32n, I.reg(m, d), I.shlk(I.rn(sh), I.reg(m, a)))), a)), and_true_l(I.rexists(m, d), I.all_exist(m, I.RCons{a, I.RNil{}}), ex), g1_d(m, d, I.rsame(d, a), I.Ok{}, h), Equal.cong(Word(32n), Word(32n), x => I.shlk(I.rn(sh), x), I.reg(I.setreg(m, d, Word.xor(32n, I.reg(m, d), I.shlk(I.rn(sh), I.reg(m, a)))), a), I.reg(m, a), reg_setreg_other(m, d, a, Word.xor(32n, I.reg(m, d), I.shlk(I.rn(sh), I.reg(m, a))), g1_alias(m, d, I.rsame(d, a), I.Ok{}, h))))

def gi_ISrlx(+d: Word(5n), +a: Word(5n), +sh: Word(5n), +m: I.Mach, +h: {I.guard(I.ISrlx{d, a, sh}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.ISrlx{d, a, sh}, I.apply(I.ISrlx{d, a, sh}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.ISrlx{d, a, sh}, I.apply(I.ISrlx{d, a, sh}, m)), I.guard(I.ISrlx{d, a, sh}, m), I.Ok{}, g1_xfer(I.apply(I.ISrlx{d, a, sh}, m), m, d, I.rsame(d, a), I.Ok{}, br_ap(I.ISrlx{d, a, sh}, m)), h)

def ui_ISrlx(+d: Word(5n), +a: Word(5n), +sh: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.ISrlx{d, a, sh})) == True{} : Bool}, +h: {I.guard(I.ISrlx{d, a, sh}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.ISrlx{d, a, sh}, I.apply(I.ISrlx{d, a, sh}, m)) == m : I.Mach}:
  undo_xor(m, d, I.shrk(I.rn(sh), I.reg(m, a)), I.shrk(I.rn(sh), I.reg(I.setreg(m, d, Word.xor(32n, I.reg(m, d), I.shrk(I.rn(sh), I.reg(m, a)))), a)), and_true_l(I.rexists(m, d), I.all_exist(m, I.RCons{a, I.RNil{}}), ex), g1_d(m, d, I.rsame(d, a), I.Ok{}, h), Equal.cong(Word(32n), Word(32n), x => I.shrk(I.rn(sh), x), I.reg(I.setreg(m, d, Word.xor(32n, I.reg(m, d), I.shrk(I.rn(sh), I.reg(m, a)))), a), I.reg(m, a), reg_setreg_other(m, d, a, Word.xor(32n, I.reg(m, d), I.shrk(I.rn(sh), I.reg(m, a))), g1_alias(m, d, I.rsame(d, a), I.Ok{}, h))))

def gi_ISwap(+a: Word(5n), +b: Word(5n), +m: I.Mach, +h: {I.guard(I.ISwap{a, b}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.ISwap{a, b}, I.apply(I.ISwap{a, b}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.ISwap{a, b}, I.apply(I.ISwap{a, b}, m)), I.guard(I.ISwap{a, b}, m), I.Ok{}, g1_xfer(I.apply(I.ISwap{a, b}, m), m, a, I.rsame(a, b), I.first(Bool.not(I.zero_reg(b)), I.TZero{}, I.Ok{}), br_ap(I.ISwap{a, b}, m)), h)

def ui_ISwap(+a: Word(5n), +b: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.ISwap{a, b})) == True{} : Bool}, +h: {I.guard(I.ISwap{a, b}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.ISwap{a, b}, I.apply(I.ISwap{a, b}, m)) == m : I.Mach}:
  undo_swap(m, a, b, and_true_l(I.rexists(m, a), I.all_exist(m, I.RCons{b, I.RNil{}}), ex), and_true_l(I.rexists(m, b), I.all_exist(m, I.RNil{}), and_true_r(I.rexists(m, a), I.all_exist(m, I.RCons{b, I.RNil{}}), ex)), g1_d(m, a, I.rsame(a, b), I.first(Bool.not(I.zero_reg(b)), I.TZero{}, I.Ok{}), h), not_true(I.zero_reg(b), first_ok(Bool.not(I.zero_reg(b)), I.TZero{}, I.Ok{}, g1_rest(m, a, I.rsame(a, b), I.first(Bool.not(I.zero_reg(b)), I.TZero{}, I.Ok{}), h))), g1_alias(m, a, I.rsame(a, b), I.first(Bool.not(I.zero_reg(b)), I.TZero{}, I.Ok{}), h))

def gi_ICswap(+c: Word(5n), +a: Word(5n), +b: Word(5n), +m: I.Mach, +h: {I.guard(I.ICswap{c, a, b}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.ICswap{c, a, b}, I.apply(I.ICswap{c, a, b}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.ICswap{c, a, b}, I.apply(I.ICswap{c, a, b}, m)), I.guard(I.ICswap{c, a, b}, m), I.Ok{}, g1_xfer(I.apply(I.ICswap{c, a, b}, m), m, a, Bool.or(I.rsame(a, b), Bool.or(I.rsame(c, a), I.rsame(c, b))), I.first(Bool.not(I.zero_reg(b)), I.TZero{}, I.Ok{}), br_ap(I.ICswap{c, a, b}, m)), h)

def ui_ICswap(+c: Word(5n), +a: Word(5n), +b: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.ICswap{c, a, b})) == True{} : Bool}, +h: {I.guard(I.ICswap{c, a, b}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.ICswap{c, a, b}, I.apply(I.ICswap{c, a, b}, m)) == m : I.Mach}:
  undo_cswap(I.nonzero(32n, I.reg(m, c)), m, a, b, c, {==}, and_true_l(I.rexists(m, a), I.all_exist(m, I.RCons{b, I.RNil{}}), and_true_r(I.rexists(m, c), I.all_exist(m, I.RCons{a, I.RCons{b, I.RNil{}}}), ex)), and_true_l(I.rexists(m, b), I.all_exist(m, I.RNil{}), and_true_r(I.rexists(m, a), I.all_exist(m, I.RCons{b, I.RNil{}}), and_true_r(I.rexists(m, c), I.all_exist(m, I.RCons{a, I.RCons{b, I.RNil{}}}), ex))), g1_d(m, a, Bool.or(I.rsame(a, b), Bool.or(I.rsame(c, a), I.rsame(c, b))), I.first(Bool.not(I.zero_reg(b)), I.TZero{}, I.Ok{}), h), not_true(I.zero_reg(b), first_ok(Bool.not(I.zero_reg(b)), I.TZero{}, I.Ok{}, g1_rest(m, a, Bool.or(I.rsame(a, b), Bool.or(I.rsame(c, a), I.rsame(c, b))), I.first(Bool.not(I.zero_reg(b)), I.TZero{}, I.Ok{}), h))), or_false_l(I.rsame(a, b), Bool.or(I.rsame(c, a), I.rsame(c, b)), g1_alias(m, a, Bool.or(I.rsame(a, b), Bool.or(I.rsame(c, a), I.rsame(c, b))), I.first(Bool.not(I.zero_reg(b)), I.TZero{}, I.Ok{}), h)), rsame_sym(c, a, or_false_l(I.rsame(c, a), I.rsame(c, b), or_false_r(I.rsame(a, b), Bool.or(I.rsame(c, a), I.rsame(c, b)), g1_alias(m, a, Bool.or(I.rsame(a, b), Bool.or(I.rsame(c, a), I.rsame(c, b))), I.first(Bool.not(I.zero_reg(b)), I.TZero{}, I.Ok{}), h)))), rsame_sym(c, b, or_false_r(I.rsame(c, a), I.rsame(c, b), or_false_r(I.rsame(a, b), Bool.or(I.rsame(c, a), I.rsame(c, b)), g1_alias(m, a, Bool.or(I.rsame(a, b), Bool.or(I.rsame(c, a), I.rsame(c, b))), I.first(Bool.not(I.zero_reg(b)), I.TZero{}, I.Ok{}), h)))))

def gi_IExch(+d: Word(5n), +a: Word(5n), +m: I.Mach, +h: {I.guard(I.IExch{d, a}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.IExch{d, a}, I.apply(I.IExch{d, a}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.IExch{d, a}, I.apply(I.IExch{d, a}, m)), I.guard(I.IExch{d, a}, m), I.Ok{}, g1m_xfer(I.apply(I.IExch{d, a}, m), m, d, I.rsame(d, a), a, br_ap(I.IExch{d, a}, m), ea_xfer(I.apply(I.IExch{d, a}, m), m, a, Equal.trans(Word(32n), I.reg(I.exch(m, d, a), a), I.reg(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), a), I.reg(m, a), reg_setreg_other(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), d, a, I.mget(m, Word.to_nat(32n, I.reg(m, a))), g1_alias(m, d, I.rsame(d, a), I.first(I.addr_ok(m, a), I.TMem{}, I.Ok{}), h)), reg_setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d), a)), Equal.trans(Nat, I.mlen(I.exch(m, d, a)), I.mlen(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d))), I.mlen(m), mlen_setreg(I.setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d)), d, I.mget(m, Word.to_nat(32n, I.reg(m, a)))), mlen_setmem(m, Word.to_nat(32n, I.reg(m, a)), I.reg(m, d))))), h)

def ui_IExch(+d: Word(5n), +a: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.IExch{d, a})) == True{} : Bool}, +h: {I.guard(I.IExch{d, a}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.IExch{d, a}, I.apply(I.IExch{d, a}, m)) == m : I.Mach}:
  undo_exch(m, d, a, and_true_l(I.rexists(m, d), I.all_exist(m, I.RCons{a, I.RNil{}}), ex), g1_d(m, d, I.rsame(d, a), I.first(I.addr_ok(m, a), I.TMem{}, I.Ok{}), h), g1_alias(m, d, I.rsame(d, a), I.first(I.addr_ok(m, a), I.TMem{}, I.Ok{}), h), first_ok(I.addr_ok(m, a), I.TMem{}, I.Ok{}, g1_rest(m, d, I.rsame(d, a), I.first(I.addr_ok(m, a), I.TMem{}, I.Ok{}), h)))

def gi_IMxor(+d: Word(5n), +a: Word(5n), +m: I.Mach, +h: {I.guard(I.IMxor{d, a}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.IMxor{d, a}, I.apply(I.IMxor{d, a}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.IMxor{d, a}, I.apply(I.IMxor{d, a}, m)), I.guard(I.IMxor{d, a}, m), I.Ok{}, g1m_xfer(I.apply(I.IMxor{d, a}, m), m, d, I.rsame(d, a), a, br_ap(I.IMxor{d, a}, m), ea_xfer(I.apply(I.IMxor{d, a}, m), m, a, reg_setreg_other(m, d, a, Word.xor(32n, I.reg(m, d), I.mget(m, Word.to_nat(32n, I.reg(m, a)))), g1_alias(m, d, I.rsame(d, a), I.first(I.addr_ok(m, a), I.TMem{}, I.Ok{}), h)), mlen_setreg(m, d, Word.xor(32n, I.reg(m, d), I.mget(m, Word.to_nat(32n, I.reg(m, a))))))), h)

def ui_IMxor(+d: Word(5n), +a: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.IMxor{d, a})) == True{} : Bool}, +h: {I.guard(I.IMxor{d, a}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.IMxor{d, a}, I.apply(I.IMxor{d, a}, m)) == m : I.Mach}:
  undo_xor(m, d, I.mget(m, Word.to_nat(32n, I.reg(m, a))), I.mget(I.setreg(m, d, Word.xor(32n, I.reg(m, d), I.mget(m, Word.to_nat(32n, I.reg(m, a))))), Word.to_nat(32n, I.reg(I.setreg(m, d, Word.xor(32n, I.reg(m, d), I.mget(m, Word.to_nat(32n, I.reg(m, a))))), a))), and_true_l(I.rexists(m, d), I.all_exist(m, I.RCons{a, I.RNil{}}), ex), g1_d(m, d, I.rsame(d, a), I.first(I.addr_ok(m, a), I.TMem{}, I.Ok{}), h), ev_mx(m, d, Word.xor(32n, I.reg(m, d), I.mget(m, Word.to_nat(32n, I.reg(m, a)))), a, g1_alias(m, d, I.rsame(d, a), I.first(I.addr_ok(m, a), I.TMem{}, I.Ok{}), h)))


# Branches
# --------

def gi_IRotl(+d: Word(5n), +sh: Word(5n), +m: I.Mach, +h: {I.guard(I.IRotl{d, sh}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.IRotl{d, sh}, I.apply(I.IRotl{d, sh}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.IRotl{d, sh}, I.apply(I.IRotl{d, sh}, m)), I.guard(I.IRotl{d, sh}, m), I.Ok{}, g1_xfer(I.apply(I.IRotl{d, sh}, m), m, d, False{}, I.Ok{}, br_ap(I.IRotl{d, sh}, m)), h)

def ui_IRotl(+d: Word(5n), +sh: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.IRotl{d, sh})) == True{} : Bool}, +h: {I.guard(I.IRotl{d, sh}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.IRotl{d, sh}, I.apply(I.IRotl{d, sh}, m)) == m : I.Mach}:
  undo_rl(m, d, I.rn(sh), and_true_l(I.rexists(m, d), I.all_exist(m, I.RNil{}), ex), g1_d(m, d, False{}, I.Ok{}, h))

def gi_IRotr(+d: Word(5n), +sh: Word(5n), +m: I.Mach, +h: {I.guard(I.IRotr{d, sh}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.IRotr{d, sh}, I.apply(I.IRotr{d, sh}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.IRotr{d, sh}, I.apply(I.IRotr{d, sh}, m)), I.guard(I.IRotr{d, sh}, m), I.Ok{}, g1_xfer(I.apply(I.IRotr{d, sh}, m), m, d, False{}, I.Ok{}, br_ap(I.IRotr{d, sh}, m)), h)

def ui_IRotr(+d: Word(5n), +sh: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.IRotr{d, sh})) == True{} : Bool}, +h: {I.guard(I.IRotr{d, sh}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.IRotr{d, sh}, I.apply(I.IRotr{d, sh}, m)) == m : I.Mach}:
  undo_lr(m, d, I.rn(sh), and_true_l(I.rexists(m, d), I.all_exist(m, I.RNil{}), ex), g1_d(m, d, False{}, I.Ok{}, h))

def gi_ISltux(+d: Word(5n), +a: Word(5n), +b: Word(5n), +m: I.Mach, +h: {I.guard(I.ISltux{d, a, b}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.ISltux{d, a, b}, I.apply(I.ISltux{d, a, b}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.ISltux{d, a, b}, I.apply(I.ISltux{d, a, b}, m)), I.guard(I.ISltux{d, a, b}, m), I.Ok{}, g1_xfer(I.apply(I.ISltux{d, a, b}, m), m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, br_ap(I.ISltux{d, a, b}, m)), h)

def ui_ISltux(+d: Word(5n), +a: Word(5n), +b: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.ISltux{d, a, b})) == True{} : Bool}, +h: {I.guard(I.ISltux{d, a, b}, m) == I.Ok{} : I.Chk}) -> {I.unapply(I.ISltux{d, a, b}, I.apply(I.ISltux{d, a, b}, m)) == m : I.Mach}:
  undo_xor(m, d, I.ltu(I.reg(m, a), I.reg(m, b)), I.ltu(I.reg(I.setreg(m, d, Word.xor(32n, I.reg(m, d), I.ltu(I.reg(m, a), I.reg(m, b)))), a), I.reg(I.setreg(m, d, Word.xor(32n, I.reg(m, d), I.ltu(I.reg(m, a), I.reg(m, b)))), b)), and_true_l(I.rexists(m, d), I.all_exist(m, I.RCons{a, I.RCons{b, I.RNil{}}}), ex), g1_d(m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, h), ev_bin_ltu(m, d, Word.xor(32n, I.reg(m, d), I.ltu(I.reg(m, a), I.reg(m, b))), a, b, or_false_l(I.rsame(d, a), I.rsame(d, b), g1_alias(m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, h)), or_false_r(I.rsame(d, a), I.rsame(d, b), g1_alias(m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, h))))

def bz_ok(+m: I.Mach, +h2: {I.isz(I.brof(m)) == True{} : Bool}) -> {I.brz(m, I.Run{m}) == I.Run{m} : I.Res}:
  %Equal.sym(Bool, I.isz(I.brof(m)), True{}, h2) : {I.chk(_, I.TCome{}, m, I.Run{m}) == I.Run{m} : I.Res}
  {==}

# a come-from at the target undoes a taken branch
def cf_back(+m: I.Mach, +o: Word(32n), +h2: {I.isz(I.brof(m)) == True{} : Bool}) -> {I.come_from(True{}, o, I.setbr(m, o)) == I.Run{m} : I.Res}:
  %Equal.sym(Word(32n), I.brof(I.setbr(m, o)), o, brof_setbr(m, o)) : {I.chk(I.wsame(_, o), I.TCome{}, I.setbr(m, o), I.Run{I.setbr(I.setbr(m, o), Word.zero(32n))}) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.weq(32n, o, o), True{}, weq_refl(32n, o)) : {I.chk(_, I.TCome{}, I.setbr(m, o), I.Run{I.setbr(I.setbr(m, o), Word.zero(32n))}) == I.Run{m} : I.Res}
  %Equal.sym(I.Mach, I.setbr(I.setbr(m, o), Word.zero(32n)), I.setbr(m, Word.zero(32n)), setbr_setbr(m, o, Word.zero(32n))) : {I.Run{_} == I.Run{m} : I.Res}
  %isz_sound(I.brof(m), h2) : {I.Run{I.setbr(m, _)} == I.Run{m} : I.Res}
  Equal.cong(I.Mach, I.Res, x => I.Run{x}, I.setbr(m, I.brof(m)), m, setbr_brof(m))

# a branch at the source undoes a matched come-from
def bf_back(+m: I.Mach, +o: Word(32n), +h: {I.wsame(I.brof(m), o) == True{} : Bool}) -> {I.br_from(True{}, o, I.setbr(m, Word.zero(32n))) == I.Run{m} : I.Res}:
  %Equal.sym(Word(32n), I.brof(I.setbr(m, Word.zero(32n))), Word.zero(32n), brof_setbr(m, Word.zero(32n))) :
    {I.chk(I.isz(_), I.TCome{}, I.setbr(m, Word.zero(32n)), I.Run{I.setbr(I.setbr(m, Word.zero(32n)), o)}) == I.Run{m} : I.Res}
  %Equal.sym(I.Mach, I.setbr(I.setbr(m, Word.zero(32n)), o), I.setbr(m, o), setbr_setbr(m, Word.zero(32n), o)) : {I.Run{_} == I.Run{m} : I.Res}
  %weq_sound(32n, I.brof(m), o, h) : {I.Run{I.setbr(m, _)} == I.Run{m} : I.Res}
  Equal.cong(I.Mach, I.Res, x => I.Run{x}, I.setbr(m, I.brof(m)), m, setbr_brof(m))

def bpk_br(+m: I.Mach, +o: Word(32n), +i: I.Instr, +nw: {I.wakes(i) == False{} : Bool}, +nb: {I.bwakes(i) == False{} : Bool}, +e3: {I.park_ok(m, i) == True{} : Bool}) ->
  {I.bpark_ok(I.setbr(m, o), i) == True{} : Bool}:
  bpark_same(I.setbr(m, o), m, i, pk_setbr(m, o), nw, nb, e3)

def bpk_id(+m: I.Mach, +i: I.Instr, +nw: {I.wakes(i) == False{} : Bool}, +nb: {I.bwakes(i) == False{} : Bool}, +e3: {I.park_ok(m, i) == True{} : Bool}) ->
  {I.bpark_ok(m, i) == True{} : Bool}:
  bpark_same(m, m, i, {==}, nw, nb, e3)

def t_IBnz(+m: I.Mach, +s: Word(5n), +off: Word(16n), +ec: {I.nonzero(32n, I.reg(m, s)) == True{} : Bool}, +h2: {I.isz(I.brof(m)) == True{} : Bool}) ->
  {I.bwd(I.IBnz{s, off}, I.setbr(m, I.sext16(off))) == I.Run{m} : I.Res}:
  %Equal.sym(Word(32n), I.reg(I.setbr(m, I.sext16(off)), s), I.reg(m, s), reg_setbr(m, I.sext16(off), s)) : {I.come_from(I.nonzero(32n, _), I.sext16(off), I.setbr(m, I.sext16(off))) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.nonzero(32n, I.reg(m, s)), True{}, ec) : {I.come_from(_, I.sext16(off), I.setbr(m, I.sext16(off))) == I.Run{m} : I.Res}
  cf_back(m, I.sext16(off), h2)

def f_IBnz(+m: I.Mach, +s: Word(5n), +off: Word(16n), +ec: {I.nonzero(32n, I.reg(m, s)) == False{} : Bool}, +h2: {I.isz(I.brof(m)) == True{} : Bool}) ->
  {I.bwd(I.IBnz{s, off}, m) == I.Run{m} : I.Res}:
  %Equal.sym(Bool, I.nonzero(32n, I.reg(m, s)), False{}, ec) : {I.come_from(_, I.sext16(off), m) == I.Run{m} : I.Res}
  bz_ok(m, h2)

def fb_IBnz(+m: I.Mach, +s: Word(5n), +off: Word(16n), c: Bool, +ec: {I.nonzero(32n, I.reg(m, s)) == c : Bool}, +ef: {I.fetch(m) == I.IBnz{s, off} : I.Instr},
  +e: {I.pc_ok(m, I.pcof(m)) == True{} : Bool}, +e2: {I.all_exist(m, I.operands(I.IBnz{s, off})) == True{} : Bool}, +e3: {I.park_ok(m, I.IBnz{s, off}) == True{} : Bool}) ->
  {Laws.bres(I.advance(I.br_from(c, I.sext16(off), m))) == Laws.restored(I.advance(I.br_from(c, I.sext16(off), m)), m) : I.Res}:
  match c:
    case True{}:
      chk_fb(I.isz(I.brof(m)), I.TCome{}, m, I.Run{I.setbr(m, I.sext16(off))},
        h2 => back_ok(I.IBnz{s, off}, m, I.setbr(m, I.sext16(off)), f0_setbr(m, I.sext16(off)), ef, e, e2, bpk_br(m, I.sext16(off), I.IBnz{s, off}, {==}, {==}, e3), t_IBnz(m, s, off, ec, h2)))
    case False{}:
      chk_fb(I.isz(I.brof(m)), I.TCome{}, m, I.Run{m},
        h2 => back_ok(I.IBnz{s, off}, m, m, {==}, ef, e, e2, bpk_id(m, I.IBnz{s, off}, {==}, {==}, e3), f_IBnz(m, s, off, ec, h2)))

def t_ICbnz(+m: I.Mach, +s: Word(5n), +off: Word(16n), +ec: {I.nonzero(32n, I.reg(m, s)) == True{} : Bool}, +h: {I.wsame(I.brof(m), I.sext16(off)) == True{} : Bool}) ->
  {I.bwd(I.ICbnz{s, off}, I.setbr(m, Word.zero(32n))) == I.Run{m} : I.Res}:
  %Equal.sym(Word(32n), I.reg(I.setbr(m, Word.zero(32n)), s), I.reg(m, s), reg_setbr(m, Word.zero(32n), s)) : {I.br_from(I.nonzero(32n, _), I.sext16(off), I.setbr(m, Word.zero(32n))) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.nonzero(32n, I.reg(m, s)), True{}, ec) : {I.br_from(_, I.sext16(off), I.setbr(m, Word.zero(32n))) == I.Run{m} : I.Res}
  bf_back(m, I.sext16(off), h)

def f_ICbnz(+m: I.Mach, +s: Word(5n), +off: Word(16n), +ec: {I.nonzero(32n, I.reg(m, s)) == False{} : Bool}, +h2: {I.isz(I.brof(m)) == True{} : Bool}) ->
  {I.bwd(I.ICbnz{s, off}, m) == I.Run{m} : I.Res}:
  %Equal.sym(Bool, I.nonzero(32n, I.reg(m, s)), False{}, ec) : {I.br_from(_, I.sext16(off), m) == I.Run{m} : I.Res}
  bz_ok(m, h2)

def fb_ICbnz(+m: I.Mach, +s: Word(5n), +off: Word(16n), c: Bool, +ec: {I.nonzero(32n, I.reg(m, s)) == c : Bool}, +ef: {I.fetch(m) == I.ICbnz{s, off} : I.Instr},
  +e: {I.pc_ok(m, I.pcof(m)) == True{} : Bool}, +e2: {I.all_exist(m, I.operands(I.ICbnz{s, off})) == True{} : Bool}, +e3: {I.park_ok(m, I.ICbnz{s, off}) == True{} : Bool}) ->
  {Laws.bres(I.advance(I.come_from(c, I.sext16(off), m))) == Laws.restored(I.advance(I.come_from(c, I.sext16(off), m)), m) : I.Res}:
  match c:
    case True{}:
      chk_fb(I.wsame(I.brof(m), I.sext16(off)), I.TCome{}, m, I.Run{I.setbr(m, Word.zero(32n))},
        h => back_ok(I.ICbnz{s, off}, m, I.setbr(m, Word.zero(32n)), f0_setbr(m, Word.zero(32n)), ef, e, e2, bpk_br(m, Word.zero(32n), I.ICbnz{s, off}, {==}, {==}, e3), t_ICbnz(m, s, off, ec, h)))
    case False{}:
      chk_fb(I.isz(I.brof(m)), I.TCome{}, m, I.Run{m},
        h2 => back_ok(I.ICbnz{s, off}, m, m, {==}, ef, e, e2, bpk_id(m, I.ICbnz{s, off}, {==}, {==}, e3), f_ICbnz(m, s, off, ec, h2)))

def t_IBgtz(+m: I.Mach, +s: Word(5n), +off: Word(16n), +ec: {I.gtz(I.reg(m, s)) == True{} : Bool}, +h2: {I.isz(I.brof(m)) == True{} : Bool}) ->
  {I.bwd(I.IBgtz{s, off}, I.setbr(m, I.sext16(off))) == I.Run{m} : I.Res}:
  %Equal.sym(Word(32n), I.reg(I.setbr(m, I.sext16(off)), s), I.reg(m, s), reg_setbr(m, I.sext16(off), s)) : {I.come_from(I.gtz(_), I.sext16(off), I.setbr(m, I.sext16(off))) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.gtz(I.reg(m, s)), True{}, ec) : {I.come_from(_, I.sext16(off), I.setbr(m, I.sext16(off))) == I.Run{m} : I.Res}
  cf_back(m, I.sext16(off), h2)

def f_IBgtz(+m: I.Mach, +s: Word(5n), +off: Word(16n), +ec: {I.gtz(I.reg(m, s)) == False{} : Bool}, +h2: {I.isz(I.brof(m)) == True{} : Bool}) ->
  {I.bwd(I.IBgtz{s, off}, m) == I.Run{m} : I.Res}:
  %Equal.sym(Bool, I.gtz(I.reg(m, s)), False{}, ec) : {I.come_from(_, I.sext16(off), m) == I.Run{m} : I.Res}
  bz_ok(m, h2)

def fb_IBgtz(+m: I.Mach, +s: Word(5n), +off: Word(16n), c: Bool, +ec: {I.gtz(I.reg(m, s)) == c : Bool}, +ef: {I.fetch(m) == I.IBgtz{s, off} : I.Instr},
  +e: {I.pc_ok(m, I.pcof(m)) == True{} : Bool}, +e2: {I.all_exist(m, I.operands(I.IBgtz{s, off})) == True{} : Bool}, +e3: {I.park_ok(m, I.IBgtz{s, off}) == True{} : Bool}) ->
  {Laws.bres(I.advance(I.br_from(c, I.sext16(off), m))) == Laws.restored(I.advance(I.br_from(c, I.sext16(off), m)), m) : I.Res}:
  match c:
    case True{}:
      chk_fb(I.isz(I.brof(m)), I.TCome{}, m, I.Run{I.setbr(m, I.sext16(off))},
        h2 => back_ok(I.IBgtz{s, off}, m, I.setbr(m, I.sext16(off)), f0_setbr(m, I.sext16(off)), ef, e, e2, bpk_br(m, I.sext16(off), I.IBgtz{s, off}, {==}, {==}, e3), t_IBgtz(m, s, off, ec, h2)))
    case False{}:
      chk_fb(I.isz(I.brof(m)), I.TCome{}, m, I.Run{m},
        h2 => back_ok(I.IBgtz{s, off}, m, m, {==}, ef, e, e2, bpk_id(m, I.IBgtz{s, off}, {==}, {==}, e3), f_IBgtz(m, s, off, ec, h2)))

def t_ICbgtz(+m: I.Mach, +s: Word(5n), +off: Word(16n), +ec: {I.gtz(I.reg(m, s)) == True{} : Bool}, +h: {I.wsame(I.brof(m), I.sext16(off)) == True{} : Bool}) ->
  {I.bwd(I.ICbgtz{s, off}, I.setbr(m, Word.zero(32n))) == I.Run{m} : I.Res}:
  %Equal.sym(Word(32n), I.reg(I.setbr(m, Word.zero(32n)), s), I.reg(m, s), reg_setbr(m, Word.zero(32n), s)) : {I.br_from(I.gtz(_), I.sext16(off), I.setbr(m, Word.zero(32n))) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.gtz(I.reg(m, s)), True{}, ec) : {I.br_from(_, I.sext16(off), I.setbr(m, Word.zero(32n))) == I.Run{m} : I.Res}
  bf_back(m, I.sext16(off), h)

def f_ICbgtz(+m: I.Mach, +s: Word(5n), +off: Word(16n), +ec: {I.gtz(I.reg(m, s)) == False{} : Bool}, +h2: {I.isz(I.brof(m)) == True{} : Bool}) ->
  {I.bwd(I.ICbgtz{s, off}, m) == I.Run{m} : I.Res}:
  %Equal.sym(Bool, I.gtz(I.reg(m, s)), False{}, ec) : {I.br_from(_, I.sext16(off), m) == I.Run{m} : I.Res}
  bz_ok(m, h2)

def fb_ICbgtz(+m: I.Mach, +s: Word(5n), +off: Word(16n), c: Bool, +ec: {I.gtz(I.reg(m, s)) == c : Bool}, +ef: {I.fetch(m) == I.ICbgtz{s, off} : I.Instr},
  +e: {I.pc_ok(m, I.pcof(m)) == True{} : Bool}, +e2: {I.all_exist(m, I.operands(I.ICbgtz{s, off})) == True{} : Bool}, +e3: {I.park_ok(m, I.ICbgtz{s, off}) == True{} : Bool}) ->
  {Laws.bres(I.advance(I.come_from(c, I.sext16(off), m))) == Laws.restored(I.advance(I.come_from(c, I.sext16(off), m)), m) : I.Res}:
  match c:
    case True{}:
      chk_fb(I.wsame(I.brof(m), I.sext16(off)), I.TCome{}, m, I.Run{I.setbr(m, Word.zero(32n))},
        h => back_ok(I.ICbgtz{s, off}, m, I.setbr(m, Word.zero(32n)), f0_setbr(m, Word.zero(32n)), ef, e, e2, bpk_br(m, Word.zero(32n), I.ICbgtz{s, off}, {==}, {==}, e3), t_ICbgtz(m, s, off, ec, h)))
    case False{}:
      chk_fb(I.isz(I.brof(m)), I.TCome{}, m, I.Run{m},
        h2 => back_ok(I.ICbgtz{s, off}, m, m, {==}, ef, e, e2, bpk_id(m, I.ICbgtz{s, off}, {==}, {==}, e3), f_ICbgtz(m, s, off, ec, h2)))

def fb_IBra(+m: I.Mach, +off: Word(26n), +ef: {I.fetch(m) == I.IBra{off} : I.Instr},
  +e: {I.pc_ok(m, I.pcof(m)) == True{} : Bool}, +e2: {I.all_exist(m, I.operands(I.IBra{off})) == True{} : Bool}, +e3: {I.park_ok(m, I.IBra{off}) == True{} : Bool}) ->
  {Laws.bres(I.advance(I.fwd(I.IBra{off}, m))) == Laws.restored(I.advance(I.fwd(I.IBra{off}, m)), m) : I.Res}:
  chk_fb(I.isz(I.brof(m)), I.TCome{}, m, I.Run{I.setbr(m, I.sext26(off))},
    h2 => back_ok(I.IBra{off}, m, I.setbr(m, I.sext26(off)), f0_setbr(m, I.sext26(off)), ef, e, e2, bpk_br(m, I.sext26(off), I.IBra{off}, {==}, {==}, e3), cf_back(m, I.sext26(off), h2)))

def fb_ICbra(+m: I.Mach, +off: Word(26n), +ef: {I.fetch(m) == I.ICbra{off} : I.Instr},
  +e: {I.pc_ok(m, I.pcof(m)) == True{} : Bool}, +e2: {I.all_exist(m, I.operands(I.ICbra{off})) == True{} : Bool}, +e3: {I.park_ok(m, I.ICbra{off}) == True{} : Bool}) ->
  {Laws.bres(I.advance(I.fwd(I.ICbra{off}, m))) == Laws.restored(I.advance(I.fwd(I.ICbra{off}, m)), m) : I.Res}:
  chk_fb(I.wsame(I.brof(m), I.sext26(off)), I.TCome{}, m, I.Run{I.setbr(m, Word.zero(32n))},
    h => back_ok(I.ICbra{off}, m, I.setbr(m, Word.zero(32n)), f0_setbr(m, Word.zero(32n)), ef, e, e2, bpk_br(m, Word.zero(32n), I.ICbra{off}, {==}, {==}, e3), bf_back(m, I.sext26(off), h)))


# SWAPBR
# ------

def swapbr_back(+m: I.Mach, +d: Word(5n), +ex: {I.rexists(m, d) == True{} : Bool}, +nz: {I.zero_reg(d) == False{} : Bool}) ->
  {I.bwd(I.ISwapbr{d}, I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d))) == I.Run{m} : I.Res}:
  %Equal.sym(Bool, I.zero_reg(d), False{}, nz) :
    {I.chk(Bool.not(_), I.TZero{}, I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d)), I.Run{I.setbr(I.setreg(I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d)), d, I.brof(I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d)))), I.reg(I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d)), d))}) == I.Run{m} : I.Res}
  %Equal.sym(Word(32n), I.brof(I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d))), I.reg(m, d), brof_setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d))) :
    {I.Run{I.setbr(I.setreg(I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d)), d, _), I.reg(I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d)), d))} == I.Run{m} : I.Res}
  %Equal.sym(Word(32n), I.reg(I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d)), d), I.brof(m),
      Equal.trans(Word(32n), I.reg(I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d)), d), I.reg(I.setreg(m, d, I.brof(m)), d), I.brof(m),
        reg_setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d), d), reg_setreg(m, d, I.brof(m), ex, nz))) :
    {I.Run{I.setbr(I.setreg(I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d)), d, I.reg(m, d)), _)} == I.Run{m} : I.Res}
  %Equal.sym(I.Mach, I.setreg(I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d)), d, I.reg(m, d)), I.setbr(I.setreg(I.setreg(m, d, I.brof(m)), d, I.reg(m, d)), I.reg(m, d)),
      setreg_setbr(I.setreg(m, d, I.brof(m)), d, I.reg(m, d), I.reg(m, d))) :
    {I.Run{I.setbr(_, I.brof(m))} == I.Run{m} : I.Res}
  %Equal.sym(I.Mach, I.setbr(I.setbr(I.setreg(I.setreg(m, d, I.brof(m)), d, I.reg(m, d)), I.reg(m, d)), I.brof(m)), I.setbr(I.setreg(I.setreg(m, d, I.brof(m)), d, I.reg(m, d)), I.brof(m)),
      setbr_setbr(I.setreg(I.setreg(m, d, I.brof(m)), d, I.reg(m, d)), I.reg(m, d), I.brof(m))) :
    {I.Run{_} == I.Run{m} : I.Res}
  %Equal.sym(I.Mach, I.setreg(I.setreg(m, d, I.brof(m)), d, I.reg(m, d)), m, undo(m, d, I.brof(m), I.reg(m, d), nz, {==})) :
    {I.Run{I.setbr(_, I.brof(m))} == I.Run{m} : I.Res}
  Equal.cong(I.Mach, I.Res, x => I.Run{x}, I.setbr(m, I.brof(m)), m, setbr_brof(m))

def fb_swapbr(+m: I.Mach, +d: Word(5n), +ef: {I.fetch(m) == I.ISwapbr{d} : I.Instr}, +e: {I.pc_ok(m, I.pcof(m)) == True{} : Bool},
  +e2: {I.all_exist(m, I.operands(I.ISwapbr{d})) == True{} : Bool}, +e3: {I.park_ok(m, I.ISwapbr{d}) == True{} : Bool}) ->
  {Laws.bres(I.advance(I.fwd(I.ISwapbr{d}, m))) == Laws.restored(I.advance(I.fwd(I.ISwapbr{d}, m)), m) : I.Res}:
  chk_fb(Bool.not(I.zero_reg(d)), I.TZero{}, m, I.Run{I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d))},
    h => back_ok(I.ISwapbr{d}, m, I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d)),
      Equal.trans(F0, f0(I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d))), f0(I.setreg(m, d, I.brof(m))), f0(m), f0_setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d)), f0_setreg(m, d, I.brof(m))),
      ef, e, e2,
      bpark_same(I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d)), m, I.ISwapbr{d},
        Equal.trans(I.WList, pkof(I.setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d))), pkof(I.setreg(m, d, I.brof(m))), pkof(m), pk_setbr(I.setreg(m, d, I.brof(m)), I.reg(m, d)), pk_setreg(m, d, I.brof(m))),
        {==}, {==}, e3),
      swapbr_back(m, d, and_true_l(I.rexists(m, d), True{}, e2), not_true(I.zero_reg(d), h))))

# Park flags
# ----------

def brof_setpk(+m: I.Mach, +d: Word(5n), +v: Word(32n)) -> {I.brof(I.setpk(m, d, v)) == I.brof(m) : Word(32n)}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      {==}

def setpk_setpk(+m: I.Mach, +d: Word(5n), +v: Word(32n), +w: Word(32n)) -> {I.setpk(I.setpk(m, d, v), d, w) == I.setpk(m, d, w) : I.Mach}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Equal.cong(I.WList, I.Mach, x => I.Mach{pc, br, dir, regs, x, mem, prog, inp, out}, I.set(I.set(pk, I.rn(d), v), I.rn(d), w), I.set(pk, I.rn(d), w), set_set(pk, I.rn(d), v, w))

def setpk_get(+m: I.Mach, +d: Word(5n)) -> {I.setpk(m, d, I.get(pkof(m), I.rn(d))) == m : I.Mach}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Equal.cong(I.WList, I.Mach, x => I.Mach{pc, br, dir, regs, x, mem, prog, inp, out}, I.set(pk, I.rn(d), I.get(pk, I.rn(d))), pk, set_get(pk, I.rn(d)))

def parked_setpk(+m: I.Mach, +d: Word(5n), +v: Word(32n), +w: Word(32n), +ex: {I.rexists(m, d) == True{} : Bool}) -> {I.parked(I.setpk(m, d, v), d, w) == I.weq(32n, v, w) : Bool}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Equal.cong(Word(32n), Bool, x => I.weq(32n, x, w), I.get(I.set(pk, I.rn(d), v), I.rn(d)), v, get_set(pk, I.rn(d), v, and_true_r(I.lt(I.rn(d), I.len(regs)), I.lt(I.rn(d), I.len(pk)), ex)))

def unparked_setpk(+m: I.Mach, +d: Word(5n), +v: Word(32n), +ex: {I.rexists(m, d) == True{} : Bool}) -> {I.unparked(I.setpk(m, d, v), d) == Bool.not(I.nonzero(32n, v)) : Bool}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      Equal.cong(Word(32n), Bool, x => Bool.not(I.nonzero(32n, x)), I.get(I.set(pk, I.rn(d), v), I.rn(d)), v, get_set(pk, I.rn(d), v, and_true_r(I.lt(I.rn(d), I.len(regs)), I.lt(I.rn(d), I.len(pk)), ex)))

def unp_zero(+m: I.Mach, +d: Word(5n), +u: {I.unparked(m, d) == True{} : Bool}) -> {I.get(pkof(m), I.rn(d)) == Word.zero(32n) : Word(32n)}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      nz_false(32n, I.get(pk, I.rn(d)), not_true(I.nonzero(32n, I.get(pk, I.rn(d))), u))

def pk_is(+m: I.Mach, +d: Word(5n), +v: Word(32n), +p: {I.parked(m, d, v) == True{} : Bool}) -> {I.get(pkof(m), I.rn(d)) == v : Word(32n)}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      weq_sound(32n, I.get(pk, I.rn(d)), v, p)

# set the flag of d to v, then back to its old value w
def pk_back(+m: I.Mach, +d: Word(5n), +v: Word(32n), +w: Word(32n), +e: {I.get(pkof(m), I.rn(d)) == w : Word(32n)}) -> {I.setpk(I.setpk(m, d, v), d, w) == m : I.Mach}:
  %Equal.sym(I.Mach, I.setpk(I.setpk(m, d, v), d, w), I.setpk(m, d, w), setpk_setpk(m, d, v, w)) : {_ == m : I.Mach}
  %e : {I.setpk(m, d, _) == m : I.Mach}
  setpk_get(m, d)


def bp_wk(+m: I.Mach, +d: Word(5n), +i: I.Instr, +nb: {I.bwakes(i) == False{} : Bool}, +ops: {I.operands(i) == I.RCons{d, I.RNil{}} : I.Regs}, +ex: {I.rexists(m, d) == True{} : Bool}) ->
  {I.bpark_ok(I.setpk(m, d, Word.zero(32n)), i) == True{} : Bool}:
  %Equal.sym(Bool, I.bwakes(i), False{}, nb) : {Bool.or(_, I.none_parked(I.setpk(m, d, Word.zero(32n)), I.operands(i))) == True{} : Bool}
  %Equal.sym(I.Regs, I.operands(i), I.RCons{d, I.RNil{}}, ops) : {Bool.or(False{}, I.none_parked(I.setpk(m, d, Word.zero(32n)), _)) == True{} : Bool}
  %Equal.sym(Bool, I.unparked(I.setpk(m, d, Word.zero(32n)), d), Bool.not(I.nonzero(32n, Word.zero(32n))), unparked_setpk(m, d, Word.zero(32n), ex)) : {Bool.or(False{}, Bool.and(_, True{})) == True{} : Bool}
  {==}

def park_back(+m: I.Mach, +d: Word(5n), +hb: {I.isz(I.brof(m)) == True{} : Bool}, +nz: {I.zero_reg(d) == False{} : Bool}, +ex: {I.rexists(m, d) == True{} : Bool}, +unp: {I.unparked(m, d) == True{} : Bool}) ->
  {I.bwd(I.IPark{d}, I.setpk(m, d, I.lit(1))) == I.Run{m} : I.Res}:
  %Equal.sym(Word(32n), I.brof(I.setpk(m, d, I.lit(1))), I.brof(m), brof_setpk(m, d, I.lit(1))) : {I.chk(I.isz(_), I.TCome{}, I.setpk(m, d, I.lit(1)), I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, I.setpk(m, d, I.lit(1)), I.chk(I.parked(I.setpk(m, d, I.lit(1)), d, I.lit(1)), I.TPark{}, I.setpk(m, d, I.lit(1)), I.Run{I.setpk(I.setpk(m, d, I.lit(1)), d, Word.zero(32n))}))) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.isz(I.brof(m)), True{}, hb) : {I.chk(_, I.TCome{}, I.setpk(m, d, I.lit(1)), I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, I.setpk(m, d, I.lit(1)), I.chk(I.parked(I.setpk(m, d, I.lit(1)), d, I.lit(1)), I.TPark{}, I.setpk(m, d, I.lit(1)), I.Run{I.setpk(I.setpk(m, d, I.lit(1)), d, Word.zero(32n))}))) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.zero_reg(d), False{}, nz) : {I.chk(Bool.not(_), I.TZero{}, I.setpk(m, d, I.lit(1)), I.chk(I.parked(I.setpk(m, d, I.lit(1)), d, I.lit(1)), I.TPark{}, I.setpk(m, d, I.lit(1)), I.Run{I.setpk(I.setpk(m, d, I.lit(1)), d, Word.zero(32n))})) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.parked(I.setpk(m, d, I.lit(1)), d, I.lit(1)), I.weq(32n, I.lit(1), I.lit(1)), parked_setpk(m, d, I.lit(1), I.lit(1), ex)) : {I.chk(_, I.TPark{}, I.setpk(m, d, I.lit(1)), I.Run{I.setpk(I.setpk(m, d, I.lit(1)), d, Word.zero(32n))}) == I.Run{m} : I.Res}
  Equal.cong(I.Mach, I.Res, x => I.Run{x}, I.setpk(I.setpk(m, d, I.lit(1)), d, Word.zero(32n)), m, pk_back(m, d, I.lit(1), Word.zero(32n), unp_zero(m, d, unp)))

def wake_back(+m: I.Mach, +d: Word(5n), +hb: {I.isz(I.brof(m)) == True{} : Bool}, +nz: {I.zero_reg(d) == False{} : Bool}, +pp: {I.parked(m, d, I.lit(1)) == True{} : Bool}) ->
  {I.bwd(I.IWake{d}, I.setpk(m, d, Word.zero(32n))) == I.Run{m} : I.Res}:
  %Equal.sym(Word(32n), I.brof(I.setpk(m, d, Word.zero(32n))), I.brof(m), brof_setpk(m, d, Word.zero(32n))) : {I.chk(I.isz(_), I.TCome{}, I.setpk(m, d, Word.zero(32n)), I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, I.setpk(m, d, Word.zero(32n)), I.Run{I.setpk(I.setpk(m, d, Word.zero(32n)), d, I.lit(1))})) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.isz(I.brof(m)), True{}, hb) : {I.chk(_, I.TCome{}, I.setpk(m, d, Word.zero(32n)), I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, I.setpk(m, d, Word.zero(32n)), I.Run{I.setpk(I.setpk(m, d, Word.zero(32n)), d, I.lit(1))})) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.zero_reg(d), False{}, nz) : {I.chk(Bool.not(_), I.TZero{}, I.setpk(m, d, Word.zero(32n)), I.Run{I.setpk(I.setpk(m, d, Word.zero(32n)), d, I.lit(1))}) == I.Run{m} : I.Res}
  Equal.cong(I.Mach, I.Res, x => I.Run{x}, I.setpk(I.setpk(m, d, Word.zero(32n)), d, I.lit(1)), m, pk_back(m, d, Word.zero(32n), I.lit(1), pk_is(m, d, I.lit(1), pp)))

def parkz_back(+m: I.Mach, +d: Word(5n), +hb: {I.isz(I.brof(m)) == True{} : Bool}, +nz: {I.zero_reg(d) == False{} : Bool}, +hz: {I.isz(I.reg(m, d)) == True{} : Bool},
  +ex: {I.rexists(m, d) == True{} : Bool}, +unp: {I.unparked(m, d) == True{} : Bool}) ->
  {I.bwd(I.IParkz{d}, I.setpk(m, d, I.lit(2))) == I.Run{m} : I.Res}:
  %Equal.sym(Word(32n), I.brof(I.setpk(m, d, I.lit(2))), I.brof(m), brof_setpk(m, d, I.lit(2))) : {I.chk(I.isz(_), I.TCome{}, I.setpk(m, d, I.lit(2)), I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, I.setpk(m, d, I.lit(2)), I.chk(I.parked(I.setpk(m, d, I.lit(2)), d, I.lit(2)), I.TPark{}, I.setpk(m, d, I.lit(2)), I.chk(I.isz(I.reg(I.setpk(m, d, I.lit(2)), d)), I.TNull{}, I.setpk(m, d, I.lit(2)), I.Run{I.setpk(I.setpk(m, d, I.lit(2)), d, Word.zero(32n))})))) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.isz(I.brof(m)), True{}, hb) : {I.chk(_, I.TCome{}, I.setpk(m, d, I.lit(2)), I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, I.setpk(m, d, I.lit(2)), I.chk(I.parked(I.setpk(m, d, I.lit(2)), d, I.lit(2)), I.TPark{}, I.setpk(m, d, I.lit(2)), I.chk(I.isz(I.reg(I.setpk(m, d, I.lit(2)), d)), I.TNull{}, I.setpk(m, d, I.lit(2)), I.Run{I.setpk(I.setpk(m, d, I.lit(2)), d, Word.zero(32n))})))) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.zero_reg(d), False{}, nz) : {I.chk(Bool.not(_), I.TZero{}, I.setpk(m, d, I.lit(2)), I.chk(I.parked(I.setpk(m, d, I.lit(2)), d, I.lit(2)), I.TPark{}, I.setpk(m, d, I.lit(2)), I.chk(I.isz(I.reg(I.setpk(m, d, I.lit(2)), d)), I.TNull{}, I.setpk(m, d, I.lit(2)), I.Run{I.setpk(I.setpk(m, d, I.lit(2)), d, Word.zero(32n))}))) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.parked(I.setpk(m, d, I.lit(2)), d, I.lit(2)), I.weq(32n, I.lit(2), I.lit(2)), parked_setpk(m, d, I.lit(2), I.lit(2), ex)) : {I.chk(_, I.TPark{}, I.setpk(m, d, I.lit(2)), I.chk(I.isz(I.reg(I.setpk(m, d, I.lit(2)), d)), I.TNull{}, I.setpk(m, d, I.lit(2)), I.Run{I.setpk(I.setpk(m, d, I.lit(2)), d, Word.zero(32n))})) == I.Run{m} : I.Res}
  %Equal.sym(Word(32n), I.reg(I.setpk(m, d, I.lit(2)), d), I.reg(m, d), reg_setpk(m, d, I.lit(2), d)) : {I.chk(I.isz(_), I.TNull{}, I.setpk(m, d, I.lit(2)), I.Run{I.setpk(I.setpk(m, d, I.lit(2)), d, Word.zero(32n))}) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.isz(I.reg(m, d)), True{}, hz) : {I.chk(_, I.TNull{}, I.setpk(m, d, I.lit(2)), I.Run{I.setpk(I.setpk(m, d, I.lit(2)), d, Word.zero(32n))}) == I.Run{m} : I.Res}
  Equal.cong(I.Mach, I.Res, x => I.Run{x}, I.setpk(I.setpk(m, d, I.lit(2)), d, Word.zero(32n)), m, pk_back(m, d, I.lit(2), Word.zero(32n), unp_zero(m, d, unp)))

def wakez_back(+m: I.Mach, +d: Word(5n), +hb: {I.isz(I.brof(m)) == True{} : Bool}, +nz: {I.zero_reg(d) == False{} : Bool}, +pp: {I.parked(m, d, I.lit(2)) == True{} : Bool}, +hz: {I.isz(I.reg(m, d)) == True{} : Bool}) ->
  {I.bwd(I.IWakez{d}, I.setpk(m, d, Word.zero(32n))) == I.Run{m} : I.Res}:
  %Equal.sym(Word(32n), I.brof(I.setpk(m, d, Word.zero(32n))), I.brof(m), brof_setpk(m, d, Word.zero(32n))) : {I.chk(I.isz(_), I.TCome{}, I.setpk(m, d, Word.zero(32n)), I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, I.setpk(m, d, Word.zero(32n)), I.chk(I.isz(I.reg(I.setpk(m, d, Word.zero(32n)), d)), I.TNull{}, I.setpk(m, d, Word.zero(32n)), I.Run{I.setpk(I.setpk(m, d, Word.zero(32n)), d, I.lit(2))}))) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.isz(I.brof(m)), True{}, hb) : {I.chk(_, I.TCome{}, I.setpk(m, d, Word.zero(32n)), I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, I.setpk(m, d, Word.zero(32n)), I.chk(I.isz(I.reg(I.setpk(m, d, Word.zero(32n)), d)), I.TNull{}, I.setpk(m, d, Word.zero(32n)), I.Run{I.setpk(I.setpk(m, d, Word.zero(32n)), d, I.lit(2))}))) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.zero_reg(d), False{}, nz) : {I.chk(Bool.not(_), I.TZero{}, I.setpk(m, d, Word.zero(32n)), I.chk(I.isz(I.reg(I.setpk(m, d, Word.zero(32n)), d)), I.TNull{}, I.setpk(m, d, Word.zero(32n)), I.Run{I.setpk(I.setpk(m, d, Word.zero(32n)), d, I.lit(2))})) == I.Run{m} : I.Res}
  %Equal.sym(Word(32n), I.reg(I.setpk(m, d, Word.zero(32n)), d), I.reg(m, d), reg_setpk(m, d, Word.zero(32n), d)) : {I.chk(I.isz(_), I.TNull{}, I.setpk(m, d, Word.zero(32n)), I.Run{I.setpk(I.setpk(m, d, Word.zero(32n)), d, I.lit(2))}) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.isz(I.reg(m, d)), True{}, hz) : {I.chk(_, I.TNull{}, I.setpk(m, d, Word.zero(32n)), I.Run{I.setpk(I.setpk(m, d, Word.zero(32n)), d, I.lit(2))}) == I.Run{m} : I.Res}
  Equal.cong(I.Mach, I.Res, x => I.Run{x}, I.setpk(I.setpk(m, d, Word.zero(32n)), d, I.lit(2)), m, pk_back(m, d, Word.zero(32n), I.lit(2), pk_is(m, d, I.lit(2), pp)))

def fb_IPark(+m: I.Mach, +d: Word(5n), +ef: {I.fetch(m) == I.IPark{d} : I.Instr}, +e: {I.pc_ok(m, I.pcof(m)) == True{} : Bool},
  +e2: {I.all_exist(m, I.operands(I.IPark{d})) == True{} : Bool}, +e3: {I.park_ok(m, I.IPark{d}) == True{} : Bool}) ->
  {Laws.bres(I.advance(I.fwd(I.IPark{d}, m))) == Laws.restored(I.advance(I.fwd(I.IPark{d}, m)), m) : I.Res}:
  chk_fb(I.isz(I.brof(m)), I.TCome{}, m, I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, m, I.Run{I.setpk(m, d, I.lit(1))}),
    h1 => chk_fb(Bool.not(I.zero_reg(d)), I.TZero{}, m, I.Run{I.setpk(m, d, I.lit(1))},
      h2 => back_ok(I.IPark{d}, m, I.setpk(m, d, I.lit(1)), f0_setpk(m, d, I.lit(1)), ef, e, e2, {==}, park_back(m, d, h1, not_true(I.zero_reg(d), h2), and_true_l(I.rexists(m, d), True{}, e2), and_true_l(I.unparked(m, d), True{}, e3)))))

def fb_IWake(+m: I.Mach, +d: Word(5n), +ef: {I.fetch(m) == I.IWake{d} : I.Instr}, +e: {I.pc_ok(m, I.pcof(m)) == True{} : Bool},
  +e2: {I.all_exist(m, I.operands(I.IWake{d})) == True{} : Bool}, +e3: {I.park_ok(m, I.IWake{d}) == True{} : Bool}) ->
  {Laws.bres(I.advance(I.fwd(I.IWake{d}, m))) == Laws.restored(I.advance(I.fwd(I.IWake{d}, m)), m) : I.Res}:
  chk_fb(I.isz(I.brof(m)), I.TCome{}, m, I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, m, I.chk(I.parked(m, d, I.lit(1)), I.TPark{}, m, I.Run{I.setpk(m, d, Word.zero(32n))})),
    h1 => chk_fb(Bool.not(I.zero_reg(d)), I.TZero{}, m, I.chk(I.parked(m, d, I.lit(1)), I.TPark{}, m, I.Run{I.setpk(m, d, Word.zero(32n))}),
      h2 => chk_fb(I.parked(m, d, I.lit(1)), I.TPark{}, m, I.Run{I.setpk(m, d, Word.zero(32n))},
        h3 => back_ok(I.IWake{d}, m, I.setpk(m, d, Word.zero(32n)), f0_setpk(m, d, Word.zero(32n)), ef, e, e2, bp_wk(m, d, I.IWake{d}, {==}, {==}, and_true_l(I.rexists(m, d), True{}, e2)), wake_back(m, d, h1, not_true(I.zero_reg(d), h2), h3)))))

def fb_IParkz(+m: I.Mach, +d: Word(5n), +ef: {I.fetch(m) == I.IParkz{d} : I.Instr}, +e: {I.pc_ok(m, I.pcof(m)) == True{} : Bool},
  +e2: {I.all_exist(m, I.operands(I.IParkz{d})) == True{} : Bool}, +e3: {I.park_ok(m, I.IParkz{d}) == True{} : Bool}) ->
  {Laws.bres(I.advance(I.fwd(I.IParkz{d}, m))) == Laws.restored(I.advance(I.fwd(I.IParkz{d}, m)), m) : I.Res}:
  chk_fb(I.isz(I.brof(m)), I.TCome{}, m, I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, m, I.chk(I.isz(I.reg(m, d)), I.TNull{}, m, I.Run{I.setpk(m, d, I.lit(2))})),
    h1 => chk_fb(Bool.not(I.zero_reg(d)), I.TZero{}, m, I.chk(I.isz(I.reg(m, d)), I.TNull{}, m, I.Run{I.setpk(m, d, I.lit(2))}),
      h2 => chk_fb(I.isz(I.reg(m, d)), I.TNull{}, m, I.Run{I.setpk(m, d, I.lit(2))},
        h3 => back_ok(I.IParkz{d}, m, I.setpk(m, d, I.lit(2)), f0_setpk(m, d, I.lit(2)), ef, e, e2, {==}, parkz_back(m, d, h1, not_true(I.zero_reg(d), h2), h3, and_true_l(I.rexists(m, d), True{}, e2), and_true_l(I.unparked(m, d), True{}, e3))))))

def fb_IWakez(+m: I.Mach, +d: Word(5n), +ef: {I.fetch(m) == I.IWakez{d} : I.Instr}, +e: {I.pc_ok(m, I.pcof(m)) == True{} : Bool},
  +e2: {I.all_exist(m, I.operands(I.IWakez{d})) == True{} : Bool}, +e3: {I.park_ok(m, I.IWakez{d}) == True{} : Bool}) ->
  {Laws.bres(I.advance(I.fwd(I.IWakez{d}, m))) == Laws.restored(I.advance(I.fwd(I.IWakez{d}, m)), m) : I.Res}:
  chk_fb(I.isz(I.brof(m)), I.TCome{}, m, I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, m, I.chk(I.parked(m, d, I.lit(2)), I.TPark{}, m, I.chk(I.isz(I.reg(m, d)), I.TNull{}, m, I.Run{I.setpk(m, d, Word.zero(32n))}))),
    h1 => chk_fb(Bool.not(I.zero_reg(d)), I.TZero{}, m, I.chk(I.parked(m, d, I.lit(2)), I.TPark{}, m, I.chk(I.isz(I.reg(m, d)), I.TNull{}, m, I.Run{I.setpk(m, d, Word.zero(32n))})),
      h2 => chk_fb(I.parked(m, d, I.lit(2)), I.TPark{}, m, I.chk(I.isz(I.reg(m, d)), I.TNull{}, m, I.Run{I.setpk(m, d, Word.zero(32n))}),
        h3 => chk_fb(I.isz(I.reg(m, d)), I.TNull{}, m, I.Run{I.setpk(m, d, Word.zero(32n))},
          h4 => back_ok(I.IWakez{d}, m, I.setpk(m, d, Word.zero(32n)), f0_setpk(m, d, Word.zero(32n)), ef, e, e2, bp_wk(m, d, I.IWakez{d}, {==}, {==}, and_true_l(I.rexists(m, d), True{}, e2)), wakez_back(m, d, h1, not_true(I.zero_reg(d), h2), h3, h4))))))


# fwd_then_bwd
# ------------

def fb4(+m: I.Mach, +i: I.Instr, +ef: {I.fetch(m) == i : I.Instr}, +e: {I.pc_ok(m, I.pcof(m)) == True{} : Bool},
  +e2: {I.all_exist(m, I.operands(i)) == True{} : Bool}, +e3: {I.park_ok(m, i) == True{} : Bool}, +h: {Laws.horizon(i) == False{} : Bool}) ->
  {Laws.bres(I.advance(I.fwd(i, m))) == Laws.restored(I.advance(I.fwd(i, m)), m) : I.Res}:
  match i:
    case I.IHalt{}:
      {==}
    case I.IAdd{d, s}:
      plain_fb(I.IAdd{d, s}, m, I.guard(I.IAdd{d, s}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.IAdd{d, s}, m), pk_ap(I.IAdd{d, s}, m), {==}, hh => gi_IAdd(d, s, m, hh), hh => ui_IAdd(d, s, m, e2, hh))
    case I.ISub{d, s}:
      plain_fb(I.ISub{d, s}, m, I.guard(I.ISub{d, s}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.ISub{d, s}, m), pk_ap(I.ISub{d, s}, m), {==}, hh => gi_ISub(d, s, m, hh), hh => ui_ISub(d, s, m, e2, hh))
    case I.IXor{d, s}:
      plain_fb(I.IXor{d, s}, m, I.guard(I.IXor{d, s}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.IXor{d, s}, m), pk_ap(I.IXor{d, s}, m), {==}, hh => gi_IXor(d, s, m, hh), hh => ui_IXor(d, s, m, e2, hh))
    case I.INeg{d}:
      plain_fb(I.INeg{d}, m, I.guard(I.INeg{d}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.INeg{d}, m), pk_ap(I.INeg{d}, m), {==}, hh => gi_INeg(d, m, hh), hh => ui_INeg(d, m, e2, hh))
    case I.IAddi{d, imm}:
      plain_fb(I.IAddi{d, imm}, m, I.guard(I.IAddi{d, imm}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.IAddi{d, imm}, m), pk_ap(I.IAddi{d, imm}, m), {==}, hh => gi_IAddi(d, imm, m, hh), hh => ui_IAddi(d, imm, m, e2, hh))
    case I.IXori{d, imm}:
      plain_fb(I.IXori{d, imm}, m, I.guard(I.IXori{d, imm}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.IXori{d, imm}, m), pk_ap(I.IXori{d, imm}, m), {==}, hh => gi_IXori(d, imm, m, hh), hh => ui_IXori(d, imm, m, e2, hh))
    case I.IAndx{d, a, b}:
      plain_fb(I.IAndx{d, a, b}, m, I.guard(I.IAndx{d, a, b}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.IAndx{d, a, b}, m), pk_ap(I.IAndx{d, a, b}, m), {==}, hh => gi_IAndx(d, a, b, m, hh), hh => ui_IAndx(d, a, b, m, e2, hh))
    case I.IOrx{d, a, b}:
      plain_fb(I.IOrx{d, a, b}, m, I.guard(I.IOrx{d, a, b}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.IOrx{d, a, b}, m), pk_ap(I.IOrx{d, a, b}, m), {==}, hh => gi_IOrx(d, a, b, m, hh), hh => ui_IOrx(d, a, b, m, e2, hh))
    case I.IMac{d, a, b}:
      plain_fb(I.IMac{d, a, b}, m, I.guard(I.IMac{d, a, b}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.IMac{d, a, b}, m), pk_ap(I.IMac{d, a, b}, m), {==}, hh => gi_IMac(d, a, b, m, hh), hh => ui_IMac(d, a, b, m, e2, hh))
    case I.ISllx{d, a, sh}:
      plain_fb(I.ISllx{d, a, sh}, m, I.guard(I.ISllx{d, a, sh}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.ISllx{d, a, sh}, m), pk_ap(I.ISllx{d, a, sh}, m), {==}, hh => gi_ISllx(d, a, sh, m, hh), hh => ui_ISllx(d, a, sh, m, e2, hh))
    case I.ISrlx{d, a, sh}:
      plain_fb(I.ISrlx{d, a, sh}, m, I.guard(I.ISrlx{d, a, sh}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.ISrlx{d, a, sh}, m), pk_ap(I.ISrlx{d, a, sh}, m), {==}, hh => gi_ISrlx(d, a, sh, m, hh), hh => ui_ISrlx(d, a, sh, m, e2, hh))
    case I.ISwap{a, b}:
      plain_fb(I.ISwap{a, b}, m, I.guard(I.ISwap{a, b}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.ISwap{a, b}, m), pk_ap(I.ISwap{a, b}, m), {==}, hh => gi_ISwap(a, b, m, hh), hh => ui_ISwap(a, b, m, e2, hh))
    case I.ICswap{c, a, b}:
      plain_fb(I.ICswap{c, a, b}, m, I.guard(I.ICswap{c, a, b}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.ICswap{c, a, b}, m), pk_ap(I.ICswap{c, a, b}, m), {==}, hh => gi_ICswap(c, a, b, m, hh), hh => ui_ICswap(c, a, b, m, e2, hh))
    case I.IExch{d, a}:
      plain_fb(I.IExch{d, a}, m, I.guard(I.IExch{d, a}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.IExch{d, a}, m), pk_ap(I.IExch{d, a}, m), {==}, hh => gi_IExch(d, a, m, hh), hh => ui_IExch(d, a, m, e2, hh))
    case I.IMxor{d, a}:
      plain_fb(I.IMxor{d, a}, m, I.guard(I.IMxor{d, a}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.IMxor{d, a}, m), pk_ap(I.IMxor{d, a}, m), {==}, hh => gi_IMxor(d, a, m, hh), hh => ui_IMxor(d, a, m, e2, hh))
    case I.IBnz{s, off}:
      fb_IBnz(m, s, off, I.nonzero(32n, I.reg(m, s)), {==}, ef, e, e2, e3)
    case I.ICbnz{s, off}:
      fb_ICbnz(m, s, off, I.nonzero(32n, I.reg(m, s)), {==}, ef, e, e2, e3)
    case I.IBgtz{s, off}:
      fb_IBgtz(m, s, off, I.gtz(I.reg(m, s)), {==}, ef, e, e2, e3)
    case I.ICbgtz{s, off}:
      fb_ICbgtz(m, s, off, I.gtz(I.reg(m, s)), {==}, ef, e, e2, e3)
    case I.IBra{off}:
      fb_IBra(m, off, ef, e, e2, e3)
    case I.ICbra{off}:
      fb_ICbra(m, off, ef, e, e2, e3)
    case I.ISwapbr{d}:
      fb_swapbr(m, d, ef, e, e2, e3)
    case I.IPark{d}:
      fb_IPark(m, d, ef, e, e2, e3)
    case I.IWake{d}:
      fb_IWake(m, d, ef, e, e2, e3)
    case I.IParkz{d}:
      fb_IParkz(m, d, ef, e, e2, e3)
    case I.IWakez{d}:
      fb_IWakez(m, d, ef, e, e2, e3)
    case I.IBurn{d}:
      %h : BD(_, Unit, {Laws.bres(I.advance(I.fwd(I.IBurn{d}, m))) == Laws.restored(I.advance(I.fwd(I.IBurn{d}, m)), m) : I.Res})
      Unit{}
    case I.IIn{d}:
      %h : BD(_, Unit, {Laws.bres(I.advance(I.fwd(I.IIn{d}, m))) == Laws.restored(I.advance(I.fwd(I.IIn{d}, m)), m) : I.Res})
      Unit{}
    case I.IOut{s}:
      %h : BD(_, Unit, {Laws.bres(I.advance(I.fwd(I.IOut{s}, m))) == Laws.restored(I.advance(I.fwd(I.IOut{s}, m)), m) : I.Res})
      Unit{}
    case I.IRotl{d, sh}:
      plain_fb(I.IRotl{d, sh}, m, I.guard(I.IRotl{d, sh}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.IRotl{d, sh}, m), pk_ap(I.IRotl{d, sh}, m), {==}, hh => gi_IRotl(d, sh, m, hh), hh => ui_IRotl(d, sh, m, e2, hh))
    case I.IRotr{d, sh}:
      plain_fb(I.IRotr{d, sh}, m, I.guard(I.IRotr{d, sh}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.IRotr{d, sh}, m), pk_ap(I.IRotr{d, sh}, m), {==}, hh => gi_IRotr(d, sh, m, hh), hh => ui_IRotr(d, sh, m, e2, hh))
    case I.ISltux{d, a, b}:
      plain_fb(I.ISltux{d, a, b}, m, I.guard(I.ISltux{d, a, b}, m), {==}, ef, e, e2, e3, {==}, {==}, f0_ap(I.ISltux{d, a, b}, m), pk_ap(I.ISltux{d, a, b}, m), {==}, hh => gi_ISltux(d, a, b, m, hh), hh => ui_ISltux(d, a, b, m, e2, hh))
    case I.IIllegal{}:
      {==}

def fb3(+m: I.Mach, b: Bool, +eb: {I.park_ok(m, I.fetch(m)) == b : Bool}, +e: {I.pc_ok(m, I.pcof(m)) == True{} : Bool},
  +e2: {I.all_exist(m, I.operands(I.fetch(m))) == True{} : Bool}, +h: {Laws.horizon(I.fetch(m)) == False{} : Bool}) ->
  {Laws.bres(I.chk(b, I.TPark{}, m, I.advance(I.fwd(I.fetch(m), m)))) == Laws.restored(I.chk(b, I.TPark{}, m, I.advance(I.fwd(I.fetch(m), m))), m) : I.Res}:
  match b:
    case False{}:
      {==}
    case True{}:
      fb4(m, I.fetch(m), {==}, e, e2, eb, h)

def fb2(+m: I.Mach, b: Bool, +eb: {I.all_exist(m, I.operands(I.fetch(m))) == b : Bool}, +e: {I.pc_ok(m, I.pcof(m)) == True{} : Bool},
  +h: {Laws.horizon(I.fetch(m)) == False{} : Bool}) ->
  {Laws.bres(I.chk(b, I.TReg{}, m, I.chk(I.park_ok(m, I.fetch(m)), I.TPark{}, m, I.advance(I.fwd(I.fetch(m), m))))) == Laws.restored(I.chk(b, I.TReg{}, m, I.chk(I.park_ok(m, I.fetch(m)), I.TPark{}, m, I.advance(I.fwd(I.fetch(m), m)))), m) : I.Res}:
  match b:
    case False{}:
      {==}
    case True{}:
      fb3(m, I.park_ok(m, I.fetch(m)), {==}, e, eb, h)

def fb1(+m: I.Mach, b: Bool, +eb: {I.pc_ok(m, I.pcof(m)) == b : Bool}, +h: {Laws.horizon(I.fetch(m)) == False{} : Bool}) ->
  {Laws.bres(I.chk(b, I.TPc{}, m, I.opchk(m, I.fetch(m), I.advance(I.fwd(I.fetch(m), m))))) == Laws.restored(I.chk(b, I.TPc{}, m, I.opchk(m, I.fetch(m), I.advance(I.fwd(I.fetch(m), m)))), m) : I.Res}:
  match b:
    case False{}:
      {==}
    case True{}:
      fb2(m, I.all_exist(m, I.operands(I.fetch(m))), {==}, eb, h)

def Laws.fwd_then_bwd(m, h):
  fb1(m, I.pc_ok(m, I.pcof(m)), {==}, h)

# bwd_then_fwd
# ------------

# a backward PC retreat is undone by the forward advance
def adv_back(+m: I.Mach) ->
  {I.setpc(I.setpc(m, Word.sub(32n, I.pcof(m), I.delta(I.brof(m)))), Word.add(32n, I.pcof(I.setpc(m, Word.sub(32n, I.pcof(m), I.delta(I.brof(m))))), I.delta(I.brof(I.setpc(m, Word.sub(32n, I.pcof(m), I.delta(I.brof(m)))))))) == m : I.Mach}:
  match m:
    case I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out}:
      %Equal.sym(Word(32n), Word.add(32n, Word.sub(32n, pc, I.delta(br)), I.delta(br)), pc, sub_add_go(32n, pc, I.delta(br), True{})) :
        {I.Mach{_, br, dir, regs, pk, mem, prog, inp, out} == I.Mach{pc, br, dir, regs, pk, mem, prog, inp, out} : I.Mach}
      {==}

def chk_bf(b: Bool, +why: I.Why, +m1: I.Mach, +r: I.Res, +m: I.Mach, k: @h:{b == True{} : Bool} -> {Laws.fres(r) == Laws.restored(r, m) : I.Res}) ->
  {Laws.fres(I.chk(b, why, m1, r)) == Laws.restored(I.chk(b, why, m1, r), m) : I.Res}:
  match b:
    case True{}:
      k({==})
    case False{}:
      {==}

# the forward half of bwd_then_fwd, once the backward effect gave m2
def fwd_ok(+i: I.Instr, +m: I.Mach, +m1: I.Mach, +m2: I.Mach, +fr: {f0(m2) == f0(m1) : F0}, +ef: {I.fetch(m1) == i : I.Instr}, +e: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool},
  +e2: {I.all_exist(m1, I.operands(i)) == True{} : Bool}, +pk: {I.park_ok(m2, i) == True{} : Bool}, +fw: {I.fwd(i, m2) == I.Run{m1} : I.Res},
  +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.Run{m2}) == I.Run{m} : I.Res}:
  %Equal.sym(Bool, I.pc_ok(m2, I.pcof(m2)), True{}, Equal.trans(Bool, I.pc_ok(m2, I.pcof(m2)), I.pc_ok(m1, I.pcof(m1)), True{}, xfer_pcok(m2, m1, fr), e)) :
    {I.chk(_, I.TPc{}, m2, I.opchk(m2, I.fetch(m2), I.advance(I.fwd(I.fetch(m2), m2)))) == I.Run{m} : I.Res}
  %Equal.sym(I.Instr, I.fetch(m2), i, Equal.trans(I.Instr, I.fetch(m2), I.fetch(m1), i, xfer_fetch(m2, m1, fr), ef)) :
    {I.chk(True{}, I.TPc{}, m2, I.opchk(m2, _, I.advance(I.fwd(_, m2)))) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.all_exist(m2, I.operands(i)), True{}, Equal.trans(Bool, I.all_exist(m2, I.operands(i)), I.all_exist(m1, I.operands(i)), True{}, xfer_all(m2, m1, I.operands(i), fr), e2)) :
    {I.chk(_, I.TReg{}, m2, I.chk(I.park_ok(m2, i), I.TPark{}, m2, I.advance(I.fwd(i, m2)))) == I.Run{m} : I.Res}
  %Equal.sym(Bool, I.park_ok(m2, i), True{}, pk) : {I.chk(True{}, I.TReg{}, m2, I.chk(_, I.TPark{}, m2, I.advance(I.fwd(i, m2)))) == I.Run{m} : I.Res}
  %Equal.sym(I.Res, I.fwd(i, m2), I.Run{m1}, fw) : {I.advance(_) == I.Run{m} : I.Res}
  Equal.cong(I.Mach, I.Res, x => I.Run{x}, I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))), m, em)

def park_same(+m2: I.Mach, +m1: I.Mach, +i: I.Instr, +frp: {pkof(m2) == pkof(m1) : I.WList}, +nw: {I.wakes(i) == False{} : Bool}, +nb: {I.bwakes(i) == False{} : Bool},
  +e3: {I.bpark_ok(m1, i) == True{} : Bool}) -> {I.park_ok(m2, i) == True{} : Bool}:
  %Equal.sym(Bool, I.wakes(i), False{}, nw) : {Bool.or(_, I.none_parked(m2, I.operands(i))) == True{} : Bool}
  %Equal.sym(Bool, I.none_parked(m2, I.operands(i)), I.none_parked(m1, I.operands(i)), xfer_np(m2, m1, I.operands(i), frp)) : {Bool.or(False{}, _) == True{} : Bool}
  %nb : {Bool.or(_, I.none_parked(m1, I.operands(i))) == True{} : Bool}
  e3

def plain_ok(+i: I.Instr, +x: I.Mach, +m1: I.Mach, +g: {I.guard(i, x) == I.Ok{} : I.Chk}, +u: {I.apply(i, x) == m1 : I.Mach}) -> {I.plain(i, x) == I.Run{m1} : I.Res}:
  %Equal.sym(I.Chk, I.guard(i, x), I.Ok{}, g) : {I.gate(_, x, I.Run{I.apply(i, x)}) == I.Run{m1} : I.Res}
  %Equal.sym(I.Mach, I.apply(i, x), m1, u) : {I.Run{_} == I.Run{m1} : I.Res}
  {==}

def plain_bf(+i: I.Instr, +m: I.Mach, +m1: I.Mach, g: I.Chk, +eg: {I.guard(i, m1) == g : I.Chk}, +ef: {I.fetch(m1) == i : I.Instr}, +e: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool},
  +e2: {I.all_exist(m1, I.operands(i)) == True{} : Bool}, +e3: {I.bpark_ok(m1, i) == True{} : Bool}, +nw: {I.wakes(i) == False{} : Bool}, +nb: {I.bwakes(i) == False{} : Bool},
  +fr0: {f0(I.unapply(i, m1)) == f0(m1) : F0}, +frp: {pkof(I.unapply(i, m1)) == pkof(m1) : I.WList},
  +fw: {I.fwd(i, I.unapply(i, m1)) == I.plain(i, I.unapply(i, m1)) : I.Res},
  gi: @h:{I.guard(i, m1) == I.Ok{} : I.Chk} -> {I.guard(i, I.unapply(i, m1)) == I.Ok{} : I.Chk},
  ui: @h:{I.guard(i, m1) == I.Ok{} : I.Chk} -> {I.apply(i, I.unapply(i, m1)) == m1 : I.Mach},
  +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.gate(g, m1, I.Run{I.unapply(i, m1)})) == Laws.restored(I.gate(g, m1, I.Run{I.unapply(i, m1)}), m) : I.Res}:
  match g:
    case I.Bad{w}:
      {==}
    case I.Ok{}:
      fwd_ok(i, m, m1, I.unapply(i, m1), fr0, ef, e, e2, park_same(I.unapply(i, m1), m1, i, frp, nw, nb, e3),
        Equal.trans(I.Res, I.fwd(i, I.unapply(i, m1)), I.plain(i, I.unapply(i, m1)), I.Run{m1}, fw, plain_ok(i, I.unapply(i, m1), m1, gi(eg), ui(eg))), em)

def pok_wk(+m: I.Mach, +d: Word(5n), +i: I.Instr, +nw: {I.wakes(i) == False{} : Bool}, +ops: {I.operands(i) == I.RCons{d, I.RNil{}} : I.Regs}, +ex: {I.rexists(m, d) == True{} : Bool}) ->
  {I.park_ok(I.setpk(m, d, Word.zero(32n)), i) == True{} : Bool}:
  %Equal.sym(Bool, I.wakes(i), False{}, nw) : {Bool.or(_, I.none_parked(I.setpk(m, d, Word.zero(32n)), I.operands(i))) == True{} : Bool}
  %Equal.sym(I.Regs, I.operands(i), I.RCons{d, I.RNil{}}, ops) : {Bool.or(False{}, I.none_parked(I.setpk(m, d, Word.zero(32n)), _)) == True{} : Bool}
  %Equal.sym(Bool, I.unparked(I.setpk(m, d, Word.zero(32n)), d), Bool.not(I.nonzero(32n, Word.zero(32n))), unparked_setpk(m, d, Word.zero(32n), ex)) : {Bool.or(False{}, Bool.and(_, True{})) == True{} : Bool}
  {==}

def f0_unap(+i: I.Instr, +m: I.Mach) -> {f0(I.unapply(i, m)) == f0(m) : F0}:
  match i:
    case I.IHalt{}:
      {==}
    case I.IAdd{d, s}:
      f0_setreg(m, d, Word.sub(32n, I.reg(m, d), I.reg(m, s)))
    case I.ISub{d, s}:
      f0_setreg(m, d, Word.add(32n, I.reg(m, d), I.reg(m, s)))
    case I.IXor{d, s}:
      f0_ap(I.IXor{d, s}, m)
    case I.INeg{d}:
      f0_ap(I.INeg{d}, m)
    case I.IAddi{d, imm}:
      f0_setreg(m, d, Word.sub(32n, I.reg(m, d), I.sext16(imm)))
    case I.IXori{d, imm}:
      f0_ap(I.IXori{d, imm}, m)
    case I.IAndx{d, a, b}:
      f0_ap(I.IAndx{d, a, b}, m)
    case I.IOrx{d, a, b}:
      f0_ap(I.IOrx{d, a, b}, m)
    case I.IMac{d, a, b}:
      f0_setreg(m, d, Word.sub(32n, I.reg(m, d), Word.mul(32n, I.reg(m, a), I.reg(m, b))))
    case I.ISllx{d, a, sh}:
      f0_ap(I.ISllx{d, a, sh}, m)
    case I.ISrlx{d, a, sh}:
      f0_ap(I.ISrlx{d, a, sh}, m)
    case I.ISwap{a, b}:
      f0_ap(I.ISwap{a, b}, m)
    case I.ICswap{c, a, b}:
      f0_ap(I.ICswap{c, a, b}, m)
    case I.IExch{d, a}:
      f0_ap(I.IExch{d, a}, m)
    case I.IMxor{d, a}:
      f0_ap(I.IMxor{d, a}, m)
    case I.IBnz{s, off}:
      {==}
    case I.ICbnz{s, off}:
      {==}
    case I.IBgtz{s, off}:
      {==}
    case I.ICbgtz{s, off}:
      {==}
    case I.IBra{off}:
      {==}
    case I.ICbra{off}:
      {==}
    case I.ISwapbr{d}:
      {==}
    case I.IPark{d}:
      {==}
    case I.IWake{d}:
      {==}
    case I.IParkz{d}:
      {==}
    case I.IWakez{d}:
      {==}
    case I.IBurn{d}:
      {==}
    case I.IIn{d}:
      {==}
    case I.IOut{s}:
      {==}
    case I.IRotl{d, sh}:
      f0_ap(I.IRotr{d, sh}, m)
    case I.IRotr{d, sh}:
      f0_ap(I.IRotl{d, sh}, m)
    case I.ISltux{d, a, b}:
      f0_ap(I.ISltux{d, a, b}, m)
    case I.IIllegal{}:
      {==}

def pk_unap(+i: I.Instr, +m: I.Mach) -> {pkof(I.unapply(i, m)) == pkof(m) : I.WList}:
  match i:
    case I.IHalt{}:
      {==}
    case I.IAdd{d, s}:
      pk_setreg(m, d, Word.sub(32n, I.reg(m, d), I.reg(m, s)))
    case I.ISub{d, s}:
      pk_setreg(m, d, Word.add(32n, I.reg(m, d), I.reg(m, s)))
    case I.IXor{d, s}:
      pk_ap(I.IXor{d, s}, m)
    case I.INeg{d}:
      pk_ap(I.INeg{d}, m)
    case I.IAddi{d, imm}:
      pk_setreg(m, d, Word.sub(32n, I.reg(m, d), I.sext16(imm)))
    case I.IXori{d, imm}:
      pk_ap(I.IXori{d, imm}, m)
    case I.IAndx{d, a, b}:
      pk_ap(I.IAndx{d, a, b}, m)
    case I.IOrx{d, a, b}:
      pk_ap(I.IOrx{d, a, b}, m)
    case I.IMac{d, a, b}:
      pk_setreg(m, d, Word.sub(32n, I.reg(m, d), Word.mul(32n, I.reg(m, a), I.reg(m, b))))
    case I.ISllx{d, a, sh}:
      pk_ap(I.ISllx{d, a, sh}, m)
    case I.ISrlx{d, a, sh}:
      pk_ap(I.ISrlx{d, a, sh}, m)
    case I.ISwap{a, b}:
      pk_ap(I.ISwap{a, b}, m)
    case I.ICswap{c, a, b}:
      pk_ap(I.ICswap{c, a, b}, m)
    case I.IExch{d, a}:
      pk_ap(I.IExch{d, a}, m)
    case I.IMxor{d, a}:
      pk_ap(I.IMxor{d, a}, m)
    case I.IBnz{s, off}:
      {==}
    case I.ICbnz{s, off}:
      {==}
    case I.IBgtz{s, off}:
      {==}
    case I.ICbgtz{s, off}:
      {==}
    case I.IBra{off}:
      {==}
    case I.ICbra{off}:
      {==}
    case I.ISwapbr{d}:
      {==}
    case I.IPark{d}:
      {==}
    case I.IWake{d}:
      {==}
    case I.IParkz{d}:
      {==}
    case I.IWakez{d}:
      {==}
    case I.IBurn{d}:
      {==}
    case I.IIn{d}:
      {==}
    case I.IOut{s}:
      {==}
    case I.IRotl{d, sh}:
      pk_ap(I.IRotr{d, sh}, m)
    case I.IRotr{d, sh}:
      pk_ap(I.IRotl{d, sh}, m)
    case I.ISltux{d, a, b}:
      pk_ap(I.ISltux{d, a, b}, m)
    case I.IIllegal{}:
      {==}

def br_unap(+i: I.Instr, +m: I.Mach) -> {I.brof(I.unapply(i, m)) == I.brof(m) : Word(32n)}:
  match i:
    case I.IHalt{}:
      {==}
    case I.IAdd{d, s}:
      brof_setreg(m, d, Word.sub(32n, I.reg(m, d), I.reg(m, s)))
    case I.ISub{d, s}:
      brof_setreg(m, d, Word.add(32n, I.reg(m, d), I.reg(m, s)))
    case I.IXor{d, s}:
      br_ap(I.IXor{d, s}, m)
    case I.INeg{d}:
      br_ap(I.INeg{d}, m)
    case I.IAddi{d, imm}:
      brof_setreg(m, d, Word.sub(32n, I.reg(m, d), I.sext16(imm)))
    case I.IXori{d, imm}:
      br_ap(I.IXori{d, imm}, m)
    case I.IAndx{d, a, b}:
      br_ap(I.IAndx{d, a, b}, m)
    case I.IOrx{d, a, b}:
      br_ap(I.IOrx{d, a, b}, m)
    case I.IMac{d, a, b}:
      brof_setreg(m, d, Word.sub(32n, I.reg(m, d), Word.mul(32n, I.reg(m, a), I.reg(m, b))))
    case I.ISllx{d, a, sh}:
      br_ap(I.ISllx{d, a, sh}, m)
    case I.ISrlx{d, a, sh}:
      br_ap(I.ISrlx{d, a, sh}, m)
    case I.ISwap{a, b}:
      br_ap(I.ISwap{a, b}, m)
    case I.ICswap{c, a, b}:
      br_ap(I.ICswap{c, a, b}, m)
    case I.IExch{d, a}:
      br_ap(I.IExch{d, a}, m)
    case I.IMxor{d, a}:
      br_ap(I.IMxor{d, a}, m)
    case I.IBnz{s, off}:
      {==}
    case I.ICbnz{s, off}:
      {==}
    case I.IBgtz{s, off}:
      {==}
    case I.ICbgtz{s, off}:
      {==}
    case I.IBra{off}:
      {==}
    case I.ICbra{off}:
      {==}
    case I.ISwapbr{d}:
      {==}
    case I.IPark{d}:
      {==}
    case I.IWake{d}:
      {==}
    case I.IParkz{d}:
      {==}
    case I.IWakez{d}:
      {==}
    case I.IBurn{d}:
      {==}
    case I.IIn{d}:
      {==}
    case I.IOut{s}:
      {==}
    case I.IRotl{d, sh}:
      br_ap(I.IRotr{d, sh}, m)
    case I.IRotr{d, sh}:
      br_ap(I.IRotl{d, sh}, m)
    case I.ISltux{d, a, b}:
      br_ap(I.ISltux{d, a, b}, m)
    case I.IIllegal{}:
      {==}

def gj_IAdd(+d: Word(5n), +s: Word(5n), +m: I.Mach, +h: {I.guard(I.IAdd{d, s}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.IAdd{d, s}, I.unapply(I.IAdd{d, s}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.IAdd{d, s}, I.unapply(I.IAdd{d, s}, m)), I.guard(I.IAdd{d, s}, m), I.Ok{}, g1_xfer(I.unapply(I.IAdd{d, s}, m), m, d, I.rsame(d, s), I.Ok{}, br_unap(I.IAdd{d, s}, m)), h)

def uj_IAdd(+d: Word(5n), +s: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.IAdd{d, s})) == True{} : Bool}, +h: {I.guard(I.IAdd{d, s}, m) == I.Ok{} : I.Chk}) -> {I.apply(I.IAdd{d, s}, I.unapply(I.IAdd{d, s}, m)) == m : I.Mach}:
  undo_sub(m, d, I.reg(m, s), I.reg(I.subv(m, d, I.reg(m, s)), s), and_true_l(I.rexists(m, d), I.all_exist(m, I.RCons{s, I.RNil{}}), ex), g1_d(m, d, I.rsame(d, s), I.Ok{}, h), reg_setreg_other(m, d, s, Word.sub(32n, I.reg(m, d), I.reg(m, s)), g1_alias(m, d, I.rsame(d, s), I.Ok{}, h)))

def gj_ISub(+d: Word(5n), +s: Word(5n), +m: I.Mach, +h: {I.guard(I.ISub{d, s}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.ISub{d, s}, I.unapply(I.ISub{d, s}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.ISub{d, s}, I.unapply(I.ISub{d, s}, m)), I.guard(I.ISub{d, s}, m), I.Ok{}, g1_xfer(I.unapply(I.ISub{d, s}, m), m, d, I.rsame(d, s), I.Ok{}, br_unap(I.ISub{d, s}, m)), h)

def uj_ISub(+d: Word(5n), +s: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.ISub{d, s})) == True{} : Bool}, +h: {I.guard(I.ISub{d, s}, m) == I.Ok{} : I.Chk}) -> {I.apply(I.ISub{d, s}, I.unapply(I.ISub{d, s}, m)) == m : I.Mach}:
  undo_add(m, d, I.reg(m, s), I.reg(I.addv(m, d, I.reg(m, s)), s), and_true_l(I.rexists(m, d), I.all_exist(m, I.RCons{s, I.RNil{}}), ex), g1_d(m, d, I.rsame(d, s), I.Ok{}, h), reg_setreg_other(m, d, s, Word.add(32n, I.reg(m, d), I.reg(m, s)), g1_alias(m, d, I.rsame(d, s), I.Ok{}, h)))

def gj_IAddi(+d: Word(5n), +imm: Word(16n), +m: I.Mach, +h: {I.guard(I.IAddi{d, imm}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.IAddi{d, imm}, I.unapply(I.IAddi{d, imm}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.IAddi{d, imm}, I.unapply(I.IAddi{d, imm}, m)), I.guard(I.IAddi{d, imm}, m), I.Ok{}, g1_xfer(I.unapply(I.IAddi{d, imm}, m), m, d, False{}, I.Ok{}, br_unap(I.IAddi{d, imm}, m)), h)

def uj_IAddi(+d: Word(5n), +imm: Word(16n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.IAddi{d, imm})) == True{} : Bool}, +h: {I.guard(I.IAddi{d, imm}, m) == I.Ok{} : I.Chk}) -> {I.apply(I.IAddi{d, imm}, I.unapply(I.IAddi{d, imm}, m)) == m : I.Mach}:
  undo_sub(m, d, I.sext16(imm), I.sext16(imm), and_true_l(I.rexists(m, d), I.all_exist(m, I.RNil{}), ex), g1_d(m, d, False{}, I.Ok{}, h), {==})

def gj_IMac(+d: Word(5n), +a: Word(5n), +b: Word(5n), +m: I.Mach, +h: {I.guard(I.IMac{d, a, b}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.IMac{d, a, b}, I.unapply(I.IMac{d, a, b}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.IMac{d, a, b}, I.unapply(I.IMac{d, a, b}, m)), I.guard(I.IMac{d, a, b}, m), I.Ok{}, g1_xfer(I.unapply(I.IMac{d, a, b}, m), m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, br_unap(I.IMac{d, a, b}, m)), h)

def uj_IMac(+d: Word(5n), +a: Word(5n), +b: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.IMac{d, a, b})) == True{} : Bool}, +h: {I.guard(I.IMac{d, a, b}, m) == I.Ok{} : I.Chk}) -> {I.apply(I.IMac{d, a, b}, I.unapply(I.IMac{d, a, b}, m)) == m : I.Mach}:
  undo_sub(m, d, Word.mul(32n, I.reg(m, a), I.reg(m, b)), Word.mul(32n, I.reg(I.setreg(m, d, Word.sub(32n, I.reg(m, d), Word.mul(32n, I.reg(m, a), I.reg(m, b)))), a), I.reg(I.setreg(m, d, Word.sub(32n, I.reg(m, d), Word.mul(32n, I.reg(m, a), I.reg(m, b)))), b)), and_true_l(I.rexists(m, d), I.all_exist(m, I.RCons{a, I.RCons{b, I.RNil{}}}), ex), g1_d(m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, h), ev_bin_mul(m, d, Word.sub(32n, I.reg(m, d), Word.mul(32n, I.reg(m, a), I.reg(m, b))), a, b, or_false_l(I.rsame(d, a), I.rsame(d, b), g1_alias(m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, h)), or_false_r(I.rsame(d, a), I.rsame(d, b), g1_alias(m, d, Bool.or(I.rsame(d, a), I.rsame(d, b)), I.Ok{}, h))))

def gj_IRotl(+d: Word(5n), +sh: Word(5n), +m: I.Mach, +h: {I.guard(I.IRotl{d, sh}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.IRotl{d, sh}, I.unapply(I.IRotl{d, sh}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.IRotl{d, sh}, I.unapply(I.IRotl{d, sh}, m)), I.guard(I.IRotl{d, sh}, m), I.Ok{}, g1_xfer(I.unapply(I.IRotl{d, sh}, m), m, d, False{}, I.Ok{}, br_unap(I.IRotl{d, sh}, m)), h)

def uj_IRotl(+d: Word(5n), +sh: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.IRotl{d, sh})) == True{} : Bool}, +h: {I.guard(I.IRotl{d, sh}, m) == I.Ok{} : I.Chk}) -> {I.apply(I.IRotl{d, sh}, I.unapply(I.IRotl{d, sh}, m)) == m : I.Mach}:
  undo_lr(m, d, I.rn(sh), and_true_l(I.rexists(m, d), I.all_exist(m, I.RNil{}), ex), g1_d(m, d, False{}, I.Ok{}, h))

def gj_IRotr(+d: Word(5n), +sh: Word(5n), +m: I.Mach, +h: {I.guard(I.IRotr{d, sh}, m) == I.Ok{} : I.Chk}) -> {I.guard(I.IRotr{d, sh}, I.unapply(I.IRotr{d, sh}, m)) == I.Ok{} : I.Chk}:
  Equal.trans(I.Chk, I.guard(I.IRotr{d, sh}, I.unapply(I.IRotr{d, sh}, m)), I.guard(I.IRotr{d, sh}, m), I.Ok{}, g1_xfer(I.unapply(I.IRotr{d, sh}, m), m, d, False{}, I.Ok{}, br_unap(I.IRotr{d, sh}, m)), h)

def uj_IRotr(+d: Word(5n), +sh: Word(5n), +m: I.Mach, +ex: {I.all_exist(m, I.operands(I.IRotr{d, sh})) == True{} : Bool}, +h: {I.guard(I.IRotr{d, sh}, m) == I.Ok{} : I.Chk}) -> {I.apply(I.IRotr{d, sh}, I.unapply(I.IRotr{d, sh}, m)) == m : I.Mach}:
  undo_rl(m, d, I.rn(sh), and_true_l(I.rexists(m, d), I.all_exist(m, I.RNil{}), ex), g1_d(m, d, False{}, I.Ok{}, h))

def tr_IBnz(+m1: I.Mach, +s: Word(5n), +off: Word(16n), +ec: {I.nonzero(32n, I.reg(m1, s)) == True{} : Bool}, +h: {I.wsame(I.brof(m1), I.sext16(off)) == True{} : Bool}) ->
  {I.fwd(I.IBnz{s, off}, I.setbr(m1, Word.zero(32n))) == I.Run{m1} : I.Res}:
  %Equal.sym(Word(32n), I.reg(I.setbr(m1, Word.zero(32n)), s), I.reg(m1, s), reg_setbr(m1, Word.zero(32n), s)) : {I.br_from(I.nonzero(32n, _), I.sext16(off), I.setbr(m1, Word.zero(32n))) == I.Run{m1} : I.Res}
  %Equal.sym(Bool, I.nonzero(32n, I.reg(m1, s)), True{}, ec) : {I.br_from(_, I.sext16(off), I.setbr(m1, Word.zero(32n))) == I.Run{m1} : I.Res}
  bf_back(m1, I.sext16(off), h)

def fr_IBnz(+m1: I.Mach, +s: Word(5n), +off: Word(16n), +ec: {I.nonzero(32n, I.reg(m1, s)) == False{} : Bool}, +h2: {I.isz(I.brof(m1)) == True{} : Bool}) ->
  {I.fwd(I.IBnz{s, off}, m1) == I.Run{m1} : I.Res}:
  %Equal.sym(Bool, I.nonzero(32n, I.reg(m1, s)), False{}, ec) : {I.br_from(_, I.sext16(off), m1) == I.Run{m1} : I.Res}
  bz_ok(m1, h2)

def bf_IBnz(+m: I.Mach, +m1: I.Mach, +s: Word(5n), +off: Word(16n), c: Bool, +ec: {I.nonzero(32n, I.reg(m1, s)) == c : Bool}, +ef: {I.fetch(m1) == I.IBnz{s, off} : I.Instr}, +e: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool},
  +e2: {I.all_exist(m1, I.operands(I.IBnz{s, off})) == True{} : Bool}, +e3: {I.bpark_ok(m1, I.IBnz{s, off}) == True{} : Bool}, +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.come_from(c, I.sext16(off), m1)) == Laws.restored(I.come_from(c, I.sext16(off), m1), m) : I.Res}:
  match c:
    case True{}:
      chk_bf(I.wsame(I.brof(m1), I.sext16(off)), I.TCome{}, m1, I.Run{I.setbr(m1, Word.zero(32n))}, m,
        h => fwd_ok(I.IBnz{s, off}, m, m1, I.setbr(m1, Word.zero(32n)), f0_setbr(m1, Word.zero(32n)), ef, e, e2, park_same(I.setbr(m1, Word.zero(32n)), m1, I.IBnz{s, off}, pk_setbr(m1, Word.zero(32n)), {==}, {==}, e3), tr_IBnz(m1, s, off, ec, h), em))
    case False{}:
      chk_bf(I.isz(I.brof(m1)), I.TCome{}, m1, I.Run{m1}, m,
        h2 => fwd_ok(I.IBnz{s, off}, m, m1, m1, {==}, ef, e, e2, park_same(m1, m1, I.IBnz{s, off}, {==}, {==}, {==}, e3), fr_IBnz(m1, s, off, ec, h2), em))

def tr_ICbnz(+m1: I.Mach, +s: Word(5n), +off: Word(16n), +ec: {I.nonzero(32n, I.reg(m1, s)) == True{} : Bool}, +h2: {I.isz(I.brof(m1)) == True{} : Bool}) ->
  {I.fwd(I.ICbnz{s, off}, I.setbr(m1, I.sext16(off))) == I.Run{m1} : I.Res}:
  %Equal.sym(Word(32n), I.reg(I.setbr(m1, I.sext16(off)), s), I.reg(m1, s), reg_setbr(m1, I.sext16(off), s)) : {I.come_from(I.nonzero(32n, _), I.sext16(off), I.setbr(m1, I.sext16(off))) == I.Run{m1} : I.Res}
  %Equal.sym(Bool, I.nonzero(32n, I.reg(m1, s)), True{}, ec) : {I.come_from(_, I.sext16(off), I.setbr(m1, I.sext16(off))) == I.Run{m1} : I.Res}
  cf_back(m1, I.sext16(off), h2)

def fr_ICbnz(+m1: I.Mach, +s: Word(5n), +off: Word(16n), +ec: {I.nonzero(32n, I.reg(m1, s)) == False{} : Bool}, +h2: {I.isz(I.brof(m1)) == True{} : Bool}) ->
  {I.fwd(I.ICbnz{s, off}, m1) == I.Run{m1} : I.Res}:
  %Equal.sym(Bool, I.nonzero(32n, I.reg(m1, s)), False{}, ec) : {I.come_from(_, I.sext16(off), m1) == I.Run{m1} : I.Res}
  bz_ok(m1, h2)

def bf_ICbnz(+m: I.Mach, +m1: I.Mach, +s: Word(5n), +off: Word(16n), c: Bool, +ec: {I.nonzero(32n, I.reg(m1, s)) == c : Bool}, +ef: {I.fetch(m1) == I.ICbnz{s, off} : I.Instr}, +e: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool},
  +e2: {I.all_exist(m1, I.operands(I.ICbnz{s, off})) == True{} : Bool}, +e3: {I.bpark_ok(m1, I.ICbnz{s, off}) == True{} : Bool}, +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.br_from(c, I.sext16(off), m1)) == Laws.restored(I.br_from(c, I.sext16(off), m1), m) : I.Res}:
  match c:
    case True{}:
      chk_bf(I.isz(I.brof(m1)), I.TCome{}, m1, I.Run{I.setbr(m1, I.sext16(off))}, m,
        h2 => fwd_ok(I.ICbnz{s, off}, m, m1, I.setbr(m1, I.sext16(off)), f0_setbr(m1, I.sext16(off)), ef, e, e2, park_same(I.setbr(m1, I.sext16(off)), m1, I.ICbnz{s, off}, pk_setbr(m1, I.sext16(off)), {==}, {==}, e3), tr_ICbnz(m1, s, off, ec, h2), em))
    case False{}:
      chk_bf(I.isz(I.brof(m1)), I.TCome{}, m1, I.Run{m1}, m,
        h2 => fwd_ok(I.ICbnz{s, off}, m, m1, m1, {==}, ef, e, e2, park_same(m1, m1, I.ICbnz{s, off}, {==}, {==}, {==}, e3), fr_ICbnz(m1, s, off, ec, h2), em))

def tr_IBgtz(+m1: I.Mach, +s: Word(5n), +off: Word(16n), +ec: {I.gtz(I.reg(m1, s)) == True{} : Bool}, +h: {I.wsame(I.brof(m1), I.sext16(off)) == True{} : Bool}) ->
  {I.fwd(I.IBgtz{s, off}, I.setbr(m1, Word.zero(32n))) == I.Run{m1} : I.Res}:
  %Equal.sym(Word(32n), I.reg(I.setbr(m1, Word.zero(32n)), s), I.reg(m1, s), reg_setbr(m1, Word.zero(32n), s)) : {I.br_from(I.gtz(_), I.sext16(off), I.setbr(m1, Word.zero(32n))) == I.Run{m1} : I.Res}
  %Equal.sym(Bool, I.gtz(I.reg(m1, s)), True{}, ec) : {I.br_from(_, I.sext16(off), I.setbr(m1, Word.zero(32n))) == I.Run{m1} : I.Res}
  bf_back(m1, I.sext16(off), h)

def fr_IBgtz(+m1: I.Mach, +s: Word(5n), +off: Word(16n), +ec: {I.gtz(I.reg(m1, s)) == False{} : Bool}, +h2: {I.isz(I.brof(m1)) == True{} : Bool}) ->
  {I.fwd(I.IBgtz{s, off}, m1) == I.Run{m1} : I.Res}:
  %Equal.sym(Bool, I.gtz(I.reg(m1, s)), False{}, ec) : {I.br_from(_, I.sext16(off), m1) == I.Run{m1} : I.Res}
  bz_ok(m1, h2)

def bf_IBgtz(+m: I.Mach, +m1: I.Mach, +s: Word(5n), +off: Word(16n), c: Bool, +ec: {I.gtz(I.reg(m1, s)) == c : Bool}, +ef: {I.fetch(m1) == I.IBgtz{s, off} : I.Instr}, +e: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool},
  +e2: {I.all_exist(m1, I.operands(I.IBgtz{s, off})) == True{} : Bool}, +e3: {I.bpark_ok(m1, I.IBgtz{s, off}) == True{} : Bool}, +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.come_from(c, I.sext16(off), m1)) == Laws.restored(I.come_from(c, I.sext16(off), m1), m) : I.Res}:
  match c:
    case True{}:
      chk_bf(I.wsame(I.brof(m1), I.sext16(off)), I.TCome{}, m1, I.Run{I.setbr(m1, Word.zero(32n))}, m,
        h => fwd_ok(I.IBgtz{s, off}, m, m1, I.setbr(m1, Word.zero(32n)), f0_setbr(m1, Word.zero(32n)), ef, e, e2, park_same(I.setbr(m1, Word.zero(32n)), m1, I.IBgtz{s, off}, pk_setbr(m1, Word.zero(32n)), {==}, {==}, e3), tr_IBgtz(m1, s, off, ec, h), em))
    case False{}:
      chk_bf(I.isz(I.brof(m1)), I.TCome{}, m1, I.Run{m1}, m,
        h2 => fwd_ok(I.IBgtz{s, off}, m, m1, m1, {==}, ef, e, e2, park_same(m1, m1, I.IBgtz{s, off}, {==}, {==}, {==}, e3), fr_IBgtz(m1, s, off, ec, h2), em))

def tr_ICbgtz(+m1: I.Mach, +s: Word(5n), +off: Word(16n), +ec: {I.gtz(I.reg(m1, s)) == True{} : Bool}, +h2: {I.isz(I.brof(m1)) == True{} : Bool}) ->
  {I.fwd(I.ICbgtz{s, off}, I.setbr(m1, I.sext16(off))) == I.Run{m1} : I.Res}:
  %Equal.sym(Word(32n), I.reg(I.setbr(m1, I.sext16(off)), s), I.reg(m1, s), reg_setbr(m1, I.sext16(off), s)) : {I.come_from(I.gtz(_), I.sext16(off), I.setbr(m1, I.sext16(off))) == I.Run{m1} : I.Res}
  %Equal.sym(Bool, I.gtz(I.reg(m1, s)), True{}, ec) : {I.come_from(_, I.sext16(off), I.setbr(m1, I.sext16(off))) == I.Run{m1} : I.Res}
  cf_back(m1, I.sext16(off), h2)

def fr_ICbgtz(+m1: I.Mach, +s: Word(5n), +off: Word(16n), +ec: {I.gtz(I.reg(m1, s)) == False{} : Bool}, +h2: {I.isz(I.brof(m1)) == True{} : Bool}) ->
  {I.fwd(I.ICbgtz{s, off}, m1) == I.Run{m1} : I.Res}:
  %Equal.sym(Bool, I.gtz(I.reg(m1, s)), False{}, ec) : {I.come_from(_, I.sext16(off), m1) == I.Run{m1} : I.Res}
  bz_ok(m1, h2)

def bf_ICbgtz(+m: I.Mach, +m1: I.Mach, +s: Word(5n), +off: Word(16n), c: Bool, +ec: {I.gtz(I.reg(m1, s)) == c : Bool}, +ef: {I.fetch(m1) == I.ICbgtz{s, off} : I.Instr}, +e: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool},
  +e2: {I.all_exist(m1, I.operands(I.ICbgtz{s, off})) == True{} : Bool}, +e3: {I.bpark_ok(m1, I.ICbgtz{s, off}) == True{} : Bool}, +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.br_from(c, I.sext16(off), m1)) == Laws.restored(I.br_from(c, I.sext16(off), m1), m) : I.Res}:
  match c:
    case True{}:
      chk_bf(I.isz(I.brof(m1)), I.TCome{}, m1, I.Run{I.setbr(m1, I.sext16(off))}, m,
        h2 => fwd_ok(I.ICbgtz{s, off}, m, m1, I.setbr(m1, I.sext16(off)), f0_setbr(m1, I.sext16(off)), ef, e, e2, park_same(I.setbr(m1, I.sext16(off)), m1, I.ICbgtz{s, off}, pk_setbr(m1, I.sext16(off)), {==}, {==}, e3), tr_ICbgtz(m1, s, off, ec, h2), em))
    case False{}:
      chk_bf(I.isz(I.brof(m1)), I.TCome{}, m1, I.Run{m1}, m,
        h2 => fwd_ok(I.ICbgtz{s, off}, m, m1, m1, {==}, ef, e, e2, park_same(m1, m1, I.ICbgtz{s, off}, {==}, {==}, {==}, e3), fr_ICbgtz(m1, s, off, ec, h2), em))

def bf_IBra(+m: I.Mach, +m1: I.Mach, +off: Word(26n), +ef: {I.fetch(m1) == I.IBra{off} : I.Instr}, +e: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool},
  +e2: {I.all_exist(m1, I.operands(I.IBra{off})) == True{} : Bool}, +e3: {I.bpark_ok(m1, I.IBra{off}) == True{} : Bool}, +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.bwd(I.IBra{off}, m1)) == Laws.restored(I.bwd(I.IBra{off}, m1), m) : I.Res}:
  chk_bf(I.wsame(I.brof(m1), I.sext26(off)), I.TCome{}, m1, I.Run{I.setbr(m1, Word.zero(32n))}, m,
    h => fwd_ok(I.IBra{off}, m, m1, I.setbr(m1, Word.zero(32n)), f0_setbr(m1, Word.zero(32n)), ef, e, e2, park_same(I.setbr(m1, Word.zero(32n)), m1, I.IBra{off}, pk_setbr(m1, Word.zero(32n)), {==}, {==}, e3), bf_back(m1, I.sext26(off), h), em))

def bf_ICbra(+m: I.Mach, +m1: I.Mach, +off: Word(26n), +ef: {I.fetch(m1) == I.ICbra{off} : I.Instr}, +e: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool},
  +e2: {I.all_exist(m1, I.operands(I.ICbra{off})) == True{} : Bool}, +e3: {I.bpark_ok(m1, I.ICbra{off}) == True{} : Bool}, +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.bwd(I.ICbra{off}, m1)) == Laws.restored(I.bwd(I.ICbra{off}, m1), m) : I.Res}:
  chk_bf(I.isz(I.brof(m1)), I.TCome{}, m1, I.Run{I.setbr(m1, I.sext26(off))}, m,
    h2 => fwd_ok(I.ICbra{off}, m, m1, I.setbr(m1, I.sext26(off)), f0_setbr(m1, I.sext26(off)), ef, e, e2, park_same(I.setbr(m1, I.sext26(off)), m1, I.ICbra{off}, pk_setbr(m1, I.sext26(off)), {==}, {==}, e3), cf_back(m1, I.sext26(off), h2), em))

def bf_ISwapbr(+m: I.Mach, +m1: I.Mach, +d: Word(5n), +ef: {I.fetch(m1) == I.ISwapbr{d} : I.Instr}, +e: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool},
  +e2: {I.all_exist(m1, I.operands(I.ISwapbr{d})) == True{} : Bool}, +e3: {I.bpark_ok(m1, I.ISwapbr{d}) == True{} : Bool}, +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.bwd(I.ISwapbr{d}, m1)) == Laws.restored(I.bwd(I.ISwapbr{d}, m1), m) : I.Res}:
  chk_bf(Bool.not(I.zero_reg(d)), I.TZero{}, m1, I.Run{I.setbr(I.setreg(m1, d, I.brof(m1)), I.reg(m1, d))}, m,
    h => fwd_ok(I.ISwapbr{d}, m, m1, I.setbr(I.setreg(m1, d, I.brof(m1)), I.reg(m1, d)),
      Equal.trans(F0, f0(I.setbr(I.setreg(m1, d, I.brof(m1)), I.reg(m1, d))), f0(I.setreg(m1, d, I.brof(m1))), f0(m1), f0_setbr(I.setreg(m1, d, I.brof(m1)), I.reg(m1, d)), f0_setreg(m1, d, I.brof(m1))),
      ef, e, e2,
      park_same(I.setbr(I.setreg(m1, d, I.brof(m1)), I.reg(m1, d)), m1, I.ISwapbr{d}, Equal.trans(I.WList, pkof(I.setbr(I.setreg(m1, d, I.brof(m1)), I.reg(m1, d))), pkof(I.setreg(m1, d, I.brof(m1))), pkof(m1), pk_setbr(I.setreg(m1, d, I.brof(m1)), I.reg(m1, d)), pk_setreg(m1, d, I.brof(m1))), {==}, {==}, e3),
      swapbr_back(m1, d, and_true_l(I.rexists(m1, d), True{}, e2), not_true(I.zero_reg(d), h)), em))

def bf_IPark(+m: I.Mach, +m1: I.Mach, +d: Word(5n), +ef: {I.fetch(m1) == I.IPark{d} : I.Instr}, +e: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool},
  +e2: {I.all_exist(m1, I.operands(I.IPark{d})) == True{} : Bool}, +e3: {I.bpark_ok(m1, I.IPark{d}) == True{} : Bool}, +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.bwd(I.IPark{d}, m1)) == Laws.restored(I.bwd(I.IPark{d}, m1), m) : I.Res}:
  chk_bf(I.isz(I.brof(m1)), I.TCome{}, m1, I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, m1, I.chk(I.parked(m1, d, I.lit(1)), I.TPark{}, m1, I.Run{I.setpk(m1, d, Word.zero(32n))})), m,
    h1 => chk_bf(Bool.not(I.zero_reg(d)), I.TZero{}, m1, I.chk(I.parked(m1, d, I.lit(1)), I.TPark{}, m1, I.Run{I.setpk(m1, d, Word.zero(32n))}), m,
      h2 => chk_bf(I.parked(m1, d, I.lit(1)), I.TPark{}, m1, I.Run{I.setpk(m1, d, Word.zero(32n))}, m,
        h3 => fwd_ok(I.IPark{d}, m, m1, I.setpk(m1, d, Word.zero(32n)), f0_setpk(m1, d, Word.zero(32n)), ef, e, e2, pok_wk(m1, d, I.IPark{d}, {==}, {==}, and_true_l(I.rexists(m1, d), True{}, e2)), wake_back(m1, d, h1, not_true(I.zero_reg(d), h2), h3), em))))

def bf_IWake(+m: I.Mach, +m1: I.Mach, +d: Word(5n), +ef: {I.fetch(m1) == I.IWake{d} : I.Instr}, +e: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool},
  +e2: {I.all_exist(m1, I.operands(I.IWake{d})) == True{} : Bool}, +e3: {I.bpark_ok(m1, I.IWake{d}) == True{} : Bool}, +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.bwd(I.IWake{d}, m1)) == Laws.restored(I.bwd(I.IWake{d}, m1), m) : I.Res}:
  chk_bf(I.isz(I.brof(m1)), I.TCome{}, m1, I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, m1, I.Run{I.setpk(m1, d, I.lit(1))}), m,
    h1 => chk_bf(Bool.not(I.zero_reg(d)), I.TZero{}, m1, I.Run{I.setpk(m1, d, I.lit(1))}, m,
      h2 => fwd_ok(I.IWake{d}, m, m1, I.setpk(m1, d, I.lit(1)), f0_setpk(m1, d, I.lit(1)), ef, e, e2, {==}, park_back(m1, d, h1, not_true(I.zero_reg(d), h2), and_true_l(I.rexists(m1, d), True{}, e2), and_true_l(I.unparked(m1, d), True{}, e3)), em)))

def bf_IParkz(+m: I.Mach, +m1: I.Mach, +d: Word(5n), +ef: {I.fetch(m1) == I.IParkz{d} : I.Instr}, +e: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool},
  +e2: {I.all_exist(m1, I.operands(I.IParkz{d})) == True{} : Bool}, +e3: {I.bpark_ok(m1, I.IParkz{d}) == True{} : Bool}, +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.bwd(I.IParkz{d}, m1)) == Laws.restored(I.bwd(I.IParkz{d}, m1), m) : I.Res}:
  chk_bf(I.isz(I.brof(m1)), I.TCome{}, m1, I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, m1, I.chk(I.parked(m1, d, I.lit(2)), I.TPark{}, m1, I.chk(I.isz(I.reg(m1, d)), I.TNull{}, m1, I.Run{I.setpk(m1, d, Word.zero(32n))}))), m,
    h1 => chk_bf(Bool.not(I.zero_reg(d)), I.TZero{}, m1, I.chk(I.parked(m1, d, I.lit(2)), I.TPark{}, m1, I.chk(I.isz(I.reg(m1, d)), I.TNull{}, m1, I.Run{I.setpk(m1, d, Word.zero(32n))})), m,
      h2 => chk_bf(I.parked(m1, d, I.lit(2)), I.TPark{}, m1, I.chk(I.isz(I.reg(m1, d)), I.TNull{}, m1, I.Run{I.setpk(m1, d, Word.zero(32n))}), m,
        h3 => chk_bf(I.isz(I.reg(m1, d)), I.TNull{}, m1, I.Run{I.setpk(m1, d, Word.zero(32n))}, m,
          h4 => fwd_ok(I.IParkz{d}, m, m1, I.setpk(m1, d, Word.zero(32n)), f0_setpk(m1, d, Word.zero(32n)), ef, e, e2, pok_wk(m1, d, I.IParkz{d}, {==}, {==}, and_true_l(I.rexists(m1, d), True{}, e2)), wakez_back(m1, d, h1, not_true(I.zero_reg(d), h2), h3, h4), em)))))

def bf_IWakez(+m: I.Mach, +m1: I.Mach, +d: Word(5n), +ef: {I.fetch(m1) == I.IWakez{d} : I.Instr}, +e: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool},
  +e2: {I.all_exist(m1, I.operands(I.IWakez{d})) == True{} : Bool}, +e3: {I.bpark_ok(m1, I.IWakez{d}) == True{} : Bool}, +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.bwd(I.IWakez{d}, m1)) == Laws.restored(I.bwd(I.IWakez{d}, m1), m) : I.Res}:
  chk_bf(I.isz(I.brof(m1)), I.TCome{}, m1, I.chk(Bool.not(I.zero_reg(d)), I.TZero{}, m1, I.chk(I.isz(I.reg(m1, d)), I.TNull{}, m1, I.Run{I.setpk(m1, d, I.lit(2))})), m,
    h1 => chk_bf(Bool.not(I.zero_reg(d)), I.TZero{}, m1, I.chk(I.isz(I.reg(m1, d)), I.TNull{}, m1, I.Run{I.setpk(m1, d, I.lit(2))}), m,
      h2 => chk_bf(I.isz(I.reg(m1, d)), I.TNull{}, m1, I.Run{I.setpk(m1, d, I.lit(2))}, m,
        h3 => fwd_ok(I.IWakez{d}, m, m1, I.setpk(m1, d, I.lit(2)), f0_setpk(m1, d, I.lit(2)), ef, e, e2, {==}, parkz_back(m1, d, h1, not_true(I.zero_reg(d), h2), h3, and_true_l(I.rexists(m1, d), True{}, e2), and_true_l(I.unparked(m1, d), True{}, e3)), em))))

def bf4(+m: I.Mach, +m1: I.Mach, +i: I.Instr, +ef: {I.fetch(m1) == i : I.Instr}, +e: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool},
  +e2: {I.all_exist(m1, I.operands(i)) == True{} : Bool}, +e3: {I.bpark_ok(m1, i) == True{} : Bool}, +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.bwd(i, m1)) == Laws.restored(I.bwd(i, m1), m) : I.Res}:
  match i:
    case I.IHalt{}:
      {==}
    case I.IAdd{d, s}:
      plain_bf(I.IAdd{d, s}, m, m1, I.guard(I.IAdd{d, s}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.IAdd{d, s}, m1), pk_unap(I.IAdd{d, s}, m1), {==}, hh => gj_IAdd(d, s, m1, hh), hh => uj_IAdd(d, s, m1, e2, hh), em)
    case I.ISub{d, s}:
      plain_bf(I.ISub{d, s}, m, m1, I.guard(I.ISub{d, s}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.ISub{d, s}, m1), pk_unap(I.ISub{d, s}, m1), {==}, hh => gj_ISub(d, s, m1, hh), hh => uj_ISub(d, s, m1, e2, hh), em)
    case I.IXor{d, s}:
      plain_bf(I.IXor{d, s}, m, m1, I.guard(I.IXor{d, s}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.IXor{d, s}, m1), pk_unap(I.IXor{d, s}, m1), {==}, hh => gi_IXor(d, s, m1, hh), hh => ui_IXor(d, s, m1, e2, hh), em)
    case I.INeg{d}:
      plain_bf(I.INeg{d}, m, m1, I.guard(I.INeg{d}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.INeg{d}, m1), pk_unap(I.INeg{d}, m1), {==}, hh => gi_INeg(d, m1, hh), hh => ui_INeg(d, m1, e2, hh), em)
    case I.IAddi{d, imm}:
      plain_bf(I.IAddi{d, imm}, m, m1, I.guard(I.IAddi{d, imm}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.IAddi{d, imm}, m1), pk_unap(I.IAddi{d, imm}, m1), {==}, hh => gj_IAddi(d, imm, m1, hh), hh => uj_IAddi(d, imm, m1, e2, hh), em)
    case I.IXori{d, imm}:
      plain_bf(I.IXori{d, imm}, m, m1, I.guard(I.IXori{d, imm}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.IXori{d, imm}, m1), pk_unap(I.IXori{d, imm}, m1), {==}, hh => gi_IXori(d, imm, m1, hh), hh => ui_IXori(d, imm, m1, e2, hh), em)
    case I.IAndx{d, a, b}:
      plain_bf(I.IAndx{d, a, b}, m, m1, I.guard(I.IAndx{d, a, b}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.IAndx{d, a, b}, m1), pk_unap(I.IAndx{d, a, b}, m1), {==}, hh => gi_IAndx(d, a, b, m1, hh), hh => ui_IAndx(d, a, b, m1, e2, hh), em)
    case I.IOrx{d, a, b}:
      plain_bf(I.IOrx{d, a, b}, m, m1, I.guard(I.IOrx{d, a, b}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.IOrx{d, a, b}, m1), pk_unap(I.IOrx{d, a, b}, m1), {==}, hh => gi_IOrx(d, a, b, m1, hh), hh => ui_IOrx(d, a, b, m1, e2, hh), em)
    case I.IMac{d, a, b}:
      plain_bf(I.IMac{d, a, b}, m, m1, I.guard(I.IMac{d, a, b}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.IMac{d, a, b}, m1), pk_unap(I.IMac{d, a, b}, m1), {==}, hh => gj_IMac(d, a, b, m1, hh), hh => uj_IMac(d, a, b, m1, e2, hh), em)
    case I.ISllx{d, a, sh}:
      plain_bf(I.ISllx{d, a, sh}, m, m1, I.guard(I.ISllx{d, a, sh}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.ISllx{d, a, sh}, m1), pk_unap(I.ISllx{d, a, sh}, m1), {==}, hh => gi_ISllx(d, a, sh, m1, hh), hh => ui_ISllx(d, a, sh, m1, e2, hh), em)
    case I.ISrlx{d, a, sh}:
      plain_bf(I.ISrlx{d, a, sh}, m, m1, I.guard(I.ISrlx{d, a, sh}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.ISrlx{d, a, sh}, m1), pk_unap(I.ISrlx{d, a, sh}, m1), {==}, hh => gi_ISrlx(d, a, sh, m1, hh), hh => ui_ISrlx(d, a, sh, m1, e2, hh), em)
    case I.ISwap{a, b}:
      plain_bf(I.ISwap{a, b}, m, m1, I.guard(I.ISwap{a, b}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.ISwap{a, b}, m1), pk_unap(I.ISwap{a, b}, m1), {==}, hh => gi_ISwap(a, b, m1, hh), hh => ui_ISwap(a, b, m1, e2, hh), em)
    case I.ICswap{c, a, b}:
      plain_bf(I.ICswap{c, a, b}, m, m1, I.guard(I.ICswap{c, a, b}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.ICswap{c, a, b}, m1), pk_unap(I.ICswap{c, a, b}, m1), {==}, hh => gi_ICswap(c, a, b, m1, hh), hh => ui_ICswap(c, a, b, m1, e2, hh), em)
    case I.IExch{d, a}:
      plain_bf(I.IExch{d, a}, m, m1, I.guard(I.IExch{d, a}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.IExch{d, a}, m1), pk_unap(I.IExch{d, a}, m1), {==}, hh => gi_IExch(d, a, m1, hh), hh => ui_IExch(d, a, m1, e2, hh), em)
    case I.IMxor{d, a}:
      plain_bf(I.IMxor{d, a}, m, m1, I.guard(I.IMxor{d, a}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.IMxor{d, a}, m1), pk_unap(I.IMxor{d, a}, m1), {==}, hh => gi_IMxor(d, a, m1, hh), hh => ui_IMxor(d, a, m1, e2, hh), em)
    case I.IBnz{s, off}:
      bf_IBnz(m, m1, s, off, I.nonzero(32n, I.reg(m1, s)), {==}, ef, e, e2, e3, em)
    case I.ICbnz{s, off}:
      bf_ICbnz(m, m1, s, off, I.nonzero(32n, I.reg(m1, s)), {==}, ef, e, e2, e3, em)
    case I.IBgtz{s, off}:
      bf_IBgtz(m, m1, s, off, I.gtz(I.reg(m1, s)), {==}, ef, e, e2, e3, em)
    case I.ICbgtz{s, off}:
      bf_ICbgtz(m, m1, s, off, I.gtz(I.reg(m1, s)), {==}, ef, e, e2, e3, em)
    case I.IBra{off}:
      bf_IBra(m, m1, off, ef, e, e2, e3, em)
    case I.ICbra{off}:
      bf_ICbra(m, m1, off, ef, e, e2, e3, em)
    case I.ISwapbr{d}:
      bf_ISwapbr(m, m1, d, ef, e, e2, e3, em)
    case I.IPark{d}:
      bf_IPark(m, m1, d, ef, e, e2, e3, em)
    case I.IWake{d}:
      bf_IWake(m, m1, d, ef, e, e2, e3, em)
    case I.IParkz{d}:
      bf_IParkz(m, m1, d, ef, e, e2, e3, em)
    case I.IWakez{d}:
      bf_IWakez(m, m1, d, ef, e, e2, e3, em)
    case I.IBurn{d}:
      {==}
    case I.IIn{d}:
      {==}
    case I.IOut{s}:
      {==}
    case I.IRotl{d, sh}:
      plain_bf(I.IRotl{d, sh}, m, m1, I.guard(I.IRotl{d, sh}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.IRotl{d, sh}, m1), pk_unap(I.IRotl{d, sh}, m1), {==}, hh => gj_IRotl(d, sh, m1, hh), hh => uj_IRotl(d, sh, m1, e2, hh), em)
    case I.IRotr{d, sh}:
      plain_bf(I.IRotr{d, sh}, m, m1, I.guard(I.IRotr{d, sh}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.IRotr{d, sh}, m1), pk_unap(I.IRotr{d, sh}, m1), {==}, hh => gj_IRotr(d, sh, m1, hh), hh => uj_IRotr(d, sh, m1, e2, hh), em)
    case I.ISltux{d, a, b}:
      plain_bf(I.ISltux{d, a, b}, m, m1, I.guard(I.ISltux{d, a, b}, m1), {==}, ef, e, e2, e3, {==}, {==}, f0_unap(I.ISltux{d, a, b}, m1), pk_unap(I.ISltux{d, a, b}, m1), {==}, hh => gi_ISltux(d, a, b, m1, hh), hh => ui_ISltux(d, a, b, m1, e2, hh), em)
    case I.IIllegal{}:
      {==}

def bf3(+m: I.Mach, +m1: I.Mach, b: Bool, +eb: {I.bpark_ok(m1, I.fetch(m1)) == b : Bool}, +e: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool},
  +e2: {I.all_exist(m1, I.operands(I.fetch(m1))) == True{} : Bool}, +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.chk(b, I.TPark{}, m1, I.bwd(I.fetch(m1), m1))) == Laws.restored(I.chk(b, I.TPark{}, m1, I.bwd(I.fetch(m1), m1)), m) : I.Res}:
  match b:
    case False{}:
      {==}
    case True{}:
      bf4(m, m1, I.fetch(m1), {==}, e, e2, eb, em)

def bf2(+m: I.Mach, +m1: I.Mach, b: Bool, +eb: {I.all_exist(m1, I.operands(I.fetch(m1))) == b : Bool}, +e: {I.pc_ok(m1, I.pcof(m1)) == True{} : Bool},
  +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.chk(b, I.TReg{}, m1, I.chk(I.bpark_ok(m1, I.fetch(m1)), I.TPark{}, m1, I.bwd(I.fetch(m1), m1)))) == Laws.restored(I.chk(b, I.TReg{}, m1, I.chk(I.bpark_ok(m1, I.fetch(m1)), I.TPark{}, m1, I.bwd(I.fetch(m1), m1))), m) : I.Res}:
  match b:
    case False{}:
      {==}
    case True{}:
      bf3(m, m1, I.bpark_ok(m1, I.fetch(m1)), {==}, e, eb, em)

def bf1(+m: I.Mach, +m1: I.Mach, b: Bool, +eb: {I.pc_ok(m1, I.pcof(m1)) == b : Bool}, +em: {I.setpc(m1, Word.add(32n, I.pcof(m1), I.delta(I.brof(m1)))) == m : I.Mach}) ->
  {Laws.fres(I.chk(b, I.TPc{}, m, I.bopchk(m1, I.fetch(m1), I.bwd(I.fetch(m1), m1)))) == Laws.restored(I.chk(b, I.TPc{}, m, I.bopchk(m1, I.fetch(m1), I.bwd(I.fetch(m1), m1))), m) : I.Res}:
  match b:
    case False{}:
      {==}
    case True{}:
      bf2(m, m1, I.all_exist(m1, I.operands(I.fetch(m1))), {==}, eb, em)

def restop_ok(+r: I.Res, +m: I.Mach, +h: {Laws.fres(r) == Laws.restored(r, m) : I.Res}) -> {Laws.fres(I.restop(r, m)) == Laws.restored(I.restop(r, m), m) : I.Res}:
  match r:
    case I.Run{x}:
      h
    case I.Stop{w, x}:
      {==}

def Laws.bwd_then_fwd(m):
  restop_ok(I.chk(I.pc_ok(I.setpc(m, Word.sub(32n, I.pcof(m), I.delta(I.brof(m)))), I.pcof(I.setpc(m, Word.sub(32n, I.pcof(m), I.delta(I.brof(m)))))), I.TPc{}, m,
      I.bopchk(I.setpc(m, Word.sub(32n, I.pcof(m), I.delta(I.brof(m)))), I.fetch(I.setpc(m, Word.sub(32n, I.pcof(m), I.delta(I.brof(m))))), I.bwd(I.fetch(I.setpc(m, Word.sub(32n, I.pcof(m), I.delta(I.brof(m))))), I.setpc(m, Word.sub(32n, I.pcof(m), I.delta(I.brof(m))))))), m,
    bf1(m, I.setpc(m, Word.sub(32n, I.pcof(m), I.delta(I.brof(m)))), I.pc_ok(I.setpc(m, Word.sub(32n, I.pcof(m), I.delta(I.brof(m)))), I.pcof(I.setpc(m, Word.sub(32n, I.pcof(m), I.delta(I.brof(m)))))), {==}, adv_back(m)))

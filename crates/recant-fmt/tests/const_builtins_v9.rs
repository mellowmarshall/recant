#![doc = "T::BYTES, overflowing and carry/borrow methods, and multi-index and tuple-index method receivers: canonical layout."]
use recant_fmt::format_str;
use recant_syntax::parse_checked;

const MESSY: &str = "edition \"2027\"\nstruct Holder{items:[[i8;2];2],pair:([u8;2],u32)}\nconst GRID:[[u8;2];2]=[[1,2],[3,4]]\nconst PAIR:([u8;3],u32)=([1,2,3],7)\nconst ROWS:[([u8;2],u32);2]=[([1,2],3),([4,5],6)]\nconst HELD:Holder=Holder{items:[[1,-2],[3,4]],pair:([5,6],7)}\nconst C0 = GRID [ 0 ] [ 1 ] . count_ones ( )\nconst C1 = PAIR . 0 . len ( )+PAIR . 1 . count_ones ( )\nconst C2 = ROWS [0] . 0 . len ( )\nconst C3 = HELD . items [ 0 ] . len ( )\nconst C4 = HELD.items[0] [1] . abs ( )\nconst C5 = ROWS[ 1 ].0[ 1 ] . count_ones ( )   as  u8\nconst C6 = u64 :: BYTES*8+u64 :: BYTES . count_ones ( )\nconst C7:[u8;u16 :: BYTES]=[0;2]\nconst C8 = ( 250 as u8 ) . overflowing_add ( 10 )\nconst C9 = i8 :: MIN . overflowing_neg ( ) . 0\nconst C10 = u64 :: MAX . carrying_add ( u64 :: MAX,true ) . 1\nconst C11 = ( 0 as u8 ).borrowing_sub( 1,false ).0 . count_ones ( )\nconst C12 = 7 . overflowing_sub ( 9 ).0+3 . overflowing_mul ( 5 ) . 0\nconst fn pick(a:u8,b:u8,grid:[[u8;2];2],pair:([u8;2],u32))->(u8,bool){let (low,carry)=a . overflowing_add ( b )\nlet wide=grid [ 0 ] [ 1 ] . carrying_add ( low,carry )\nlet size=pair . 0 . len ( )\nmatch size{u8 :: BYTES=>wide,u16 :: BYTES..=u64 :: BYTES=>a . overflowing_mul ( b ),_=>( low,carry )}}\nconst assert match 1{GRID [0] [1] . count_ones ( )=>true,_=>false}\nout:u32\nfn main(){out+=GRID [1] [1] . count_ones ( )+PAIR . 0 . len ( )+u32 :: BYTES}\n";

#[test]
fn const_builtins_v9_format_tightly_and_idempotently() {
    let formatted = format_str(MESSY).unwrap();
    for line in [
        "const C0 = GRID[0][1].count_ones()",
        "const C1 = PAIR.0.len() + PAIR.1.count_ones()",
        "const C2 = ROWS[0].0.len()",
        "const C3 = HELD.items[0].len()",
        "const C4 = HELD.items[0][1].abs()",
        "const C5 = ROWS[1].0[1].count_ones() as u8",
        "const C6 = u64::BYTES * 8 + u64::BYTES.count_ones()",
        "const C7: [u8; u16::BYTES] = [0; 2]",
        "const C8 = (250 as u8).overflowing_add(10)",
        "const C9 = i8::MIN.overflowing_neg().0",
        "const C10 = u64::MAX.carrying_add(u64::MAX, true).1",
        "const C11 = (0 as u8).borrowing_sub(1, false).0.count_ones()",
        "const C12 = 7.overflowing_sub(9).0 + 3.overflowing_mul(5).0",
        "  let (low, carry) = a.overflowing_add(b)\n",
        "  let wide = grid[0][1].carrying_add(low, carry)\n",
        "  let size = pair.0.len()\n",
        "    u8::BYTES => wide,\n",
        "    u16::BYTES..=u64::BYTES => a.overflowing_mul(b),\n",
        "    _ => (low, carry)\n",
        "const assert match 1 {\n  GRID[0][1].count_ones() => true,\n",
        "  out += GRID[1][1].count_ones() + PAIR.0.len() + u32::BYTES\n",
    ] {
        assert!(formatted.contains(line), "{line}\n{formatted}");
    }
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        parse_checked(MESSY).unwrap().unspanned(),
        parse_checked(&formatted).unwrap().unspanned()
    );
}

#[test]
fn a_literal_after_an_indexed_receiver_call_stays_on_its_line() {
    let source = "edition \"2027\"\n\nconst fn tail(grid: [[u8; 2]; 2], pair: ([u8; 2], u32)) -> [u32; 2] {\n  let cell = grid[0][1].count_ones()\n  let size = pair.0.len()\n  [cell, size]\n}\nfn main() {}\n";
    assert_eq!(format_str(source).unwrap(), source);
    parse_checked(source).unwrap();
}

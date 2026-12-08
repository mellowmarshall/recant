#![doc = "Edition 2027 integer byte-order constructors: canonical layout."]
use recant_fmt::format_str;
use recant_syntax::parse_checked;

const MESSY: &str = "edition \"2027\"\nconst B4:[u8;4]=[0x78,0x56,0x34,0x12]\nconst C0 = u32 :: from_le_bytes ( B4 )\nconst C1 = u32::from_be_bytes( b\"ABCD\" ) . swap_bytes ( )\nconst C2:i64 = i64 ::from_le_bytes( ( -42 as i64 ) . to_le_bytes ( ) )\nconst C3 = u32::from_le_bytes( b\"expa\" ).to_be_bytes( )[ 0 ]\nconst C4:[u32;4] = [u32 :: from_le_bytes( w ) for w in b\"expand 32-byte k\" . chunks :: < 4 > ( )]\nconst C5:[u32;u32::from_le_bytes( [4,0,0,0] )] = [7;4]\nconst C6 = u16::from_be_bytes([ 1,2 ])+u16 :: MAX\nconst C7 = i8::from_le_bytes([0xFF,])\nconst assert u8 ::from_le_bytes( [ 7 ] )==7\nconst fn load<const N:u32>(b:[u8;N])->u32{u32::from_be_bytes( b )}\nout:u32\nfn main(){out^=u32::from_le_bytes( b\"expa\" )\nout+=u32 :: from_be_bytes(B4) . swap_bytes( )}\n";

#[test]
fn scalar_constructor_calls_format_tightly_and_idempotently() {
    let formatted = format_str(MESSY).unwrap();
    for line in [
        "const C0 = u32::from_le_bytes(B4)",
        "const C1 = u32::from_be_bytes(b\"ABCD\").swap_bytes()",
        "const C2: i64 = i64::from_le_bytes((-42 as i64).to_le_bytes())",
        "const C3 = u32::from_le_bytes(b\"expa\").to_be_bytes()[0]",
        "const C4: [u32; 4] = [u32::from_le_bytes(w) for w in b\"expand 32-byte k\".chunks::<4>()]",
        "const C5: [u32; u32::from_le_bytes([4, 0, 0, 0])] = [7; 4]",
        "const C6 = u16::from_be_bytes([1, 2]) + u16::MAX",
        "const assert u8::from_le_bytes([7]) == 7",
        "  u32::from_be_bytes(b)",
        "  out ^= u32::from_le_bytes(b\"expa\")",
        "  out += u32::from_be_bytes(B4).swap_bytes()",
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
fn canonical_constructor_source_is_a_fixed_point() {
    let canonical = "edition \"2027\"\n\nconst MAGIC: u32 = u32::from_be_bytes(b\"\\xde\\xad\\xbe\\xef\")\nconst LOW: i16 = i16::from_le_bytes([0xFE, 0xFF])\n\nout: u32\n\nfn main() {\n  out ^= MAGIC\n}\n";
    let formatted = format_str(canonical).unwrap();
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert!(
        formatted.contains("const MAGIC: u32 = u32::from_be_bytes(b\"\\xde\\xad\\xbe\\xef\")"),
        "{formatted}"
    );
    assert!(
        formatted.contains("const LOW: i16 = i16::from_le_bytes([0xFE, 0xFF])"),
        "{formatted}"
    );
}

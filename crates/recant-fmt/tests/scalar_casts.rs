#![doc = "Explicit scalar cast coverage."]

use recant_fmt::format_str;

#[test]
fn casts_are_canonical_and_idempotent() {
    let source =
        "edition \"2027\";type Byte=u8;out:u32;fn main(){out^=(255 as Byte)as u32;out+=-1 as u32}";
    let formatted = format_str(source).unwrap();
    assert!(
        formatted.contains("out ^= (255 as Byte) as u32"),
        "{formatted}"
    );
    assert!(formatted.contains("out += -1 as u32"), "{formatted}");
    assert_eq!(format_str(&formatted).unwrap(), formatted);
}

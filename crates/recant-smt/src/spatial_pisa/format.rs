#![doc = "String formatting for spatial PISA-T certificate reports."]

use std::fmt::Write;

#[doc = "Quote and escape a JSON string, including its delimiters."]
pub fn json(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\0'..='\x1f' => write!(out, "\\u{:04x}", u32::from(c)).unwrap(),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

#[doc = "Escape text for a single Markdown table cell."]
pub fn cell(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            c if c.is_control() => out.push(' '),
            '&' | '<' | '>' | '|' | '\\' | '`' | '_' | '*' | '[' | ']' | '~' => {
                write!(out, "&#{};", u32::from(c)).unwrap()
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_strings_and_table_cells() {
        assert_eq!(json("λ\t\n\0\"\\"), "\"λ\\u0009\\u000a\\u0000\\\"\\\\\"");
        assert_eq!(cell("a|b\n<&>\\`"), "a&#124;b &#60;&#38;&#62;&#92;&#96;");
    }
}

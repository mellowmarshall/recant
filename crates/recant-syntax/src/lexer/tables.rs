use crate::engine::{Node, Special};
use crate::grammar::{Rule, TERMINALS};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct AsciiSet(u128);

impl AsciiSet {
    fn insert(&mut self, byte: u8) {
        if byte.is_ascii() {
            self.0 |= 1u128 << byte;
        }
    }

    pub(super) fn contains(self, byte: u8) -> bool {
        byte.is_ascii() && (self.0 & (1u128 << byte)) != 0
    }
}

#[derive(Clone, Copy)]
pub(super) struct TerminalEntry {
    pub(super) text: &'static str,
    pub(super) modern_only: bool,
    pub(super) spatial_only: bool,
    pub(super) pure_name: bool,
}

pub(super) struct Tables {
    pub(super) fast_lex: bool,
    pub(super) fast_quoted: bool,
    pub(super) by_byte: [Vec<TerminalEntry>; 128],
    pub(super) whitespace: AsciiSet,
    pub(super) comment_prefix: &'static [u8],
    pub(super) name_start: AsciiSet,
    pub(super) name_cont: AsciiSet,
    pub(super) digit: AsciiSet,
    pub(super) hex_digit: AsciiSet,
    pub(super) bin_digit: AsciiSet,
    pub(super) hex_lead: u8,
    pub(super) hex_tag: AsciiSet,
    pub(super) hex_sep: u8,
    pub(super) bin_lead: u8,
    pub(super) bin_tag: AsciiSet,
    pub(super) bin_sep: u8,
    pub(super) dec_sep: u8,
    pub(super) string_delim: u8,
}

pub(super) fn tables() -> &'static Tables {
    static TABLES: recant_meter::Once<Tables> = recant_meter::Once::new();
    TABLES.get_or_init(Tables::build)
}

impl Tables {
    fn build() -> Self {
        Self::try_build().unwrap_or_else(Self::fallback)
    }

    fn fallback() -> Self {
        Tables {
            fast_lex: false,
            fast_quoted: false,
            by_byte: std::array::from_fn(|_| Vec::new()),
            whitespace: AsciiSet::default(),
            comment_prefix: b"",
            name_start: AsciiSet::default(),
            name_cont: AsciiSet::default(),
            digit: AsciiSet::default(),
            hex_digit: AsciiSet::default(),
            bin_digit: AsciiSet::default(),
            hex_lead: 0,
            hex_tag: AsciiSet::default(),
            hex_sep: 0,
            bin_lead: 0,
            bin_tag: AsciiSet::default(),
            bin_sep: 0,
            dec_sep: 0,
            string_delim: 0,
        }
    }

    fn try_build() -> Option<Self> {
        let mut whitespace = AsciiSet::default();
        if !collect_ascii_class(Rule::WhiteSpace.body(), &mut whitespace) {
            return None;
        }
        let comment_prefix = extract_comment_prefix()?;
        let mut digit = AsciiSet::default();
        if !collect_ascii_class(Rule::Digit.body(), &mut digit) {
            return None;
        }
        let mut hex_digit = AsciiSet::default();
        if !collect_ascii_class(Rule::HexDigit.body(), &mut hex_digit) {
            return None;
        }
        let mut bin_digit = AsciiSet::default();
        if !collect_ascii_class(Rule::BinaryDigit.body(), &mut bin_digit) {
            return None;
        }
        let (name_start, name_cont) = extract_name_sets()?;
        if !matches!(
            Rule::Number.body(),
            Node::Alt([
                Node::Ref(Rule::HexLiteral),
                Node::Ref(Rule::BinaryLiteral),
                Node::Ref(Rule::DecimalLiteral),
            ])
        ) {
            return None;
        }
        let (hex_lead, hex_tag, hex_sep) =
            extract_prefixed_number(Rule::HexLiteral, Rule::HexDigit)?;
        let (bin_lead, bin_tag, bin_sep) =
            extract_prefixed_number(Rule::BinaryLiteral, Rule::BinaryDigit)?;
        let dec_sep = extract_decimal_sep()?;
        let string_delim = extract_string_delim()?;
        if (name_start.0 & digit.0) != 0
            || name_start.contains(string_delim)
            || digit.contains(string_delim)
        {
            return None;
        }
        let mut by_byte: [Vec<TerminalEntry>; 128] = std::array::from_fn(|_| Vec::new());
        for text in TERMINALS {
            let bytes = text.as_bytes();
            if bytes.is_empty() || !text.is_ascii() {
                return None;
            }
            let pure_name = bytes.iter().all(|&b| name_cont.contains(b));
            by_byte[usize::from(bytes[0])].push(TerminalEntry {
                text,
                modern_only: crate::edition::modern_only(text),
                spatial_only: crate::edition::spatial_only(text) || text == "2lal",
                pure_name,
            });
        }
        for bucket in &mut by_byte {
            bucket.sort_by_key(|entry| std::cmp::Reverse(entry.text.len()));
        }
        Some(Tables {
            fast_lex: true,
            fast_quoted: quoted_rules_match(),
            by_byte,
            whitespace,
            comment_prefix,
            name_start,
            name_cont,
            digit,
            hex_digit,
            bin_digit,
            hex_lead,
            hex_tag,
            hex_sep,
            bin_lead,
            bin_tag,
            bin_sep,
            dec_sep,
            string_delim,
        })
    }
}

fn single_ascii(text: &str) -> Option<u8> {
    let bytes = text.as_bytes();
    (bytes.len() == 1 && bytes[0].is_ascii()).then_some(bytes[0])
}

fn collect_ascii_class(node: &'static Node, out: &mut AsciiSet) -> bool {
    match node {
        Node::Alt(alts) => alts.iter().all(|alt| collect_ascii_class(alt, out)),
        Node::Term(text) => match single_ascii(text) {
            Some(byte) => {
                out.insert(byte);
                true
            }
            None => false,
        },
        Node::Ref(rule) => collect_ascii_class(rule.body(), out),
        Node::Special(Special::Tab) => {
            out.insert(b'\t');
            true
        }
        Node::Special(Special::LineFeed) => {
            out.insert(b'\n');
            true
        }
        Node::Special(Special::CarriageReturn) => {
            out.insert(b'\r');
            true
        }
        _ => false,
    }
}

fn extract_comment_prefix() -> Option<&'static [u8]> {
    let Node::Rep(Node::Alt(
        [Node::Ref(Rule::WhiteSpace), Node::Ref(Rule::Comment)]
        | [Node::Ref(Rule::Comment), Node::Ref(Rule::WhiteSpace)],
    )) = Rule::Layout.body()
    else {
        return None;
    };
    let Node::Seq(
        [
            Node::Term(prefix),
            Node::Rep(Node::Special(Special::AnyExceptLineEnd)),
        ],
    ) = Rule::Comment.body()
    else {
        return None;
    };
    (prefix.is_ascii() && !prefix.is_empty()).then_some(prefix.as_bytes())
}

fn extract_name_sets() -> Option<(AsciiSet, AsciiSet)> {
    let Node::Except(Node::Ref(Rule::Name), Node::Special(Special::Keyword)) =
        Rule::Identifier.body()
    else {
        return None;
    };
    let Node::Seq([start_node, Node::Rep(cont_node)]) = Rule::Name.body() else {
        return None;
    };
    let mut start = AsciiSet::default();
    let mut cont = AsciiSet::default();
    (collect_ascii_class(start_node, &mut start) && collect_ascii_class(cont_node, &mut cont))
        .then_some((start, cont))
}

fn extract_prefixed_number(rule: Rule, digit_rule: Rule) -> Option<(u8, AsciiSet, u8)> {
    let Node::Seq(
        [
            Node::Term(lead),
            tag_node,
            Node::Ref(first_digit),
            Node::Rep(Node::Seq([Node::Opt(Node::Term(sep)), Node::Ref(next_digit)])),
        ],
    ) = rule.body()
    else {
        return None;
    };
    if *first_digit != digit_rule || *next_digit != digit_rule {
        return None;
    }
    let mut tag = AsciiSet::default();
    if !collect_ascii_class(tag_node, &mut tag) {
        return None;
    }
    Some((single_ascii(lead)?, tag, single_ascii(sep)?))
}

fn extract_decimal_sep() -> Option<u8> {
    let Node::Seq(
        [
            Node::Ref(Rule::Digit),
            Node::Rep(Node::Seq([Node::Opt(Node::Term(sep)), Node::Ref(Rule::Digit)])),
        ],
    ) = Rule::DecimalLiteral.body()
    else {
        return None;
    };
    single_ascii(sep)
}

fn extract_string_delim() -> Option<u8> {
    let Node::Seq(
        [
            Node::Term(open),
            Node::Rep(Node::Ref(Rule::StringChar)),
            Node::Term(close),
        ],
    ) = Rule::StringLiteral.body()
    else {
        return None;
    };
    let Node::Except(Node::Special(Special::AnyExceptLineEnd), Node::Term(excluded)) =
        Rule::StringChar.body()
    else {
        return None;
    };
    if open != close || open != excluded {
        return None;
    }
    single_ascii(open)
}

fn quoted_rules_match() -> bool {
    matches!(
        Rule::CharacterLiteral.body(),
        Node::Seq([
            Node::Term("'"),
            Node::Alt([
                Node::Ref(Rule::CharacterEscape),
                Node::Ref(Rule::CharacterByte),
            ]),
            Node::Term("'"),
        ])
    ) && matches!(
        Rule::ByteStringLiteral.body(),
        Node::Seq([
            Node::Term("b\""),
            Node::Rep(Node::Alt([
                Node::Ref(Rule::ByteStringEscape),
                Node::Ref(Rule::StringByte),
            ])),
            Node::Term("\""),
        ])
    ) && matches!(
        Rule::CharacterEscape.body(),
        Node::Seq([
            Node::Term("\\"),
            Node::Alt([Node::Ref(Rule::LiteralEscape), Node::Term("'")]),
        ])
    ) && matches!(
        Rule::ByteStringEscape.body(),
        Node::Seq([
            Node::Term("\\"),
            Node::Alt([Node::Ref(Rule::LiteralEscape), Node::Term("\"")]),
        ])
    ) && matches!(
        Rule::CharacterByte.body(),
        Node::Except(
            Node::Special(Special::AnyExceptLineEnd),
            Node::Alt([Node::Term("'"), Node::Term("\\")]),
        )
    ) && matches!(
        Rule::StringByte.body(),
        Node::Except(
            Node::Special(Special::AnyExceptLineEnd),
            Node::Alt([Node::Term("\""), Node::Term("\\")]),
        )
    ) && matches!(
        Rule::LiteralEscape.body(),
        Node::Alt([
            Node::Term("n"),
            Node::Term("r"),
            Node::Term("t"),
            Node::Term("0"),
            Node::Term("\\"),
            Node::Seq([
                Node::Term("x"),
                Node::Ref(Rule::HexDigit),
                Node::Ref(Rule::HexDigit),
            ]),
        ])
    )
}

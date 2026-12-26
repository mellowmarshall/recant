use crate::layout::Layout;
use recant_syntax::grammar::{
    COLON, COMMA, DOT, HASH, LEFT_BRACKET, LEFT_PARENTHESIS, RIGHT_BRACKET, RIGHT_PARENTHESIS,
    SEMICOLON,
};
use recant_syntax::lexer::Token;

const RUN: &str = "// run:";
const SPACES: &str = "                                ";

pub(crate) fn write(source: &str, tokens: &[Token], layout: &Layout<'_>) -> String {
    let mut out = Output {
        source,
        text: String::with_capacity(source.len() + source.len() / 8 + 16),
        depth: 0,
    };
    let mut end = 0;
    for (i, token) in tokens.iter().enumerate() {
        let place = layout.at[i];
        let line = place.line();
        let depth = line.unwrap_or(out.depth);
        let (breaks, after_comment) = out.trivia(
            end,
            token.span.start,
            place.leading().unwrap_or(depth),
            place.blank_before,
        );
        if line.is_some() || breaks >= 2 || after_comment {
            out.line(depth, breaks);
        } else if i > 0 && place.space_left {
            out.text.push(' ');
        } else if i > 0 {
            let prev = &tokens[i - 1].text;
            let tight_right = layout.at[i - 1].prefix
                || matches!(
                    prev.as_str(),
                    LEFT_PARENTHESIS | LEFT_BRACKET | DOT | HASH | "::"
                );
            if !tight_right {
                let tight_left = place.tight_left
                    || matches!(
                        token.text.as_str(),
                        RIGHT_PARENTHESIS
                            | LEFT_BRACKET
                            | RIGHT_BRACKET
                            | DOT
                            | COLON
                            | COMMA
                            | SEMICOLON
                            | "::"
                    );
                if !tight_left {
                    out.text.push(' ');
                }
            }
        }
        out.text.push_str(&token.text);
        out.depth = depth;
        end = token.span.end;
    }
    out.trivia(end, source.len(), out.depth, false);
    if !out.text.is_empty() {
        out.text.push('\n');
    }
    out.text
}

struct Output<'a> {
    source: &'a str,
    text: String,
    depth: usize,
}

impl Output<'_> {
    fn line(&mut self, depth: usize, breaks: usize) {
        if !self.text.is_empty() {
            self.text.push('\n');
            if breaks >= 2 {
                self.text.push('\n');
            }
        }
        let mut remaining = depth * 2;
        while remaining > SPACES.len() {
            self.text.push_str(SPACES);
            remaining -= SPACES.len();
        }
        self.text.push_str(&SPACES[..remaining]);
    }

    fn trivia(
        &mut self,
        start: usize,
        end: usize,
        depth: usize,
        blank_before: bool,
    ) -> (usize, bool) {
        let mut tail = &self.source[start..end];
        let mut breaks = 0;
        let mut min_breaks = if blank_before { 2 } else { 0 };
        let mut had_comment = false;
        loop {
            tail = tail.trim_start_matches([' ', '\t']);
            if tail.is_empty() {
                return (breaks.max(min_breaks), had_comment);
            }
            if let Some(rest) = tail
                .strip_prefix("\r\n")
                .or_else(|| tail.strip_prefix(['\r', '\n']))
            {
                breaks += 1;
                tail = rest;
            } else if tail.starts_with("//") {
                if breaks > 0 {
                    breaks = breaks.max(min_breaks);
                    min_breaks = 0;
                }
                let count = tail.find(['\r', '\n']).unwrap_or(tail.len());
                let start = end - tail.len();
                let comment = tail[..count].trim_end();
                self.comment(comment, start, depth, breaks);
                had_comment = true;
                breaks = 0;
                tail = &tail[count..];
            } else {
                return (breaks.max(min_breaks), had_comment);
            }
        }
    }

    fn comment(&mut self, comment: &str, start: usize, depth: usize, breaks: usize) {
        if breaks == 0 && !self.text.is_empty() {
            self.text.push(' ');
        } else {
            let depth = if comment.starts_with(RUN) {
                if start == 0 || matches!(self.source.as_bytes()[start - 1], b'\n' | b'\r') {
                    0
                } else {
                    depth.max(1)
                }
            } else {
                depth
            };
            self.line(depth, breaks);
        }
        self.text.push_str(comment);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_cr_preserves_column_zero_run_directives() {
        let before = "x\r// run: [0] -> [0]\rprocedure main\r  skip\r";
        let expected = "x\n// run: [0] -> [0]\nprocedure main\n  skip\n";
        let formatted = crate::format_str(before).unwrap();
        assert_eq!(formatted, expected);
        let again = crate::format_str(&formatted).unwrap();
        assert_eq!(again, formatted);
        let count = recant_ast::runs::runs(&formatted).unwrap().len();
        assert_eq!(count, 1);

        let trailing = "x\rprocedure main\r  skip\r// run: [0] -> [0]\r";
        let expected_trailing = "x\nprocedure main\n  skip\n// run: [0] -> [0]\n";
        let formatted = crate::format_str(trailing).unwrap();
        assert_eq!(formatted, expected_trailing);
        let count = recant_ast::runs::runs(&formatted).unwrap().len();
        assert_eq!(count, 1);

        let leading = crate::format_str("\r// run: [0] -> [0]\r").unwrap();
        assert_eq!(leading, "// run: [0] -> [0]\n");

        let indented = "x\r  // run: [0] -> [0]\rprocedure main\r  skip\r";
        let expected_indented = "x\n  // run: [0] -> [0]\nprocedure main\n  skip\n";
        let formatted = crate::format_str(indented).unwrap();
        assert_eq!(formatted, expected_indented);
        let empty = recant_ast::runs::runs(&formatted).unwrap();
        assert!(empty.is_empty());
    }

    #[test]
    fn static_indent_handles_shallow_and_deep_depths() {
        assert_eq!(SPACES.len(), 32);
        for depth in [0, 1, 15, 16, 17, 32, 33] {
            let mut out = Output {
                source: "",
                text: String::new(),
                depth: 0,
            };
            out.line(depth, 0);
            assert_eq!(out.text, "  ".repeat(depth));
        }
    }
}

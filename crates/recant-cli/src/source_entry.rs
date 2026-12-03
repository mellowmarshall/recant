use recant_syntax::edition::is_modern;
use recant_syntax::grammar::{KW_FN, KW_PROCEDURE};
use recant_syntax::lexer::{Kind, lex};

pub(crate) fn library_stub(source: &str) -> Option<&'static str> {
    let tokens = lex(source).tokens;
    let (keyword, stub) = if is_modern(&tokens) {
        (KW_FN, "\nfn main() {}\n")
    } else {
        (KW_PROCEDURE, "\nprocedure main\n  skip\n")
    };
    (!tokens.windows(2).any(|pair| {
        pair[0].matches_terminal(keyword)
            && pair[1].kind == Kind::Identifier
            && pair[1].text == "main"
    }))
    .then_some(stub)
}

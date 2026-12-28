#![doc = "Strict RFC 8259 JSON parser used by R4LAL-v2 report tests to verify valid JSON on pass and failure suites."]

pub(crate) fn validate_rfc8259_json(input: &str) -> Result<(), String> {
    struct Parser<'a> {
        b: &'a [u8],
        i: usize,
    }
    impl<'a> Parser<'a> {
        fn ws(&mut self) {
            while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\n' | b'\r' | b'\t') {
                self.i += 1;
            }
        }
        fn peek(&mut self) -> Option<u8> {
            self.ws();
            self.b.get(self.i).copied()
        }
        fn value(&mut self) -> Result<(), String> {
            match self.peek().ok_or("unexpected eof")? {
                b'{' => self.object(),
                b'[' => self.array(),
                b'"' => self.string(),
                b't' => self.lit(b"true"),
                b'f' => self.lit(b"false"),
                b'n' => self.lit(b"null"),
                b'-' | b'0'..=b'9' => self.number(),
                c => Err(format!("unexpected byte '{}' at {}", c as char, self.i)),
            }
        }
        fn lit(&mut self, w: &[u8]) -> Result<(), String> {
            if self.b[self.i..].starts_with(w) {
                self.i += w.len();
                Ok(())
            } else {
                Err(format!("bad literal at {}", self.i))
            }
        }
        fn string(&mut self) -> Result<(), String> {
            self.i += 1;
            while self.i < self.b.len() {
                let c = self.b[self.i];
                self.i += 1;
                if c == b'"' {
                    return Ok(());
                }
                if c == b'\\' {
                    let esc = *self.b.get(self.i).ok_or("eof in escape")?;
                    self.i += 1;
                    if esc == b'u' {
                        if self.i + 4 > self.b.len()
                            || !self.b[self.i..self.i + 4].iter().all(u8::is_ascii_hexdigit)
                        {
                            return Err("bad unicode escape".into());
                        }
                        self.i += 4;
                    } else if !matches!(esc, b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't')
                    {
                        return Err("bad escape".into());
                    }
                } else if c < 0x20 {
                    return Err("unescaped control char".into());
                }
            }
            Err("unterminated string".into())
        }
        fn number(&mut self) -> Result<(), String> {
            if self.b.get(self.i) == Some(&b'-') {
                self.i += 1;
            }
            match self.b.get(self.i) {
                Some(b'0') => self.i += 1,
                Some(b'1'..=b'9') => {
                    self.i += 1;
                    while self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                        self.i += 1;
                    }
                }
                _ => return Err(format!("bad number at {}", self.i)),
            }
            if self.b.get(self.i) == Some(&b'.') {
                self.i += 1;
                if !self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                    return Err("missing fraction digits".into());
                }
                while self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                    self.i += 1;
                }
            }
            if matches!(self.b.get(self.i), Some(b'e' | b'E')) {
                self.i += 1;
                if matches!(self.b.get(self.i), Some(b'+' | b'-')) {
                    self.i += 1;
                }
                if !self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                    return Err("missing exponent digits".into());
                }
                while self.b.get(self.i).is_some_and(u8::is_ascii_digit) {
                    self.i += 1;
                }
            }
            Ok(())
        }
        fn array(&mut self) -> Result<(), String> {
            self.i += 1;
            if self.peek() == Some(b']') {
                self.i += 1;
                return Ok(());
            }
            loop {
                self.value()?;
                match self.peek() {
                    Some(b',') => self.i += 1,
                    Some(b']') => {
                        self.i += 1;
                        return Ok(());
                    }
                    _ => return Err(format!("expected ',' or ']' at {}", self.i)),
                }
            }
        }
        fn object(&mut self) -> Result<(), String> {
            self.i += 1;
            if self.peek() == Some(b'}') {
                self.i += 1;
                return Ok(());
            }
            loop {
                if self.peek() != Some(b'"') {
                    return Err(format!("expected key string at {}", self.i));
                }
                self.string()?;
                if self.peek() != Some(b':') {
                    return Err(format!("expected ':' at {}", self.i));
                }
                self.i += 1;
                self.value()?;
                match self.peek() {
                    Some(b',') => self.i += 1,
                    Some(b'}') => {
                        self.i += 1;
                        return Ok(());
                    }
                    _ => return Err(format!("expected ',' or '}}' at {}", self.i)),
                }
            }
        }
    }
    let mut p = Parser {
        b: input.as_bytes(),
        i: 0,
    };
    p.value()?;
    p.ws();
    if p.i != p.b.len() {
        return Err(format!("trailing bytes at {}", p.i));
    }
    Ok(())
}

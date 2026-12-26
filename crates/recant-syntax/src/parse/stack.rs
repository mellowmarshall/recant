use super::PARSE_STACK;

const INLINE_PARSE_MAX_BYTES: usize = 1536;
const INLINE_MAX_DELIM_DEPTH: usize = 8;
const INLINE_MAX_UNARY: usize = 32;
const INLINE_MAX_OPS: usize = 160;
const INLINE_MAX_WORDS: usize = 96;
const INLINE_MAX_OPENS: usize = 24;

fn is_nesting_keyword(word: &[u8]) -> bool {
    matches!(
        word,
        b"if" | b"match" | b"with" | b"from" | b"local" | b"for"
    )
}

thread_local! {
    static ON_PARSE_STACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

struct ParseStackGuard(bool);

impl Drop for ParseStackGuard {
    fn drop(&mut self) {
        ON_PARSE_STACK.with(|flag| flag.set(self.0));
    }
}

pub(super) fn run_marked<T>(read: impl FnOnce() -> T) -> T {
    let prev = ON_PARSE_STACK.with(|flag| flag.replace(true));
    let _guard = ParseStackGuard(prev);
    read()
}

pub(crate) fn can_parse_inline(src: &str, has_file: bool) -> bool {
    if src.len() > INLINE_PARSE_MAX_BYTES {
        return false;
    }
    if has_file && src.contains("import") {
        return false;
    }
    let bytes = src.as_bytes();
    let mut depth = 0usize;
    let mut opens = 0usize;
    let mut max_depth = 0usize;
    let mut unary = 0usize;
    let mut ops = 0usize;
    let mut words = 0usize;
    let mut word_start = None;
    for (i, &b) in bytes.iter().enumerate() {
        if b.is_ascii_alphanumeric() || b == b'_' {
            if word_start.is_none() {
                words += 1;
                if words > INLINE_MAX_WORDS {
                    return false;
                }
                word_start = Some(i);
            }
            continue;
        }
        if let Some(start) = word_start.take()
            && is_nesting_keyword(&bytes[start..i])
        {
            opens += 1;
            if opens > INLINE_MAX_OPENS {
                return false;
            }
        }
        match b {
            b'(' | b'[' | b'{' => {
                opens += 1;
                if opens > INLINE_MAX_OPENS {
                    return false;
                }
                depth += 1;
                max_depth = max_depth.max(depth);
            }
            b')' | b']' | b'}' => {
                depth = depth.saturating_sub(1);
            }
            b'!' | b'~' | b'-' => {
                unary += 1;
                ops += 1;
            }
            b'<' => {
                opens += 1;
                if opens > INLINE_MAX_OPENS {
                    return false;
                }
                ops += 1;
            }
            b'+' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^' | b'>' | b'=' => {
                ops += 1;
            }
            _ => {}
        }
    }
    if let Some(start) = word_start
        && is_nesting_keyword(&bytes[start..])
    {
        opens += 1;
        if opens > INLINE_MAX_OPENS {
            return false;
        }
    }
    max_depth <= INLINE_MAX_DELIM_DEPTH && unary <= INLINE_MAX_UNARY && ops <= INLINE_MAX_OPS
}

pub(super) fn on_parse_stack<T: Send>(
    src: &str,
    has_file: bool,
    read: impl Fn() -> T + Send + Copy,
) -> T {
    recant_meter::charge(recant_meter::Unit::Parse, src.len() as u64);
    if ON_PARSE_STACK.with(std::cell::Cell::get) || can_parse_inline(src, has_file) {
        return read();
    }
    std::thread::scope(|s| {
        match std::thread::Builder::new()
            .stack_size(PARSE_STACK)
            .spawn_scoped(
                s,
                recant_meter::carry(crate::phases::carry(move || run_marked(read))),
            ) {
            Ok(h) => h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)),
            Err(_) => read(),
        }
    })
}

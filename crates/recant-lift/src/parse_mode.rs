//! How a reading of the parser (`crate::parse`) reads `i64` and `i128`.

/// How a reading reads `i64` and `i128`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Only values proven `< 2^32` with slice capacities (`crate::slice`).
    Plain,
    /// As low words (`crate::low64`).
    Low,
    /// As two words (`crate::two64`).
    Two,
    /// `i128` as four words (`crate::wide128`).
    Wide,
    /// `i128` as four words and `i64` as two (`crate::wide128_two`, #1011).
    WideTwo,
}

impl Mode {
    /// Whether `i64` values are read as two words.
    pub(crate) fn two64(self) -> bool {
        matches!(self, Mode::Two | Mode::WideTwo)
    }

    /// Whether `i128` values are read as four words.
    pub(crate) fn wide128(self) -> bool {
        matches!(self, Mode::Wide | Mode::WideTwo)
    }
}

use std::fmt;

#[doc = "A rejected packing operation or optical simulation."]
#[derive(Debug, PartialEq, Eq)]
pub enum PackingError {
    #[doc = "Invalid inputs or arithmetic in a linear program."]
    Invalid(String),
    #[doc = "The combined dyadic denominator does not fit in u128."]
    DenominatorOverflow,
    #[doc = "The indicated optical input or result is not finite."]
    NonFinite(&'static str),
}

impl fmt::Display for PackingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(message) => f.write_str(message),
            Self::DenominatorOverflow => f.write_str("denominator product overflow"),
            Self::NonFinite(name) => write!(f, "non-finite optical {name}"),
        }
    }
}

impl std::error::Error for PackingError {}

impl From<String> for PackingError {
    fn from(message: String) -> Self {
        Self::Invalid(message)
    }
}

impl From<PackingError> for String {
    fn from(error: PackingError) -> Self {
        error.to_string()
    }
}

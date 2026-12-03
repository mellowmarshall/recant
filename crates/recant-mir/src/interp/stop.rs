use std::fmt;

/// Why a run stopped (core.bend `Stop`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// A failed run-time check (R-CHK).
    Check,
    /// A failed `if` exit assertion or loop entry assertion.
    Assert,
    /// No fuel, or no iteration budget for a loop that must return to its
    /// top.
    Fuel,
    /// A memory address at or past `msize` (R-MEM).
    Mem,
    /// A read or write of a parked value, or a park or wake with the wrong
    /// flag (R-PARK).
    Parked,
    /// A `parkz` or `wakez` of a nonzero word (R-PARK).
    Null,
    /// The inverse of a `burn` (R-HORIZON).
    Horizon,
    #[doc = "The input stream is empty."]
    In,
}

impl Stop {
    /// core.bend's name for the reason.
    pub fn name(self) -> &'static str {
        match self {
            Stop::Check => "SCheck",
            Stop::Assert => "SAssert",
            Stop::Fuel => "SFuel",
            Stop::Mem => "SMem",
            Stop::Parked => "SParked",
            Stop::Null => "SNull",
            Stop::Horizon => "SHorizon",
            Stop::In => "SIn",
        }
    }
}

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

use super::Flag;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[doc = "The linear charge state of a store word during the static R-MIR walk."]
pub enum ChargeState {
    #[doc = "Available for regular reads and writes."]
    Live,
    #[doc = "Parked at the peak charge."]
    ParkedPeak,
    #[doc = "Parked in the zero state."]
    NullZero,
    #[doc = "Available for shared reads for the duration of this procedure."]
    Borrowed,
}

impl ChargeState {
    pub(super) fn parked(z: bool) -> Self {
        if z { Self::NullZero } else { Self::ParkedPeak }
    }

    pub(super) fn description(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::ParkedPeak => "parked",
            Self::NullZero => "parked NullZero",
            Self::Borrowed => "borrowed read-only",
        }
    }

    pub(super) fn flag(self) -> Flag {
        match self {
            Self::Live | Self::Borrowed => None,
            Self::ParkedPeak => Some(false),
            Self::NullZero => Some(true),
        }
    }
}

impl From<Flag> for ChargeState {
    fn from(flag: Flag) -> Self {
        flag.map_or(Self::Live, Self::parked)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Access {
    Idle,
    Read,
    Borrow,
    Write,
}

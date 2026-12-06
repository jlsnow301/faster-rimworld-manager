pub(crate) const APP_ID: u32 = 294100;
pub(crate) const RESPONSE_MARKER: &str = "RIMWORLD_WORKSHOP_RESULT ";

pub(crate) type Change = (u64, bool);
pub(crate) type Outcome = (u64, Result<(), String>);

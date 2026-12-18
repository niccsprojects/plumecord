pub const VOICE_MESSAGE: u64 = 1 << 13;

#[must_use]
pub const fn is_voice_message(flags: u64) -> bool {
    flags & VOICE_MESSAGE != 0
}

//! Versioned policy blob exchanged with the user-mode service.
//!
//! This module is deliberately free of WDK calls so it can be unit-tested on the
//! host (`cargo test` inside this crate) and mirrored by the service. It is
//! plain data with an explicit layout: no pointers, no padding surprises.

/// Bumped whenever the layout below changes. A driver that sees an unknown
/// version must reject the request instead of guessing.
pub const POLICY_VERSION: u16 = 1;

/// Maximum number of rules in one policy update.
pub const MAX_RULES: usize = 32;

/// A single classroom rule.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Rule {
    /// `RuleKind` discriminant; validated on the way in.
    pub kind: u16,
    /// Bit flags whose meaning depends on `kind` (reserved: 0 today).
    pub flags: u16,
    /// Rule-specific value: a process hash prefix, a port, a time window, …
    pub value: u32,
    /// Reserved for future use; must be zero.
    pub reserved: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum RuleKind {
    /// Deny launching a process whose image hash matches `value`.
    DenyProcess = 1,
    /// Deny outbound traffic to the given port.
    DenyPort = 2,
    /// Session must stay locked (no interactive input).
    LockInput = 3,
}

impl RuleKind {
    pub fn from_u16(value: u16) -> Option<Self> {
        match value {
            1 => Some(Self::DenyProcess),
            2 => Some(Self::DenyPort),
            3 => Some(Self::LockInput),
            _ => None,
        }
    }
}

/// The whole policy. `size` lets the driver reject truncated buffers even when
/// the caller lies about `InputBufferLength`.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct PolicyBlob {
    pub version: u16,
    pub size: u16,
    /// Non-zero while a lesson is running.
    pub active: u32,
    pub rule_count: u32,
    pub rules: [Rule; MAX_RULES],
}

impl PolicyBlob {
    pub const SIZE: usize = core::mem::size_of::<Self>();

    pub const fn empty() -> Self {
        Self {
            version: POLICY_VERSION,
            size: Self::SIZE as u16,
            active: 0,
            rule_count: 0,
            rules: [Rule {
                kind: 0,
                flags: 0,
                value: 0,
                reserved: 0,
            }; MAX_RULES],
        }
    }
}

/// Why a blob was refused. Returned as a status code to the caller; never
/// logged with buffer contents (it may contain institution policy).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PolicyError {
    TooShort,
    SizeMismatch,
    BadVersion,
    TooManyRules,
    UnknownRuleKind,
    ReservedNotZero,
}

/// Validate an incoming blob. Pure function: same input, same output, no I/O.
///
/// The caller has already copied the buffer into kernel memory and checked
/// `InputBufferLength`; this function re-checks the *contents*.
pub fn validate(blob: &PolicyBlob, input_len: usize) -> Result<(), PolicyError> {
    if input_len < PolicyBlob::SIZE {
        return Err(PolicyError::TooShort);
    }
    if blob.size as usize != PolicyBlob::SIZE {
        return Err(PolicyError::SizeMismatch);
    }
    if blob.version != POLICY_VERSION {
        return Err(PolicyError::BadVersion);
    }
    if blob.rule_count as usize > MAX_RULES {
        return Err(PolicyError::TooManyRules);
    }
    for rule in blob.rules.iter().take(blob.rule_count as usize) {
        if RuleKind::from_u16(rule.kind).is_none() {
            return Err(PolicyError::UnknownRuleKind);
        }
        if rule.reserved != 0 {
            return Err(PolicyError::ReservedNotZero);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_policy_is_valid() {
        let blob = PolicyBlob::empty();
        assert_eq!(validate(&blob, PolicyBlob::SIZE), Ok(()));
    }

    #[test]
    fn short_buffer_is_refused() {
        let blob = PolicyBlob::empty();
        assert_eq!(validate(&blob, PolicyBlob::SIZE - 1), Err(PolicyError::TooShort));
    }

    #[test]
    fn wrong_version_is_refused() {
        let mut blob = PolicyBlob::empty();
        blob.version = POLICY_VERSION + 1;
        assert_eq!(validate(&blob, PolicyBlob::SIZE), Err(PolicyError::BadVersion));
    }

    #[test]
    fn unknown_rule_kind_is_refused() {
        let mut blob = PolicyBlob::empty();
        blob.rule_count = 1;
        blob.rules[0].kind = 999;
        assert_eq!(
            validate(&blob, PolicyBlob::SIZE),
            Err(PolicyError::UnknownRuleKind)
        );
    }
}

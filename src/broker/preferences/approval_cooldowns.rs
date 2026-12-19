use super::approval_cooldown_seconds::ApprovalCooldownSeconds;

/// Configured button cooldown durations for the native approval dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApprovalCooldowns {
    pub approve: ApprovalCooldownSeconds,
    pub deny: ApprovalCooldownSeconds,
}

impl Default for ApprovalCooldowns {
    fn default() -> Self {
        Self {
            approve: ApprovalCooldownSeconds::default_approve(),
            deny: ApprovalCooldownSeconds::default_deny(),
        }
    }
}

impl ApprovalCooldowns {
    #[must_use]
    pub const fn approve_seconds(self) -> u64 {
        self.approve.get()
    }

    #[must_use]
    pub const fn deny_seconds(self) -> u64 {
        self.deny.get()
    }

    #[must_use]
    pub const fn approve_micros(self) -> u64 {
        self.approve.as_micros()
    }

    #[must_use]
    pub const fn deny_micros(self) -> u64 {
        self.deny.as_micros()
    }
}

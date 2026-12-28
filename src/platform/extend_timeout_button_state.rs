/// Interaction state of the top-right `+30s` approval timeout extension pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExtendTimeoutButtonState {
    Disabled,
    Idle,
    Hovered,
    Pressed,
}

impl ExtendTimeoutButtonState {
    #[must_use]
    pub const fn is_enabled(self) -> bool {
        !matches!(self, Self::Disabled)
    }

    #[must_use]
    pub const fn is_hovered(self) -> bool {
        matches!(self, Self::Hovered)
    }

    #[must_use]
    pub const fn is_pressed(self) -> bool {
        matches!(self, Self::Pressed)
    }

    /// Enable or disable the pill while preserving idle/hover/press state when remaining enabled.
    pub fn set_enabled(&mut self, enabled: bool) {
        if !enabled {
            *self = Self::Disabled;
        } else if matches!(self, Self::Disabled) {
            *self = Self::Idle;
        }
    }

    /// Update pointer hover state without clobbering an active press or disabled state.
    /// Returns whether the visual state changed.
    pub fn set_hovered(&mut self, hovered: bool) -> bool {
        let next = match *self {
            Self::Disabled => Self::Disabled,
            Self::Pressed => Self::Pressed,
            Self::Idle | Self::Hovered => {
                if hovered {
                    Self::Hovered
                } else {
                    Self::Idle
                }
            }
        };
        let changed = *self != next;
        *self = next;
        changed
    }

    /// Clear transient pointer hover/press states while preserving enabled vs disabled.
    /// Returns whether the visual state changed.
    pub fn clear_pointer(&mut self) -> bool {
        let next = match *self {
            Self::Disabled => Self::Disabled,
            Self::Idle | Self::Hovered | Self::Pressed => Self::Idle,
        };
        let changed = *self != next;
        *self = next;
        changed
    }
}

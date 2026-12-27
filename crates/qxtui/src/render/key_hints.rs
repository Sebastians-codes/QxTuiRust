//! Shortcuts written beside menu items.

/// How a shortcut is shown: as the app wrote it, or as key caps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyHintStyle {
    #[default]
    Text,
    Caps,
}

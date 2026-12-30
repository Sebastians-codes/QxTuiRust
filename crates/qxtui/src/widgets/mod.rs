//! The widgets the library brings, and what they are built from.

use crate::core::canvas::{Canvas, Part, PartState};
use crate::render::frame::BoxStyle;
use crate::render::{Cell, width};
use crate::{Color, Rect};

mod button;
mod container;
mod divider;
mod finder;
mod key_guide;
mod label;
pub mod line_edit;
mod menu_bar;
mod modal;
mod panel;
mod picker;
mod prompt;
mod segments;
mod settings;
mod spinner;
mod split;
mod tab_strip;
pub mod text_field;
pub mod tree_view;
pub mod vscroll;

pub use button::{button_width, paint_button};
pub use container::Container;
pub use divider::{Divider, DividerEvent};
pub use finder::{Finder, FinderEvent, FinderFeed, FinderItem, FinderPreview, FinderSink};
pub use key_guide::{KeyEntry, KeyGuide};
pub use label::{Label, LabelLook, LabelText, LiveLabel};
pub use menu_bar::{BarButton, BarEvent, Menu, MenuBar};
pub use modal::{Backdrop, Modal, ModalEvent};
pub use panel::{CollapseDirection, Panel, PanelEvent, PanelFrame};
pub use picker::{Picker, PickerEvent};
pub use prompt::{Prompt, PromptEvent};
pub use segments::{Segments, SegmentsEvent, Strip};
pub use settings::{Setting, SettingsEvent, SettingsSection, SettingsView};
pub use spinner::Spinner;
pub use split::{Split, SplitEvent};
pub use tab_strip::{TabDrag, TabStrip, TabsEvent};
pub use text_field::{Suggestion, TextEvent, TextField};
pub use tree_view::{TreeEvent, TreeItem, TreeView};

/// What a title or a line counts for in the size of an overlay's box: its columns, or as the
/// original has it, its UTF-16 units.
fn extent(text: &str, original: bool) -> i32 {
    if original {
        i32::try_from(text.encode_utf16().count()).unwrap_or(i32::MAX)
    } else {
        width::of_text(text)
    }
}

/// An overlay's box: its ground, a rounded border and the title in it, which is drawn from the
/// column `at` of the box.
fn card(canvas: &mut Canvas<'_>, b: Rect, (title, at): (&str, i32), border: Color) {
    let theme = canvas.theme();
    let (text, panel, ink) = (theme.text, theme.panel_bg, theme.title);
    // before the cells are filled: the box under the band is the overlay's own
    if !title.is_empty() && b.h > 2 {
        let band = Part::TitleBar(theme.overlay_ground());
        canvas.part(band, b, PartState::default());
    }
    for y in b.y..b.bottom() {
        for x in b.x..b.right() {
            if let Some(cell) = canvas.cell(x, y) {
                *cell = Cell::new(' ', text, panel);
            }
        }
    }
    canvas.frame_clipped(b, &BoxStyle::ROUNDED, Some(border), Some((title, at)), Some(ink));
}

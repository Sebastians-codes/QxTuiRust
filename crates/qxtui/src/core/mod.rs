//! The app, its widgets and their looks.

pub mod canvas;
pub mod clipboard;
pub mod jobs;
pub mod keyboard;
pub mod keymap;
pub mod markdown;
pub mod notify;
mod pictures;
pub mod post;
pub mod theme;
mod ui;
pub mod watch;
mod widget;

pub use jobs::Cancel;
pub use pictures::{Graphics, Picture, PictureId};
pub(crate) use ui::BarAsk;
pub(crate) use ui::FocusHeld;
pub use ui::{
    App, AppHost, ContextMenu, Drag, DragData, DragLook, DragPicture, DropEffect, Ended, FileDrag,
    HostSender, Id, Lift, MenuItem, MenuPicked, Offer, Overlay, OverlayKind, OverlaySettings,
    PaintDrag, Resizable, Sender, TimerId, Toast, ToastKind, ToastPlacement, Ui, ViewId, WidgetId,
};
pub use widget::{Cx, Flags, Node, Place, Styled, Tree, View, Widget};

//! The app, its widgets and their looks.

pub mod canvas;
pub mod clipboard;
pub mod jobs;
pub mod keyboard;
pub mod markdown;
pub mod notify;
pub mod post;
pub mod theme;
mod ui;
pub mod watch;
mod widget;

pub(crate) use ui::BarAsk;
pub use ui::{
    App, AppHost, ContextMenu, Drag, DragData, DropEffect, Ended, HostSender, Id, Lift, MenuItem,
    Overlay, OverlaySettings, Resizable, Sender, TimerId, Ui, ViewId, WidgetId,
};
pub use widget::{Cx, Flags, Node, Place, Styled, Tree, View, Widget};

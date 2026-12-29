//! Holds other widgets and paints nothing.

use crate::core::canvas::Canvas;
use crate::core::{App, Flags, Node, Styled, View, Widget};
use crate::layout::Direction;

/// A panel, a group, a row of controls: what its children are laid out in.
#[derive(Clone, Copy, Debug, Default)]
pub struct Container;

impl Container {
    /// Its children side by side.
    pub fn row() -> Node<Self> {
        Container.styled(|s| s.direction = Direction::Row)
    }

    /// Its children one under the other.
    pub fn column() -> Node<Self> {
        Container.styled(|s| s.direction = Direction::Column)
    }
}

impl Styled for Container {}

impl<A: App> Widget<A> for Container {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { as_painted: true, ..Flags::default() }
    }

    fn paint(&mut self, _cx: &View<'_, A>, _canvas: &mut Canvas<'_>) {}
}

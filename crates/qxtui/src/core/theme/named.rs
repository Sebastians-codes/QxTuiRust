use std::collections::BTreeMap;

use crate::color::Color;
use crate::text::syntax::TokenKind;

/// Colours set by name: those of the token kinds, and an app's own. The kinds' are in a table,
/// as every piece of code painted asks for one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedColors {
    kinds: [Option<Color>; TokenKind::ALL.len()],
    own: BTreeMap<String, Color>,
}

impl NamedColors {
    pub const NONE: NamedColors =
        NamedColors { kinds: [None; TokenKind::ALL.len()], own: BTreeMap::new() };

    #[inline(always)]
    pub fn kind(&self, kind: TokenKind) -> Option<Color> {
        self.kinds[kind as usize]
    }

    pub fn get(&self, name: &str) -> Option<Color> {
        match TokenKind::of_role(name) {
            Some(kind) => self.kind(kind),
            None => self.own.get(name).copied(),
        }
    }

    pub fn set(&mut self, name: &str, color: Color) {
        match TokenKind::of_role(name) {
            Some(kind) => self.kinds[kind as usize] = Some(color),
            None => _ = self.own.insert(name.to_owned(), color),
        }
    }

    pub fn remove(&mut self, name: &str) {
        match TokenKind::of_role(name) {
            Some(kind) => self.kinds[kind as usize] = None,
            None => _ = self.own.remove(name),
        }
    }

    /// Every name with its colour, the kinds of tokens first.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Color)> {
        let kinds = TokenKind::ALL.iter().filter_map(|&k| Some((k.role(), self.kind(k)?)));
        kinds.chain(self.own.iter().map(|(name, &color)| (name.as_str(), color)))
    }
}

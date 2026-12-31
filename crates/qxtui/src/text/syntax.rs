//! Highlighting: the kinds of tokens and their colours, languages, and the reading of lines.

mod guess;
mod highlight;
mod language;
mod lines;
mod patterns;
#[cfg(test)]
mod reading_tests;
mod words;

pub use guess::{for_written, guess};
pub use highlight::{Highlighter, START, Token, embedded_in, highlight, tokenize};
pub use language::{
    Block, Interpolation, Language, Matcher, Mode, Rule, Scanner, c_like, for_name, for_path,
    for_path_or_name, name_for_path, register, registered, unregister, word_set,
};
pub use lines::{Precomputed, REACH, SyntaxLines};
pub use words::{WordHasher, Words};

use std::borrow::Cow;

use crate::color::Color;
use crate::render::Style;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    /// What lies between tokens.
    Text,
    Keyword,
    Function,
    String,
    Number,
    Comment,
    Type,
    Constant,
    Directive,
    /// A member after `.`, a JSON, YAML or TOML key, a CSS property.
    Property,
    /// `\n`, `{{`, and the delimiters around an interpolated expression.
    Escape,
    /// `<tag>` in markup.
    Tag,
    /// `name=` inside a tag.
    Attribute,
    /// `$VAR`, `@ivar`, a shell `NAME=` assignment, a YAML anchor.
    Variable,
    /// A Markdown heading.
    Heading,
    /// A run of operator characters.
    Operator,
    /// One bracket, comma or semicolon.
    Punctuation,
    /// A comment that documents.
    DocComment,
    /// TODO, FIXME, NOTE and their kin inside a comment.
    Marker,
    /// A URL inside a comment or a string.
    Link,
    /// A `+` line of a diff.
    Inserted,
    /// A `-` line of a diff.
    Deleted,
    /// A keyword that branches or loops.
    Control,
    /// A keyword that leaves the flow or catches what leaves it.
    Jump,
}

impl TokenKind {
    pub const ALL: [TokenKind; 24] = [
        Self::Text,
        Self::Keyword,
        Self::Function,
        Self::String,
        Self::Number,
        Self::Comment,
        Self::Type,
        Self::Constant,
        Self::Directive,
        Self::Property,
        Self::Escape,
        Self::Tag,
        Self::Attribute,
        Self::Variable,
        Self::Heading,
        Self::Operator,
        Self::Punctuation,
        Self::DocComment,
        Self::Marker,
        Self::Link,
        Self::Inserted,
        Self::Deleted,
        Self::Control,
        Self::Jump,
    ];

    /// The name a theme gives this kind's colour.
    pub const fn role(self) -> &'static str {
        match self {
            Self::Text => "syntax.text",
            Self::Keyword => "syntax.keyword",
            Self::Function => "syntax.function",
            Self::String => "syntax.string",
            Self::Number => "syntax.number",
            Self::Comment => "syntax.comment",
            Self::Type => "syntax.type",
            Self::Constant => "syntax.constant",
            Self::Directive => "syntax.directive",
            Self::Property => "syntax.property",
            Self::Escape => "syntax.escape",
            Self::Tag => "syntax.tag",
            Self::Attribute => "syntax.attribute",
            Self::Variable => "syntax.variable",
            Self::Heading => "syntax.heading",
            Self::Operator => "syntax.operator",
            Self::Punctuation => "syntax.punctuation",
            Self::DocComment => "syntax.doc",
            Self::Marker => "syntax.marker",
            Self::Link => "syntax.link",
            Self::Inserted => "syntax.inserted",
            Self::Deleted => "syntax.deleted",
            Self::Control => "syntax.control",
            Self::Jump => "syntax.jump",
        }
    }

    /// The kind whose colour a theme gives this name.
    pub fn of_role(name: &str) -> Option<TokenKind> {
        name.strip_prefix("syntax.")?;
        Self::ALL.into_iter().find(|kind| kind.role() == name)
    }

    /// Whether a kind is painted bold.
    pub const fn bold(self) -> bool {
        matches!(self, Self::Heading | Self::Marker)
    }
}

/// The colours code is painted in. An unset one is taken from a related kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxColors {
    pub keyword: Color,
    pub function: Color,
    pub string: Color,
    pub number: Color,
    pub comment: Color,
    pub type_name: Color,
    pub property: Color,
    pub variable: Color,
    /// Unset: the number's.
    pub constant: Option<Color>,
    /// Unset: the keyword's.
    pub directive: Option<Color>,
    /// Unset: the keyword's.
    pub escape: Option<Color>,
    /// Unset: the keyword's.
    pub tag: Option<Color>,
    /// Unset: the property's.
    pub attribute: Option<Color>,
    /// Unset: the keyword's.
    pub heading: Option<Color>,
    /// Unset: the text's.
    pub operator: Option<Color>,
    /// Unset: the text's.
    pub punctuation: Option<Color>,
    /// Unset: the comment's.
    pub doc_comment: Option<Color>,
    /// Unset: the variable's.
    pub marker: Option<Color>,
    /// Unset: the function's.
    pub link: Option<Color>,
    /// Unset: the theme's success colour.
    pub inserted: Option<Color>,
    /// Unset: the theme's danger colour.
    pub deleted: Option<Color>,
    /// Unset: the keyword's.
    pub control: Option<Color>,
    /// Unset: the control keywords'.
    pub jump: Option<Color>,
    /// The colours brackets take by depth. Empty: variable, keyword, type and function.
    pub brackets: Cow<'static, [Color]>,
    pub italic_comments: bool,
}

impl SyntaxColors {
    /// Keyword, function, string, number, comment, type, property and variable, in that order, the colours of brackets, and nothing else set.
    pub const fn new(colors: [Color; 8], brackets: &'static [Color]) -> Self {
        let [keyword, function, string, number, comment, type_name, property, variable] = colors;
        Self {
            keyword,
            function,
            string,
            number,
            comment,
            type_name,
            property,
            variable,
            constant: None,
            directive: None,
            escape: None,
            tag: None,
            attribute: None,
            heading: None,
            operator: None,
            punctuation: None,
            doc_comment: None,
            marker: None,
            link: None,
            inserted: None,
            deleted: None,
            control: None,
            jump: None,
            brackets: Cow::Borrowed(brackets),
            italic_comments: false,
        }
    }

    /// The colour of a kind; none where the theme's own roles decide.
    pub fn of(&self, kind: TokenKind) -> Option<Color> {
        use TokenKind as K;
        match kind {
            K::Text => None,
            K::Keyword => Some(self.keyword),
            K::Function => Some(self.function),
            K::String => Some(self.string),
            K::Number => Some(self.number),
            K::Comment => Some(self.comment),
            K::Type => Some(self.type_name),
            K::Property => Some(self.property),
            K::Variable => Some(self.variable),
            K::Constant => Some(self.constant.unwrap_or(self.number)),
            K::Directive => Some(self.directive.unwrap_or(self.keyword)),
            K::Escape => Some(self.escape.unwrap_or(self.keyword)),
            K::Tag => Some(self.tag.unwrap_or(self.keyword)),
            K::Attribute => Some(self.attribute.unwrap_or(self.property)),
            K::Heading => Some(self.heading.unwrap_or(self.keyword)),
            K::Operator => self.operator,
            K::Punctuation => self.punctuation,
            K::DocComment => Some(self.doc_comment.unwrap_or(self.comment)),
            K::Marker => Some(self.marker.unwrap_or(self.variable)),
            K::Link => Some(self.link.unwrap_or(self.function)),
            K::Inserted => self.inserted,
            K::Deleted => self.deleted,
            K::Control => Some(self.control.unwrap_or(self.keyword)),
            K::Jump => Some(self.jump.or(self.control).unwrap_or(self.keyword)),
        }
    }

    /// The colour of a bracket nested `depth` deep.
    pub fn bracket(&self, depth: i32) -> Color {
        if !self.brackets.is_empty() {
            let len = self.brackets.len() as i64;
            return self.brackets[i64::from(depth).rem_euclid(len) as usize];
        }
        match depth.rem_euclid(4) {
            0 => self.variable,
            1 => self.keyword,
            2 => self.type_name,
            _ => self.function,
        }
    }

    /// How a kind is painted besides its colour.
    pub fn style(&self, kind: TokenKind) -> Style {
        match kind {
            TokenKind::Link => Style::UNDERLINE,
            TokenKind::Comment | TokenKind::DocComment if self.italic_comments => Style::ITALIC,
            _ => Style::NONE,
        }
    }
}

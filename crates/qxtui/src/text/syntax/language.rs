//! What a language is, the ones that come with the toolkit, and the lookup by name.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

use super::TokenKind::{self, Comment, String as Text};
use super::Words;
use super::highlight::Token;
use crate::text::chars::to_lower;

/// A construct that can span lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub open: String,
    pub close: String,
    pub kind: TokenKind,
}

impl Block {
    pub fn new(open: &str, close: &str, kind: TokenKind) -> Self {
        Self { open: open.into(), close: close.into(), kind }
    }
}

/// Where a string holds code: after one of `prefix`'s characters before the quote (empty: every
/// string with that quote), `open` … `close` in a `quote` string is an expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interpolation {
    pub quote: char,
    pub prefix: String,
    pub open: String,
    pub close: String,
}

impl Interpolation {
    pub fn new(quote: char, prefix: &str, open: &str, close: &str) -> Self {
        Self { quote, prefix: prefix.into(), open: open.into(), close: close.into() }
    }
}

/// How a language's lines are read: as code, or by a dedicated reader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Code,
    Markup,
    Json,
    Yaml,
    Toml,
    Markdown,
    Css,
    Diff,
}

/// Looks through a line from a byte offset on and adds the spans to colour, in order.
pub type Matcher = dyn Fn(&str, usize, &mut Vec<Range<usize>>) + Send + Sync;

/// A rule of an application's own: what its matcher finds on a line is a token of `kind`,
/// replacing what was there. How it matches (a regular expression, case or not) is its business.
#[derive(Clone)]
pub struct Rule {
    pub kind: TokenKind,
    /// Also colour inside comments and strings; off, a rule for code leaves them alone.
    pub inside_text: bool,
    /// Spans that are empty, or do not lie on character boundaries, are passed over.
    pub find: Arc<Matcher>,
}

/// A reader of an application's own for a whole line, instead of the built-in one. It adds its
/// tokens to the list (any order, no overlaps) and keeps what carries to the next line in the
/// state, which starts at [`START`](super::START).
pub type Scanner = dyn Fn(&str, usize, &mut i32, &mut Vec<Token>) + Send + Sync;

/// A language: what the highlighter needs to know of it.
#[derive(Clone, Default)]
pub struct Language {
    pub line_comments: Vec<String>,
    pub blocks: Vec<Block>,
    pub quotes: String,
    pub keywords: Words,
    /// A word right before `(` is a function. Off where that is prose or data.
    pub has_calls: bool,
    /// Prefixes that start a preprocessor or decorator token (`#if`, `@app.route`).
    pub directive_chars: String,
    pub mode: Mode,
    /// `x.Name`: the name is a member (a property, or a call before `(`).
    pub members: bool,
    /// Type names that look like plain words (`i32`, `string`).
    pub types: Words,
    /// Keywords that name what follows: `fn main`, `def run`.
    pub definers: Words,
    pub interpolations: Vec<Interpolation>,
    /// Characters that can sit right before a quote and belong to the string: `f"…"`, `@"…"`.
    pub string_prefixes: String,
    /// `@"…"` strings: no backslash escapes, `""` is a quote.
    pub verbatim: bool,
    /// Characters that start a variable: `$VAR`, `@ivar`.
    pub variable_prefixes: String,
    /// `$name` inside double-quoted strings is a variable.
    pub string_variables: bool,
    /// `'a` is a lifetime unless it closes like a character.
    pub lifetimes: bool,
    /// `name!(` is a macro call.
    pub macros: bool,
    /// `:name` is a symbol.
    pub symbols: bool,
    /// `NAME=` at the start of a command is an assignment.
    pub assignments: bool,
    /// Keywords match in any case; the sets hold them in lower case.
    pub case_insensitive: bool,
    /// Runs of `+ - * / = < > ! & |` … are operators. Off where they are mostly something else.
    pub operators: bool,
    /// Line comments that document.
    pub doc_comments: Vec<String>,
    /// The keywords that branch or loop. None: those of most languages.
    pub control: Option<Words>,
    /// The keywords that leave the flow or catch what leaves it. None: those of most languages.
    pub jump: Option<Words>,
    /// Applied after the language's reading of a line, in order.
    pub rules: Vec<Rule>,
    pub scanner: Option<Arc<Scanner>>,
}

/// The branching and looping keywords of most languages.
pub(super) fn is_control_word(word: &str) -> bool {
    matches!(
        word,
        "if" | "else"
            | "elif"
            | "elsif"
            | "unless"
            | "then"
            | "fi"
            | "switch"
            | "case"
            | "esac"
            | "default"
            | "when"
            | "match"
            | "for"
            | "foreach"
            | "while"
            | "do"
            | "done"
            | "loop"
            | "until"
    )
}

/// The jumping and catching keywords of most languages.
pub(super) fn is_jump_word(word: &str) -> bool {
    matches!(
        word,
        "return"
            | "break"
            | "continue"
            | "goto"
            | "yield"
            | "await"
            | "defer"
            | "throw"
            | "throws"
            | "raise"
            | "try"
            | "catch"
            | "except"
            | "finally"
            | "rescue"
            | "ensure"
            | "retry"
    )
}

/// A set of words from a blank-separated list.
pub fn word_set(words: &str) -> Words {
    words.split(' ').filter(|w| !w.is_empty()).map(String::from).collect()
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|&s| s.into()).collect()
}

fn c_comment() -> Block {
    Block::new("/*", "*/", Comment)
}

fn holes(quote: char, prefix: &str, open: &str, close: &str) -> Vec<Interpolation> {
    vec![Interpolation::new(quote, prefix, open, close)]
}

fn c_like_with(keywords: &str, quotes: &str) -> Language {
    Language {
        line_comments: strings(&["//"]),
        blocks: vec![c_comment()],
        quotes: quotes.into(),
        keywords: word_set(keywords),
        has_calls: true,
        members: true,
        operators: true,
        doc_comments: strings(&["///", "//!"]),
        ..Language::default()
    }
}

/// A language that reads like C: `//` and `/* */` comments, calls, members. The starting point
/// for most languages of an application's own.
pub fn c_like(keywords: &str) -> Language {
    c_like_with(keywords, "\"'")
}

/// A language of line comments, block constructs and quotes, with nothing else set.
fn plain(line_comments: &[&str], blocks: Vec<Block>, quotes: &str, keywords: &str) -> Language {
    Language {
        line_comments: strings(line_comments),
        blocks,
        quotes: quotes.into(),
        keywords: word_set(keywords),
        ..Language::default()
    }
}

macro_rules! languages {
    ($($name:ident = $language:expr;)*) => {
        $(pub(super) static $name: LazyLock<Arc<Language>> = LazyLock::new(|| Arc::new($language));)*
    };
}

languages! {
    CSHARP = Language {
        directive_chars: "#".into(),
        // raw strings first: """ must not read as an empty string and a quote
        blocks: vec![Block::new("\"\"\"", "\"\"\"", Text), c_comment()],
        interpolations: holes('"', "$", "{", "}"),
        string_prefixes: "$@".into(),
        verbatim: true,
        ..c_like(
            "abstract and as async await base bool break byte case catch char checked class const continue decimal \
             default delegate do double else enum event explicit extern false file finally fixed float for foreach \
             get global goto if implicit in init int interface internal is lock long nameof namespace new not null \
             object operator or out override params partial private protected public readonly record ref required return sbyte \
             sealed set short sizeof stackalloc static string struct switch this throw true try typeof uint ulong \
             unchecked unsafe ushort using var virtual void volatile when where while with yield value")
    };
    C = Language {
        directive_chars: "#".into(),
        types: word_set(
            "bool char double float int long short void size_t ssize_t ptrdiff_t int8_t int16_t \
             int32_t int64_t uint8_t uint16_t uint32_t uint64_t uintptr_t intptr_t wchar_t char8_t char16_t \
             char32_t FILE std string vector map"),
        ..c_like(
            "alignas auto break case catch class const constexpr continue default delete do else \
             enum explicit extern false for friend goto if inline namespace new noexcept nullptr \
             operator override private protected public register return signed sizeof static struct switch \
             template this throw true try typedef typename union unsigned using virtual volatile while")
    };
    JAVASCRIPT = Language {
        directive_chars: "@".into(),
        interpolations: holes('`', "", "${", "}"),
        definers: word_set("function"),
        types: word_set("string number boolean any unknown never object bigint symbol"),
        ..c_like_with(
            "abstract as async await break case catch class const continue debugger declare default delete do else \
             enum export extends false finally for from function get if implements import in instanceof interface \
             keyof let namespace new null of private protected public readonly return satisfies set static super switch \
             this throw true try type typeof undefined var void while with yield", "\"'`")
    };
    GO = Language {
        definers: word_set("func"),
        types: word_set(
            "bool byte complex64 complex128 error float32 float64 int int8 int16 int32 int64 rune \
             string uint uint8 uint16 uint32 uint64 uintptr any comparable"),
        ..c_like_with(
            "break case chan const continue default defer else fallthrough false for func go goto if import \
             interface map nil package range return select struct switch true type var iota", "\"`'")
    };
    // ' opens lifetimes too, so it is no quote
    RUST = Language {
        definers: word_set("fn"),
        types: word_set("i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize f32 f64 bool char str"),
        lifetimes: true,
        macros: true,
        string_prefixes: "br".into(),
        directive_chars: "#".into(),
        ..c_like_with(
            "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match \
             mod move mut pub ref return self Self static struct super trait true type unsafe use where while", "\"")
    };
    JAVA = Language {
        directive_chars: "@".into(),
        ..c_like(
            "abstract assert boolean break byte case catch char class const continue default do double else enum \
             extends false final finally float for if implements import instanceof int interface long \
             native new null package permits private protected public record return sealed short static super switch \
             synchronized this throw throws transient true try var void volatile while yield")
    };
    PYTHON = Language {
        has_calls: true,
        directive_chars: "@".into(),
        operators: true,
        members: true,
        definers: word_set("def class"),
        types: word_set("int str float bool list dict set tuple bytes bytearray object complex frozenset"),
        string_prefixes: "fFrRbBuU".into(),
        interpolations: vec![Interpolation::new('"', "fF", "{", "}"), Interpolation::new('\'', "fF", "{", "}")],
        ..plain(
            &["#"], vec![Block::new("\"\"\"", "\"\"\"", Text), Block::new("'''", "'''", Text)], "\"'",
            "and as assert async await break case class continue def del elif else except False finally for from \
             global if import in is lambda match None nonlocal not or pass raise return True try while with yield \
             self cls")
    };
    SHELL = Language {
        has_calls: true,
        variable_prefixes: "$".into(),
        string_variables: true,
        assignments: true,
        definers: word_set("function"),
        ..plain(
            &["#"], vec![], "\"'",
            "case do done elif else esac exit export fi for function if in local readonly return then until while \
             source alias unset shift trap eval exec set declare")
    };
    DOCKERFILE = Language {
        keywords: word_set(
            "FROM RUN CMD COPY ADD ENV ARG WORKDIR EXPOSE ENTRYPOINT USER VOLUME LABEL HEALTHCHECK \
             SHELL ONBUILD STOPSIGNAL MAINTAINER AS"),
        ..(**SHELL).clone()
    };
    TOML = Language { mode: Mode::Toml, ..plain(&["#", ";"], vec![], "\"'", "true false") };
    YAML = Language { mode: Mode::Yaml, ..plain(&["#"], vec![], "\"'", "true false null yes no on off ~") };
    JSON = Language { mode: Mode::Json, ..plain(&[], vec![], "\"", "true false null") };
    JSONC = Language { line_comments: strings(&["//"]), blocks: vec![c_comment()], ..(**JSON).clone() };
    CSS = Language {
        mode: Mode::Css,
        directive_chars: "@".into(),
        ..plain(&[], vec![c_comment()], "\"'", "important")
    };
    XML = Language { mode: Mode::Markup, ..plain(&[], vec![Block::new("<!--", "-->", Comment)], "\"'", "") };
    RUBY = Language {
        has_calls: true,
        operators: true,
        members: true,
        definers: word_set("def"),
        interpolations: holes('"', "", "#{", "}"),
        variable_prefixes: "@$".into(),
        symbols: true,
        ..plain(
            &["#"], vec![Block::new("=begin", "=end", Comment)], "\"'",
            "alias and begin break case class def defined do else elsif end ensure false for if in module next nil not \
             or redo rescue retry return self super then true undef unless until when while yield require attr_reader \
             attr_accessor attr_writer private protected public")
    };
    PHP = Language {
        has_calls: true,
        operators: true,
        members: true,
        definers: word_set("function"),
        variable_prefixes: "$".into(),
        string_variables: true,
        case_insensitive: true,
        ..plain(
            &["//", "#"], vec![c_comment()], "\"'",
            "abstract and array as break callable case catch class clone const continue declare default do echo else \
             elseif empty enddeclare endfor endforeach endif endswitch endwhile enum extends final finally fn for \
             foreach function global goto if implements include instanceof insteadof interface isset list match \
             namespace new or print private protected public readonly require return static switch throw trait try \
             unset use var while xor yield true false null")
    };
    SQL = Language {
        has_calls: true,
        operators: true,
        case_insensitive: true,
        types: word_set(
            "int integer bigint smallint text varchar char boolean bool date timestamp timestamptz real \
             float double numeric decimal serial uuid json jsonb blob"),
        ..plain(
            &["--"], vec![c_comment()], "\"'",
            "select from where insert into values update set delete create table alter drop index view join inner left \
             right full outer on as and or not null primary key foreign references distinct order by group having \
             limit offset union all exists between like in is case when then else end asc desc \
             begin commit rollback transaction with recursive returning default unique check constraint cascade")
    };
    LUA = Language {
        has_calls: true,
        operators: true,
        members: true,
        definers: word_set("function"),
        ..plain(
            &["--"], vec![Block::new("--[[", "]]", Comment)], "\"'",
            "and break do else elseif end false for function goto if in local nil not or repeat return then true until while self")
    };
    ZIG = Language {
        directive_chars: "@".into(),
        definers: word_set("fn"),
        types: word_set(
            "i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize f16 f32 f64 bool void type anyerror \
             noreturn comptime_int comptime_float"),
        ..c_like(
            "align allowzero and anyframe anytype asm async await break callconv catch comptime const continue defer \
             else enum errdefer error export extern false fn for if inline linksection noalias null opaque or orelse \
             packed pub resume return struct suspend switch test threadlocal true try undefined union unreachable \
             usingnamespace var volatile while")
    };
    SWIFT = Language {
        directive_chars: "@".into(),
        definers: word_set("func"),
        interpolations: holes('"', "", "\\(", ")"),
        types: word_set("Int Double Float Bool String Character Void Any"),
        ..c_like(
            "actor as associatedtype async await break case catch class continue default defer deinit do else enum \
             extension fallthrough false fileprivate for func guard if import in init inout internal is let nil open \
             operator private protocol public repeat rethrows return self set some static struct subscript super switch \
             throw throws true try typealias var weak where while willSet didSet")
    };
    KOTLIN = Language {
        directive_chars: "@".into(),
        definers: word_set("fun"),
        interpolations: holes('"', "", "${", "}"),
        string_variables: true,
        ..c_like(
            "as break by catch class companion const continue crossinline data do else enum false finally for fun get \
             if import in init inline inner interface internal is lateinit noinline null object open operator out \
             override package private protected public reified return sealed set super suspend tailrec this throw true \
             try typealias val var vararg when where while")
    };
    HASKELL = Language {
        has_calls: true,
        operators: true,
        ..plain(
            &["--"], vec![Block::new("{-", "-}", Comment)], "\"",
            "case class data default deriving do else foreign if import in infix infixl infixr instance let module \
             newtype of then type where")
    };
    ELIXIR = Language {
        has_calls: true,
        directive_chars: "@".into(),
        operators: true,
        members: true,
        definers: word_set("def defp defmacro"),
        interpolations: holes('"', "", "#{", "}"),
        symbols: true,
        ..plain(
            &["#"], vec![], "\"'",
            "def defp defmodule defstruct defmacro do else end fn if in nil not or and case cond receive rescue try true \
             false when with raise throw import require alias use")
    };
    DART = Language {
        directive_chars: "@".into(),
        interpolations: vec![Interpolation::new('"', "", "${", "}"), Interpolation::new('\'', "", "${", "}")],
        string_variables: true,
        types: word_set("int double num bool String List Map Set Future Stream"),
        ..c_like(
            "abstract as assert async await break case catch class const continue covariant default deferred do dynamic \
             else enum export extends extension external factory false final finally for get if implements import in \
             interface is late library mixin new null on operator part required rethrow return set show static super \
             switch sync this throw true try typedef var void while with yield")
    };
    POWERSHELL = Language {
        has_calls: true,
        variable_prefixes: "$".into(),
        string_variables: true,
        case_insensitive: true,
        definers: word_set("function"),
        ..plain(
            &["#"], vec![Block::new("<#", "#>", Comment)], "\"'",
            "begin break catch class continue data define do dynamicparam else elseif end exit filter finally for \
             foreach from function if in param process return switch throw trap try until using var while")
    };
    ODIN = Language {
        directive_chars: "#@".into(),
        types: word_set(
            "int uint uintptr i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f16 f32 f64 bool b8 b16 b32 b64 byte rune \
             string cstring rawptr any typeid"),
        ..c_like_with(
            "asm auto_cast bit_set bit_field break case cast context continue defer distinct do dynamic else enum \
             fallthrough false for foreign if import in map matrix nil not_in or_break or_continue or_else or_return \
             package proc return struct switch transmute true union using when where", "\"'`")
    };
    MARKDOWN = Language {
        mode: Mode::Markdown,
        ..plain(&[], vec![Block::new("```", "```", Text), Block::new("~~~", "~~~", Text)], "", "")
    };
    DIFF = Language { mode: Mode::Diff, ..Language::default() };
    FSHARP = Language {
        has_calls: true,
        members: true,
        operators: true,
        doc_comments: strings(&["///"]),
        directive_chars: "#".into(),
        types: word_set("int string float bool unit list option seq array char byte decimal obj"),
        ..plain(
            &["//"], vec![Block::new("(*", "*)", Comment)], "\"",
            "abstract and as assert base begin class default delegate do done downcast downto elif else end exception \
             extern false finally for fun function if in inherit inline interface internal lazy let match member module \
             mutable namespace new not null of open or override private public rec return static struct then to true \
             try type upcast use val void when while with yield async task")
    };
    OCAML = Language {
        line_comments: vec![],
        doc_comments: vec![],
        directive_chars: String::new(),
        keywords: word_set(
            "and as assert begin class constraint do done downto else end exception external false for \
             fun function functor if in include inherit initializer lazy let match method module mutable new nonrec \
             object of open or private rec sig struct then to true try type val virtual when while with"),
        ..(**FSHARP).clone()
    };
    NIX = Language {
        members: true,
        operators: true,
        interpolations: holes('"', "", "${", "}"),
        ..plain(
            &["#"], vec![c_comment(), Block::new("''", "''", Text)], "\"",
            "assert else if in inherit let or rec then with true false null import builtins")
    };
    HCL = Language {
        has_calls: true,
        members: true,
        operators: true,
        interpolations: holes('"', "", "${", "}"),
        types: word_set("string number bool list map set object tuple any"),
        ..plain(
            &["#", "//"], vec![c_comment()], "\"",
            "resource data variable output locals module provider terraform backend for_each count depends_on \
             lifecycle dynamic for in if else true false null")
    };
    PROTO = Language {
        types: word_set(
            "double float int32 int64 uint32 uint64 sint32 sint64 fixed32 fixed64 sfixed32 sfixed64 \
             bool string bytes"),
        ..c_like(
            "syntax package import option message enum service rpc returns stream repeated optional required oneof \
             map reserved extend extensions to max public weak true false")
    };
    GRAPHQL = Language {
        has_calls: true,
        directive_chars: "@".into(),
        variable_prefixes: "$".into(),
        operators: true,
        types: word_set("Int Float String Boolean ID"),
        ..plain(
            &["#"], vec![Block::new("\"\"\"", "\"\"\"", Text)], "\"",
            "query mutation subscription fragment on type interface union enum input scalar schema extend directive \
             implements true false null")
    };
    R = Language {
        has_calls: true,
        operators: true,
        definers: word_set("function"),
        ..plain(
            &["#"], vec![], "\"'",
            "if else repeat while function for next break in TRUE FALSE NULL NA Inf NaN library require return")
    };
    JULIA = Language {
        has_calls: true,
        directive_chars: "@".into(),
        members: true,
        operators: true,
        symbols: true,
        definers: word_set("function macro"),
        interpolations: holes('"', "", "$(", ")"),
        types: word_set(
            "Int Int8 Int16 Int32 Int64 UInt8 UInt16 UInt32 UInt64 Float32 Float64 Bool String Char Any \
             Vector Matrix Array Dict Tuple Nothing"),
        ..plain(
            &["#"], vec![Block::new("#=", "=#", Comment), Block::new("\"\"\"", "\"\"\"", Text)], "\"",
            "abstract baremodule begin break catch const continue do else elseif end export false finally for function \
             global if import in isa let local macro module mutable primitive quote return struct true try type using \
             where while nothing missing")
    };
    PERL = Language {
        has_calls: true,
        variable_prefixes: "$@%".into(),
        string_variables: true,
        operators: true,
        definers: word_set("sub"),
        ..plain(
            &["#"], vec![Block::new("=pod", "=cut", Comment)], "\"'",
            "my our local sub package use require no if elsif else unless while until for foreach do last next redo \
             return and or not xor eq ne lt gt le ge cmp print die eval defined undef ref bless shift push pop")
    };
    NIM = Language {
        has_calls: true,
        members: true,
        operators: true,
        definers: word_set("proc func method iterator macro template"),
        doc_comments: strings(&["##"]),
        types: word_set(
            "int int8 int16 int32 int64 uint uint8 uint16 uint32 uint64 float float32 float64 bool char \
             string cstring seq array set"),
        ..plain(
            &["#"], vec![Block::new("#[", "]#", Comment), Block::new("\"\"\"", "\"\"\"", Text)], "\"",
            "addr and as asm bind block break case cast concept const continue converter defer discard distinct div do \
             elif else end enum except export finally for from func if import in include interface is isnot iterator \
             let macro method mixin mod nil not notin object of or out proc ptr raise ref return shl shr static \
             template try tuple type using var when while xor yield true false echo")
    };
    SCALA = Language {
        definers: word_set("def"),
        interpolations: holes('"', "sf", "${", "}"),
        string_prefixes: "sf".into(),
        types: word_set(
            "Int Long Double Float Boolean String Char Byte Short Unit Any AnyRef Nothing Option List \
             Map Set Seq Vector Array Future"),
        ..c_like(
            "abstract case catch class def do else enum export extends false final finally for forSome given if \
             implicit import lazy match new null object override package private protected return sealed super then \
             this throw trait true try type using val var while with yield")
    };
}

/// A language under a name. A built-in one is made when it is first asked for: making all of
/// them takes far longer than any one.
enum Entry {
    BuiltIn(&'static LazyLock<Arc<Language>>),
    Added(Arc<Language>),
}

impl Entry {
    fn language(&self) -> Arc<Language> {
        match self {
            Self::BuiltIn(language) => Arc::clone(language),
            Self::Added(language) => Arc::clone(language),
        }
    }
}

type Table = HashMap<String, Entry>;

struct Registry {
    by_extension: Table,
    by_file_name: Table,
}

/// Extensions and file names match in any case.
fn fold(name: &str) -> String {
    name.chars()
        .map(|c| {
            u16::try_from(u32::from(c))
                .ok()
                .and_then(|u| char::from_u32(u32::from(to_lower(u))))
                .unwrap_or(c)
        })
        .collect()
}

static REGISTRY: LazyLock<RwLock<Registry>> = LazyLock::new(|| {
    fn table(groups: &[(&str, &'static LazyLock<Arc<Language>>)]) -> Table {
        groups
            .iter()
            .flat_map(|&(names, language)| {
                names.split(' ').map(move |n| (fold(n), Entry::BuiltIn(language)))
            })
            .collect()
    }
    let by_extension = table(&[
        (".diff .patch", &DIFF),
        (".fs .fsx .fsi", &FSHARP),
        (".ml .mli", &OCAML),
        (".nix", &NIX),
        (".tf .tfvars .hcl", &HCL),
        (".proto", &PROTO),
        (".graphql .gql", &GRAPHQL),
        (".r", &R),
        (".jl", &JULIA),
        (".pl .pm", &PERL),
        (".nim", &NIM),
        (".sc .scala", &SCALA),
        (".cs .csx", &CSHARP),
        (".c .h .cc .cpp .cxx .hpp .hh .m", &C),
        (".js .jsx .mjs .cjs .ts .tsx .mts .cts", &JAVASCRIPT),
        (".go", &GO),
        (".rs", &RUST),
        (".java .groovy", &JAVA),
        (".kt .kts .gradle", &KOTLIN),
        (".py .pyi", &PYTHON),
        (".rb .rake .gemspec", &RUBY),
        (".php", &PHP),
        (".sql", &SQL),
        (".lua", &LUA),
        (".zig", &ZIG),
        (".odin", &ODIN),
        (".swift", &SWIFT),
        (".hs", &HASKELL),
        (".ex .exs", &ELIXIR),
        (".dart", &DART),
        (".ps1 .psm1", &POWERSHELL),
        (".sh .bash .zsh .fish .cmake", &SHELL),
        (".toml .ini .conf .cfg .service .desktop", &TOML),
        (".yml .yaml", &YAML),
        (".json", &JSON),
        (".jsonc .json5", &JSONC),
        (".css .scss .less", &CSS),
        (".md .markdown", &MARKDOWN),
        (
            ".xml .html .htm .svg .csproj .fsproj .props .targets .slnx .xaml .axaml .resx .nuspec .plist .vue .svelte",
            &XML,
        ),
    ]);
    let by_file_name = table(&[
        ("Dockerfile Containerfile", &DOCKERFILE),
        (
            "Makefile GNUmakefile justfile .gitignore .gitattributes .env .bashrc .zshrc .profile PKGBUILD CMakeLists.txt",
            &SHELL,
        ),
        ("Gemfile Rakefile Vagrantfile", &RUBY),
        (".editorconfig .gitconfig .gitmodules", &TOML),
    ]);
    RwLock::new(Registry { by_extension, by_file_name })
});

fn lookup<T>(f: impl FnOnce(&Registry) -> T) -> T {
    f(&REGISTRY.read().unwrap_or_else(PoisonError::into_inner))
}

/// The part of a path after its last `/`, and that part's extension with its dot.
fn name_and_extension(path: &str) -> (&str, &str) {
    let name = path.rsplit('/').next().unwrap_or(path);
    let extension = match name.rfind('.') {
        Some(at) if at + 1 < name.len() => &name[at..],
        _ => "",
    };
    (name, extension)
}

/// The language of a file, by its name or extension.
pub fn for_path(path: &str) -> Option<Arc<Language>> {
    let (name, extension) = name_and_extension(path.trim_end());
    let (name, extension) = (fold(name), fold(extension));
    lookup(|r| {
        r.by_file_name.get(&name).or_else(|| r.by_extension.get(&extension)).map(Entry::language)
    })
}

/// The language of a file path or name (`src/App.cs`, `Dockerfile`) or of a language's name
/// (`cs`, `python`): whichever it is.
pub fn for_path_or_name(path_or_name: &str) -> Option<Arc<Language>> {
    if path_or_name.trim().is_empty() {
        return None;
    }
    for_name(path_or_name)
        .or_else(|| path_or_name.contains(['.', '/']).then(|| for_path(path_or_name)).flatten())
}

/// The language by a short name: an extension with or without its dot, a file name, or a
/// common name (`csharp`, `rust`, `shell`).
pub fn for_name(name: &str) -> Option<Arc<Language>> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let folded = fold(name);
    let dotted = if folded.starts_with('.') { folded.clone() } else { format!(".{folded}") };
    let registered = lookup(|r| {
        r.by_file_name.get(&folded).or_else(|| r.by_extension.get(&dotted)).map(Entry::language)
    });
    if registered.is_some() {
        return registered;
    }
    let language = match folded.as_str() {
        "csharp" | "c#" => &CSHARP,
        "cpp" | "c++" => &C,
        "javascript" | "typescript" | "node" | "js" | "ts" => &JAVASCRIPT,
        "golang" => &GO,
        "rust" => &RUST,
        "java" => &JAVA,
        "kotlin" => &KOTLIN,
        "python" | "py" => &PYTHON,
        "ruby" => &RUBY,
        "bash" | "shell" | "zsh" | "sh" | "console" => &SHELL,
        "markdown" => &MARKDOWN,
        "html" | "xml" => &XML,
        "yaml" => &YAML,
        "dockerfile" => &DOCKERFILE,
        "powershell" => &POWERSHELL,
        "elixir" => &ELIXIR,
        "haskell" => &HASKELL,
        "diff" | "patch" => &DIFF,
        "fsharp" | "f#" => &FSHARP,
        "ocaml" => &OCAML,
        "terraform" => &HCL,
        "protobuf" => &PROTO,
        "julia" => &JULIA,
        "perl" => &PERL,
        "scala" => &SCALA,
        _ => return None,
    };
    Some(Arc::clone(language))
}

/// Adds a language, or replaces a built-in one: for an extension (`.tf`) or a whole file name
/// (`Jenkinsfile`).
pub fn register(extension_or_file_name: &str, language: Arc<Language>) {
    let key = fold(extension_or_file_name);
    let mut r = REGISTRY.write().unwrap_or_else(PoisonError::into_inner);
    let is_extension =
        key.starts_with('.') && !key[1..].contains('.') && !r.by_file_name.contains_key(&key);
    let table = if is_extension { &mut r.by_extension } else { &mut r.by_file_name };
    table.insert(key, Entry::Added(language));
}

/// The language registered for exactly this extension or file name, built in or added: what to
/// put back when another is taken away.
pub fn registered(extension_or_file_name: &str) -> Option<Arc<Language>> {
    let key = fold(extension_or_file_name);
    lookup(|r| r.by_extension.get(&key).or_else(|| r.by_file_name.get(&key)).map(Entry::language))
}

/// Takes the language away from an extension or file name. True when there was one.
pub fn unregister(extension_or_file_name: &str) -> bool {
    let key = fold(extension_or_file_name);
    let mut r = REGISTRY.write().unwrap_or_else(PoisonError::into_inner);
    let extension = r.by_extension.remove(&key).is_some();
    let file_name = r.by_file_name.remove(&key).is_some();
    extension || file_name
}

/// The short name of a file's language (`cs`, `py`, `Dockerfile`), empty when unknown: what
/// [`for_name`] takes back.
pub fn name_for_path(path: &str) -> String {
    if for_path(path).is_none() {
        return String::new();
    }
    let (name, extension) = name_and_extension(path.trim_end());
    if for_name(name).is_some() && (extension.is_empty() || extension == name) {
        name.into()
    } else {
        fold(extension.trim_start_matches('.'))
    }
}

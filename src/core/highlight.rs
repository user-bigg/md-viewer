use std::{collections::HashMap, ops::Range, sync::OnceLock};

use super::languages::{Grammar, Keys, LANGUAGES, Language, Quote};

const LONGEST_LINE: usize = 5_000;
const DEEPEST_NESTING: usize = 32;
const LONGEST_STYLE_VALUE: usize = 200;
const LITERAL_START: &str = "<![CDATA[";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Token {
    Comment,
    String,
    Number,
    Keyword,
    Type,
    Function,
    Key,
    Added,
    Removed,
}

pub type Tokens = Vec<(Range<usize>, Token)>;

#[derive(Clone, Copy, Debug)]
enum State {
    Code,
    Comment {
        depth: usize,
    },
    String {
        quote: usize,
    },
    RawString {
        hashes: usize,
    },
    Tag {
        embeds: Option<&'static str>,
    },
    TagString {
        quote: char,
        embeds: Option<&'static str>,
    },
    Embedded {
        tag: &'static str,
    },
    Literal,
    Block {
        indent: usize,
    },
}

struct Interpolation {
    quote: usize,
    braces: usize,
}

pub struct Lexer {
    language: &'static Language,
    words: &'static HashMap<&'static str, Token>,
    state: State,
    interpolations: Vec<Interpolation>,
    heredoc: Option<String>,
}

pub fn language(info: &str) -> Option<usize> {
    let name = info
        .trim_start_matches(['{', '.', ' '])
        .split([' ', '\t', ',', '{', '}', ':'])
        .next()?;
    LANGUAGES.iter().position(|language| {
        language
            .names
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name))
    })
}

pub fn name(language: usize) -> &'static str {
    LANGUAGES[language].names[0]
}

fn words(language: usize) -> &'static HashMap<&'static str, Token> {
    static WORDS: [OnceLock<HashMap<&str, Token>>; LANGUAGES.len()] =
        [const { OnceLock::new() }; LANGUAGES.len()];
    WORDS[language].get_or_init(|| {
        let language = &LANGUAGES[language];
        let groups = [
            (language.keywords, Token::Keyword),
            (language.types, Token::Type),
            (language.constants, Token::Number),
        ];
        groups
            .into_iter()
            .flat_map(|(words, token)| words.split_whitespace().map(move |word| (word, token)))
            .collect()
    })
}

impl Lexer {
    pub fn new(language: usize) -> Self {
        Self {
            language: &LANGUAGES[language],
            words: words(language),
            state: State::Code,
            interpolations: Vec::new(),
            heredoc: None,
        }
    }

    pub fn line(&mut self, text: &str) -> Tokens {
        if text.len() > LONGEST_LINE {
            return Vec::new();
        }
        let mut line = Line {
            text,
            tokens: Vec::new(),
            is_after_value: false,
            has_open_regex: false,
            open_quotes: 0,
        };
        match self.language.grammar {
            Grammar::Code => self.code(&mut line),
            Grammar::Markup => self.markup(&mut line),
            Grammar::Diff => line.tokens.extend(diff(text)),
        }
        line.in_utf16()
    }

    fn code(&mut self, line: &mut Line) {
        let mut at = 0;
        if let Some(word) = &self.heredoc {
            let text = match self.language.has_prompt {
                true => line.text.trim_start_matches("> "),
                false => line.text,
            };
            let is_end = text
                .trim_start()
                .strip_prefix(word.as_str())
                .is_some_and(|rest| word_length(rest, "") == 0);
            if is_end {
                self.heredoc = None;
            }
            line.push(0..line.text.len(), Token::String);
            return;
        }
        if let State::Block { indent } = self.state {
            let text = line.text.trim_start();
            if text.is_empty() || line.text.len() - text.len() > indent {
                return;
            }
            self.state = State::Code;
        }
        if matches!(self.state, State::Code) && self.interpolations.is_empty() {
            if self.language.has_prompt {
                if !line.text.starts_with(['$', '%', '#', '>']) || !line.text[1..].starts_with(' ') {
                    return;
                }
                line.push(0..1, Token::Comment);
                at = 2;
            } else {
                at = self.line_start(line);
            }
        }
        while at < line.text.len() {
            at = match self.state {
                State::Comment { depth } => self.comment(line, at, at, depth),
                State::String { quote } => self.string(line, at, at, quote),
                State::RawString { hashes } => self.raw_string(line, at, at, hashes),
                _ => self.token(line, at),
            };
        }
        let quotes = self.language.quotes;
        self.interpolations
            .retain(|interpolation| quotes[interpolation.quote].is_multiline);
        if let State::String { quote } = self.state
            && !quotes[quote].is_multiline
        {
            self.state = State::Code;
        }
    }

    fn line_start(&mut self, line: &mut Line) -> usize {
        let text = line.text;
        let start = text.len() - text.trim_start().len();
        let rest = &text[start..];
        if self.language.has_directives && rest.starts_with('#') {
            let name = rest[1..].len() - rest[1..].trim_start().len() + 1;
            let end = start + name + word_length(&rest[name..], "");
            line.push(start..end, Token::Keyword);
            let path = text[end..].trim();
            if path.starts_with('<') && path.ends_with('>') {
                line.push(end + 1..text.trim_end().len(), Token::String);
                return text.len();
            }
            return end;
        }
        match self.language.keys {
            Keys::Colon => {
                let mut start = start;
                let mut indent = start;
                while text[start..].starts_with("- ") {
                    start += 2;
                    start += text[start..].len() - text[start..].trim_start().len();
                }
                let rest = &text[start..];
                let quoted = rest.chars().next().filter(|first| matches!(first, '"' | '\''));
                let name = quoted
                    .and_then(|quote| Some(rest[1..].find(quote)? + 1))
                    .unwrap_or(0);
                let end = rest.match_indices(':').map(|(index, _)| index).find(|&index| {
                    index >= name && matches!(rest.as_bytes().get(index + 1), None | Some(b' ' | b'\t'))
                });
                let value = end.map_or(rest, |end| &rest[end + 1..]);
                let value = value.split(" #").next().unwrap_or(value).trim();
                let value = match value.rsplit_once(' ') {
                    Some((tag, last)) if tag.starts_with(['!', '&']) => last,
                    _ => value,
                };
                if end.is_some() {
                    indent = start;
                }
                if value.starts_with(['|', '>'])
                    && value[1..].bytes().all(|byte| b"+-123456789".contains(&byte))
                {
                    self.state = State::Block { indent };
                }
                match end {
                    Some(end)
                        if !rest.starts_with(['#', '{', '[', '&', '*', '!'])
                            && !rest[..end].contains(" #") =>
                    {
                        line.push(start..start + end, Token::Key);
                        start + end + 1
                    }
                    _ => start,
                }
            }
            Keys::Equals => {
                let inner = rest.trim_start_matches('[');
                let is_named = inner.starts_with(|ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '-'));
                if let Some(end) = rest.rfind(']').filter(|_| is_named && inner.len() < rest.len())
                    && !rest[..end].contains([',', '#'])
                {
                    line.push(start..start + end + 1, Token::Type);
                    return start + end + 1;
                }
                match rest.find('=') {
                    Some(end) if is_named && !rest[..end].contains(['"', '\'', '#', '{']) => {
                        let name = rest[..end].trim_end().len();
                        line.push(start..start + name, Token::Key);
                        start + end + 1
                    }
                    _ => start,
                }
            }
            Keys::Targets => {
                let end = rest
                    .find([':', '='])
                    .filter(|_| start == 0 && !rest.starts_with(['#', '$']));
                let Some(end) = end else {
                    return start;
                };
                let is_variable = rest[end..].starts_with('=') || rest[end..].starts_with(":=");
                let name = rest[..end].trim_end_matches([' ', '\t', '?', '+']).len();
                line.push(0..name, if is_variable { Token::Key } else { Token::Function });
                end + 1
            }
            _ => start,
        }
    }

    fn token(&mut self, line: &mut Line, at: usize) -> usize {
        let language = self.language;
        let text = line.text;
        let rest = &text[at..];
        let Some(first) = rest.chars().next() else {
            return text.len();
        };
        let next = at + first.len_utf8();
        if first.is_whitespace() {
            return next;
        }
        if first == '\\' && language.has_bare_escapes {
            return next + text[next..].chars().next().map_or(0, char::len_utf8);
        }
        if language.heredoc == "<<" && rest.starts_with("<<<") {
            return at + 3;
        }
        let is_shift =
            text[..at].ends_with(|ch: char| ch.is_alphanumeric() || ch == ')') || text[..at].contains("((");
        if !language.heredoc.is_empty()
            && !is_shift
            && let Some((length, word)) = heredoc(rest, language)
        {
            self.heredoc = Some(word.to_owned());
            line.push(at..at + length, Token::String);
            return at + length;
        }
        if let Some((open, _)) = language.block_comment
            && rest.starts_with(open)
        {
            return self.comment(line, at, at + open.len(), 1);
        }
        let is_line_comment = language.line_comments.iter().any(|mark| {
            let is_free = !language.has_spaced_comments || at == 0 || text[..at].ends_with([' ', '\t', ';']);
            rest.starts_with(mark) && is_free
        });
        if is_line_comment {
            line.push(at..text.len(), Token::Comment);
            return text.len();
        }
        if let Some(interpolation) = self.interpolations.last_mut() {
            match first {
                '{' => interpolation.braces += 1,
                '}' if interpolation.braces > 0 => interpolation.braces -= 1,
                '}' => {
                    let quote = interpolation.quote;
                    self.interpolations.pop();
                    return self.string(line, at, next, quote);
                }
                _ => {}
            }
        }
        if language.has_lifetimes {
            if first == '\'' {
                return line.lifetime_or_char(at);
            }
            if let Some((length, hashes)) = raw_string(rest) {
                return self.raw_string(line, at, at + length, hashes);
            }
        }
        if let Some(quote) =
            open_quote(language.quotes, rest).filter(|&quote| self.can_open_quote(line, at, quote))
        {
            return self.string(line, at, at + language.quotes[quote].open.len(), quote);
        }
        if language.variables.contains(first)
            && let Some(length) = variable_length(rest)
        {
            line.push(at..at + length, Token::Key);
            line.is_after_value = true;
            return at + length;
        }
        if language.attributes.contains(first) {
            let length = word_length(&text[next..], ".-");
            if length > 0 && !text[..at].ends_with(|ch: char| ch.is_alphanumeric()) {
                line.push(at..next + length, Token::Function);
                return next + length;
            }
        }
        if first == '/' && language.has_regex && !line.is_after_value && !line.has_open_regex {
            if let Some(length) = regex_length(rest) {
                line.push(at..at + length, Token::String);
                line.is_after_value = true;
                return at + length;
            }
            line.has_open_regex = true;
        }
        if first == '#' && language.keys == Keys::Style {
            let length = word_length(&text[next..], "-");
            let name = &text[next..next + length];
            let is_color =
                matches!(length, 3 | 4 | 6 | 8) && name.bytes().all(|byte| byte.is_ascii_hexdigit());
            let is_value = is_color && style_end(&text[next..]) != Some(b'{');
            line.push(
                at..next + length,
                if is_value { Token::Number } else { Token::Function },
            );
            return next + length;
        }
        if first.is_ascii_digit() {
            let length = number_length(rest, language.has_directives);
            line.push(at..at + length, Token::Number);
            line.is_after_value = true;
            return at + length;
        }
        if first.is_alphabetic() || first == '_' || first == '$' && language.word_marks.contains('$') {
            return self.word(line, at);
        }
        line.is_after_value = matches!(first, ')' | ']' | '}' | '<');
        next
    }

    fn word(&mut self, line: &mut Line, at: usize) -> usize {
        let language = self.language;
        let text = line.text;
        let end = at + word_length(&text[at..], language.word_marks);
        let word = &text[at..end];
        let rest = &text[end..];
        if word.len() <= 2
            && language
                .string_prefixes
                .split(' ')
                .any(|prefix| prefix.eq_ignore_ascii_case(word))
            && let Some(quote) = open_quote(language.quotes, rest)
        {
            return self.string(line, at, end + language.quotes[quote].open.len(), quote);
        }
        if language.keys == Keys::Style
            && word == "url"
            && rest.starts_with('(')
            && !rest[1..].starts_with(['"', '\''])
            && let Some(length) = rest.find(')')
        {
            line.push(at..end, Token::Function);
            line.push(end + 1..end + length, Token::String);
            return end + length;
        }
        let is_argument = language.has_bare_escapes && text[..at].ends_with(['/', '-', '.', '=']);
        let is_name = language.has_regex && rest.starts_with(':') && word != "default";
        let is_member = text[..at].ends_with('.') && !text[..at].ends_with("..");
        let known = match language.ignores_case {
            true => self.words.get(word.to_ascii_lowercase().as_str()),
            false => self.words.get(word),
        };
        let is_call = rest.starts_with('(')
            || language.has_macros
                && rest.starts_with('!')
                && rest[1..].starts_with(['(', '[', '{', ' '])
                && !rest.starts_with("! =");
        let is_capital = language.has_capital_types && word.starts_with(char::is_uppercase);
        let is_constant = word.len() > 1 && !word.contains(char::is_lowercase);
        let token = match known {
            _ if self.is_style_key(line, at, end) => Some(Token::Key),
            _ if language.keys == Keys::Style && is_member => Some(Token::Function),
            Some(_) if is_argument || is_name => None,
            Some(&token) if !is_member => Some(token),
            _ if is_member && is_call => Some(Token::Function),
            _ if is_capital && is_constant => Some(Token::Number),
            _ if is_capital => Some(Token::Type),
            _ if is_call => Some(Token::Function),
            _ => None,
        };
        if let Some(token) = token {
            let length = usize::from(token == Token::Function && rest.starts_with('!'));
            line.push(at..end + length, token);
        }
        line.is_after_value = token != Some(Token::Keyword);
        end
    }

    fn is_style_key(&self, line: &Line, at: usize, end: usize) -> bool {
        let rest = line.text[end..].trim_start();
        let is_pair = self.language.keys == Keys::Style
            && rest.starts_with(':')
            && !rest.starts_with("::")
            && !line.text[..at].ends_with([':', '.', '#', '&']);
        is_pair
            && match style_end(rest) {
                Some(end) => end != b'{',
                None => rest.len() == 1 || rest[1..].starts_with(char::is_whitespace),
            }
    }

    fn can_open_quote(&self, line: &Line, at: usize, quote: usize) -> bool {
        if line.open_quotes & 1 << quote != 0 {
            return false;
        }
        let before = line.text[..at].trim_end();
        self.language.keys != Keys::Colon
            || before.is_empty()
            || before.ends_with(['[', '{', ','])
            || before.len() < at && before.ends_with([':', '-'])
    }

    fn comment(&mut self, line: &mut Line, start: usize, from: usize, depth: usize) -> usize {
        let Some((open, close)) = self.language.block_comment else {
            return line.text.len();
        };
        let mut depth = depth;
        let mut at = from;
        while at < line.text.len() {
            let rest = &line.text[at..];
            if rest.starts_with(close) {
                at += close.len();
                depth -= 1;
                if depth == 0 {
                    self.state = State::Code;
                    line.push(start..at, Token::Comment);
                    return at;
                }
            } else if self.language.has_nested_comments && rest.starts_with(open) {
                at += open.len();
                depth += 1;
            } else {
                at += rest.chars().next().map_or(1, char::len_utf8);
            }
        }
        self.state = State::Comment { depth };
        line.push(start..at, Token::Comment);
        at
    }

    fn string(&mut self, line: &mut Line, start: usize, from: usize, index: usize) -> usize {
        let quote = &self.language.quotes[index];
        let text = line.text;
        let mut at = from;
        line.is_after_value = true;
        while at < text.len() {
            let rest = &text[at..];
            if quote.has_escapes && rest.starts_with(self.language.escape) {
                at += 1;
                at += text[at..].chars().next().map_or(0, char::len_utf8);
            } else if rest.starts_with(quote.close) {
                at += quote.close.len();
                self.state = State::Code;
                let is_key = self.language.keys != Keys::None
                    && self.language.keys != Keys::Style
                    && text[at..].trim_start().starts_with(':');
                line.push(start..at, if is_key { Token::Key } else { Token::String });
                return at;
            } else if !quote.interpolation.is_empty()
                && rest.starts_with(quote.interpolation)
                && self.interpolations.len() < DEEPEST_NESTING
            {
                at += quote.interpolation.len();
                self.interpolations.push(Interpolation {
                    quote: index,
                    braces: 0,
                });
                self.state = State::Code;
                line.push(start..at, Token::String);
                line.is_after_value = false;
                return at;
            } else {
                at += rest.chars().next().map_or(1, char::len_utf8);
            }
        }
        if !quote.is_multiline {
            line.open_quotes |= 1 << index;
            self.state = State::Code;
            return from;
        }
        self.state = State::String { quote: index };
        line.push(start..at, Token::String);
        at
    }

    fn raw_string(&mut self, line: &mut Line, start: usize, from: usize, hashes: usize) -> usize {
        let close = format!("\"{}", "#".repeat(hashes));
        let end = line.text[from..].find(&close).map(|end| from + end + close.len());
        self.state = match end {
            Some(_) => State::Code,
            None => State::RawString { hashes },
        };
        let end = end.unwrap_or(line.text.len());
        line.push(start..end, Token::String);
        end
    }

    fn markup(&mut self, line: &mut Line) {
        let text = line.text;
        let mut at = 0;
        while at < text.len() {
            let rest = &text[at..];
            let until = |mark: &str| rest.find(mark).map(|end| at + end + mark.len());
            match self.state {
                State::Comment { .. } => {
                    let end = until("-->");
                    if end.is_some() {
                        self.state = State::Code;
                    }
                    line.push(at..end.unwrap_or(text.len()), Token::Comment);
                    at = end.unwrap_or(text.len());
                }
                State::TagString { quote, embeds } => {
                    let end = rest.find(quote).map(|end| at + end + 1);
                    if end.is_some() {
                        self.state = State::Tag { embeds };
                    }
                    line.push(at..end.unwrap_or(text.len()), Token::String);
                    at = end.unwrap_or(text.len());
                }
                State::Embedded { tag } => {
                    let end = rest
                        .match_indices("</")
                        .map(|(index, _)| index)
                        .find(|index| rest[index + 2..].starts_with(tag));
                    if end.is_some() {
                        self.state = State::Code;
                    }
                    at = end.map_or(text.len(), |end| at + end);
                }
                State::Literal => {
                    let end = until("]]>");
                    if end.is_some() {
                        self.state = State::Code;
                    }
                    at = end.unwrap_or(text.len());
                }
                State::Tag { embeds } => at = self.tag(line, at, embeds),
                _ => {
                    let Some(start) = rest.find('<').map(|start| at + start) else {
                        return;
                    };
                    if text[start..].starts_with(LITERAL_START) {
                        self.state = State::Literal;
                        at = start + LITERAL_START.len();
                        continue;
                    }
                    if text[start..].starts_with("<!--") {
                        self.state = State::Comment { depth: 1 };
                        line.push(start..start + 4, Token::Comment);
                        at = start + 4;
                        continue;
                    }
                    let name = start + 1 + usize::from(text[start + 1..].starts_with(['/', '!', '?']));
                    let length = word_length(&text[name..], "-:.");
                    at = name + length;
                    if length > 0 && !text[name..].starts_with(|ch: char| ch.is_ascii_digit()) {
                        line.push(name..at, Token::Key);
                        let embedded = ["script", "style"]
                            .into_iter()
                            .find(|tag| *tag == &text[name..at]);
                        let embeds = embedded.filter(|_| name == start + 1);
                        self.state = State::Tag { embeds };
                    }
                }
            }
        }
    }

    fn tag(&mut self, line: &mut Line, at: usize, embeds: Option<&'static str>) -> usize {
        let text = line.text;
        let Some(first) = text[at..].chars().next() else {
            return text.len();
        };
        let next = at + first.len_utf8();
        match first {
            '>' => {
                self.state = match embeds.filter(|_| !text[..at].ends_with('/')) {
                    Some(tag) => State::Embedded { tag },
                    None => State::Code,
                };
                next
            }
            '"' | '\'' if text[..at].trim_end().ends_with('=') => {
                self.state = State::TagString { quote: first, embeds };
                line.push(at..next, Token::String);
                next
            }
            _ => match word_length(&text[at..], "-:.@") {
                0 => next,
                length => {
                    let token = if text[..at].ends_with('=') {
                        Token::String
                    } else {
                        Token::Function
                    };
                    line.push(at..at + length, token);
                    at + length
                }
            },
        }
    }
}

struct Line<'a> {
    text: &'a str,
    tokens: Tokens,
    is_after_value: bool,
    has_open_regex: bool,
    open_quotes: u32,
}

impl Line<'_> {
    fn push(&mut self, range: Range<usize>, token: Token) {
        match self.tokens.last_mut() {
            _ if range.is_empty() => {}
            Some((last, kind)) if *kind == token && last.end == range.start => last.end = range.end,
            _ => self.tokens.push((range, token)),
        }
    }

    fn lifetime_or_char(&mut self, at: usize) -> usize {
        let mut chars = self.text[at + 1..].chars();
        let first = chars.next();
        let end = match first {
            Some('\\') => self.text[at + 2..]
                .char_indices()
                .skip(1)
                .find(|(_, ch)| *ch == '\'')
                .map(|(index, _)| at + 2 + index + 1),
            Some(ch) if chars.next() == Some('\'') => Some(at + 2 + ch.len_utf8()),
            _ => None,
        };
        self.is_after_value = true;
        if let Some(end) = end {
            self.push(at..end, Token::String);
            return end;
        }
        let end = at + 1 + word_length(&self.text[at + 1..], "");
        if end > at + 1 {
            self.push(at..end, Token::Type);
        }
        end
    }

    fn in_utf16(self) -> Tokens {
        if self.text.is_ascii() {
            return self.tokens;
        }
        let (mut byte, mut unit) = (0, 0);
        let mut convert = |to: usize| {
            unit += self.text[byte..to].encode_utf16().count();
            byte = to;
            unit
        };
        self.tokens
            .into_iter()
            .map(|(range, token)| (convert(range.start)..convert(range.end), token))
            .collect()
    }
}

fn open_quote(quotes: &[Quote], text: &str) -> Option<usize> {
    quotes.iter().position(|quote| text.starts_with(quote.open))
}

fn word_length(text: &str, marks: &str) -> usize {
    text.find(|ch: char| !(ch.is_alphanumeric() || ch == '_' || marks.contains(ch)))
        .unwrap_or(text.len())
}

fn number_length(text: &str, has_separators: bool) -> usize {
    let bytes = text.as_bytes();
    let is_hex = text.starts_with("0x") || text.starts_with("0X");
    let mut end = 1;
    while end < bytes.len() {
        let is_part = match bytes[end] {
            b'.' => bytes.get(end + 1).is_some_and(u8::is_ascii_digit) && bytes[end - 1] != b'.',
            b'\'' => {
                has_separators
                    && bytes[end - 1].is_ascii_hexdigit()
                    && bytes.get(end + 1).is_some_and(u8::is_ascii_hexdigit)
            }
            b'+' | b'-' => {
                !is_hex
                    && matches!(bytes[end - 1], b'e' | b'E')
                    && bytes.get(end + 1).is_some_and(u8::is_ascii_digit)
            }
            byte => byte.is_ascii_alphanumeric() || byte == b'_',
        };
        if !is_part {
            break;
        }
        end += 1;
    }
    end
}

fn variable_length(text: &str) -> Option<usize> {
    let name = &text[1..];
    if name.starts_with(['{', '(']) {
        let close = if name.starts_with('{') { '}' } else { ')' };
        let is_command = name.starts_with('(') && name[1..].contains([' ', '(']);
        return match name.find(close) {
            Some(end) if !is_command => Some(end + 2),
            _ => None,
        };
    }
    match word_length(name, "") {
        0 if name.starts_with(['@', '#', '?', '!', '*', '$', '<', '^']) => Some(2),
        0 => None,
        length => Some(length + 1),
    }
}

fn raw_string(text: &str) -> Option<(usize, usize)> {
    let marks = ["r", "br", "cr"].into_iter().find(|mark| {
        text.strip_prefix(mark)
            .is_some_and(|rest| rest.starts_with(['"', '#']))
    })?;
    let rest = &text[marks.len()..];
    let hashes = rest.bytes().take_while(|&byte| byte == b'#').count();
    rest[hashes..]
        .starts_with('"')
        .then_some((marks.len() + hashes + 1, hashes))
}

fn style_end(text: &str) -> Option<u8> {
    let mut bytes = text.bytes().take(LONGEST_STYLE_VALUE);
    bytes.find(|byte| matches!(byte, b'{' | b';' | b'}'))
}

fn heredoc<'a>(text: &'a str, language: &Language) -> Option<(usize, &'a str)> {
    let mark = language.heredoc;
    let rest = text.strip_prefix(mark)?;
    let name = rest.trim_start_matches(['-', '~', ' ', '"', '\'', '\\']);
    let skipped = rest.len() - name.len();
    let length = word_length(name, "");
    let is_quoted = rest[..skipped].ends_with(['"', '\'']);
    let is_marked = language.has_bare_escapes || is_quoted || rest.starts_with(['-', '~']);
    let is_word = match name.chars().next() {
        Some(first) if is_marked => first.is_alphabetic() || first == '_',
        Some(first) => first.is_uppercase() && !rest.starts_with(' '),
        None => false,
    };
    let end =
        mark.len() + skipped + length + usize::from(is_quoted && name[length..].starts_with(['"', '\'']));
    (length > 0 && is_word).then(|| (end, &name[..length]))
}

fn regex_length(text: &str) -> Option<usize> {
    let mut is_escaped = false;
    let mut in_class = false;
    for (index, ch) in text.char_indices().skip(1) {
        match ch {
            _ if is_escaped => is_escaped = false,
            '\\' => is_escaped = true,
            '[' => in_class = true,
            ']' => in_class = false,
            '/' if !in_class => return Some(index + 1 + word_length(&text[index + 1..], "")),
            _ => {}
        }
    }
    None
}

fn diff(text: &str) -> Option<(Range<usize>, Token)> {
    let token = match text.as_bytes().first()? {
        _ if text.starts_with("+++ ") || text.starts_with("--- ") => Token::Keyword,
        b'+' => Token::Added,
        b'-' => Token::Removed,
        b'@' => Token::Function,
        _ if ["diff ", "index "].iter().any(|start| text.starts_with(start)) => Token::Comment,
        _ => return None,
    };
    Some((0..text.len(), token))
}

#[cfg(test)]
mod tests {
    use super::{Token::*, *};

    fn tokens(name: &str, source: &str) -> Vec<(std::string::String, Token)> {
        let mut lexer = Lexer::new(language(name).unwrap());
        let mut found = Vec::new();
        for text in source.lines() {
            let units: Vec<u16> = text.encode_utf16().collect();
            let mut position = 0;
            for (range, token) in lexer.line(text) {
                assert!(position <= range.start && range.start < range.end, "{text:?}");
                position = range.end;
                found.push((std::string::String::from_utf16(&units[range]).unwrap(), token));
            }
        }
        found
    }

    fn check(name: &str, source: &str, expected: &[(&str, Token)]) {
        let found = tokens(name, source);
        let found: Vec<_> = found
            .iter()
            .map(|(text, token)| (text.as_str(), *token))
            .collect();
        assert_eq!(found, expected, "{name}: {source:?}");
    }

    #[test]
    fn finds_languages_by_name() {
        assert_eq!(language("rust"), language("RS,ignore"));
        assert_eq!(language("{.python .numberLines}"), language("py"));
        assert!(language("js title=\"a.js\"").is_some());
        assert_eq!(language(""), None);
        assert_eq!(language("mermaid"), None);
        let mut names: Vec<_> = LANGUAGES.iter().flat_map(|language| language.names).collect();
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count, "every name belongs to one language");
    }

    #[test]
    fn reads_rust() {
        check(
            "rust",
            "fn main() { let s: &'a str = \"мир\\\"\"; println!(\"{}\", 'x'); } // 👋 end",
            &[
                ("fn", Keyword),
                ("main", Function),
                ("let", Keyword),
                ("'a", Type),
                ("str", Type),
                ("\"мир\\\"\"", String),
                ("println!", Function),
                ("\"{}\"", String),
                ("'x'", String),
                ("// 👋 end", Comment),
            ],
        );
        check(
            "rust",
            "/* a /* b\n*/ c */ x\nr#\"a\" b\n\"# 0..10 1.5e-3 a != b",
            &[
                ("/* a /* b", Comment),
                ("*/ c */", Comment),
                ("r#\"a\" b", String),
                ("\"#", String),
                ("0", Number),
                ("10", Number),
                ("1.5e-3", Number),
            ],
        );
    }

    #[test]
    fn reads_scripts() {
        check(
            "js",
            "const a = `x ${f({b: `y`})} z`; a.default / 2 / 3; s.split(/[/`]'/g)",
            &[
                ("const", Keyword),
                ("`x ${", String),
                ("f", Function),
                ("`y`", String),
                ("} z`", String),
                ("2", Number),
                ("3", Number),
                ("split", Function),
                ("/[/`]'/g", String),
            ],
        );
        check(
            "python",
            "@app.get\ndef f(x): return f\"\"\"a\nb\"\"\" # c",
            &[
                ("@app.get", Function),
                ("def", Keyword),
                ("f", Function),
                ("return", Keyword),
                ("f\"\"\"a", String),
                ("b\"\"\"", String),
                ("# c", Comment),
            ],
        );
        check(
            "sh",
            "if [ \"$#\" ]; then echo ${A}#b $1 # c",
            &[
                ("if", Keyword),
                ("\"$#\"", String),
                ("then", Keyword),
                ("${A}", Key),
                ("$1", Key),
                ("# c", Comment),
            ],
        );
    }

    #[test]
    fn reads_data() {
        check(
            "json",
            "{\"a\": [1, \"b\", true]}",
            &[("\"a\"", Key), ("1", Number), ("\"b\"", String), ("true", Number)],
        );
        check(
            "yaml",
            "\"q: r\": 1\n- name: a b # c\n  url: http://x.y\nplain: yes",
            &[
                ("\"q: r\"", Key),
                ("1", Number),
                ("name", Key),
                ("# c", Comment),
                ("url", Key),
                ("plain", Key),
                ("yes", Number),
            ],
        );
        check(
            "toml",
            "[[a.b]]\nkey = \"v\" # c\nlist = [\n  [\"x\"],\n]",
            &[
                ("[[a.b]]", Type),
                ("key", Key),
                ("\"v\"", String),
                ("# c", Comment),
                ("list", Key),
                ("\"x\"", String),
            ],
        );
        check(
            "sql",
            "SELECT count(*) FROM t WHERE a = 'it''s' -- c",
            &[
                ("SELECT", Keyword),
                ("count", Function),
                ("FROM", Keyword),
                ("WHERE", Keyword),
                ("'it''s'", String),
                ("-- c", Comment),
            ],
        );
        check("diff", "+a\n-b\n c", &[("+a", Added), ("-b", Removed)]);
    }

    #[test]
    fn reads_pages_and_styles() {
        check(
            "html",
            "<!-- a\nb --><p class=\"x\" hidden>1 < 2</p>\n<script>if (a<b) {}</script>",
            &[
                ("<!-- a", Comment),
                ("b -->", Comment),
                ("p", Key),
                ("class", Function),
                ("\"x\"", String),
                ("hidden", Function),
                ("p", Key),
                ("script", Key),
                ("script", Key),
            ],
        );
        check(
            "css",
            "a:hover, #id .box {\n  color: #fff; margin: 0 10px;\n}",
            &[
                ("#id", Function),
                ("box", Function),
                ("color", Key),
                ("#fff", Number),
                ("margin", Key),
                ("0", Number),
                ("10px", Number),
            ],
        );
    }

    #[test]
    fn a_stray_quote_never_colors_the_rest() {
        let cases = [
            (
                "yaml",
                "name: Don't do this\nsize: 5\" x 7\"\nrun: |\n  echo it's\n  a: b\nnext: x",
            ),
            (
                "sh",
                "echo 'it'\\''s fine'\necho it\\'s\nsed s/\\\"//g\necho $'it\\'s'\ncat <<EOF\nDon't\nEOF\nnext x",
            ),
            (
                "ruby",
                "a =~ /[\"']/\nx = <<~EOS\n  Don't\nEOS\n=begin\nIt's\n=end\nnext x",
            ),
            ("elixir", "~s(don't)\nnext x"),
            ("php", "<h1>Don't</h1>\n$a = <<<EOT\nDon't\nEOT;\nnext x"),
            ("sql", "SELECT 'it\\'s'\n# mysql's\nnext x"),
            ("powershell", "$a = @'\nDon't\n'@\nnext x"),
            ("r", "Error: can't find x\nnext x"),
            ("xml", "<a><![CDATA[ it's <b \"x ]]></a>\nnext x"),
            ("jsx", "<h1>Don't panic</h1>\nnext x"),
            ("cpp", "int a = 1'000;\n#error Don't\nR\"(a\"b)\";\nnext x"),
            ("cs", "var a = @\"C:\\dir\\\";\nnext x"),
            ("toml", "a = 'C:\\dir\\' # d\nnext x"),
            ("dart", "var a = r'\\d+\\';\nnext x"),
            ("haskell", "a = '\"'\nnext x"),
            ("scss", "a { b: url(http://x.y/z.png); c: d; }\nnext x"),
            (
                "sh",
                "grep x <<<\"Hello\"\ntr a b <<<FOO\nx=$((1<<BITS))\ny=$((1 <<BITS))\nnext x",
            ),
            (
                "sh",
                "cat <<'eof'\nsay 5\" x\neof\ncat << EOF\nDon't\n5\"\nEOF\nnext x",
            ),
            ("ruby", "a <<~eos\n5\" it's\neos\nb << FOO\nb <<x\nnext x"),
            ("console", "$ cat <<EOF\n> it\n> EOF\nnext x"),
            ("yaml", "a: | # note\n  it's: \"b\nz: !!str |\n  c: 'd\nnext: x"),
            ("console", "$ echo 'a'\nit's output\nnext x"),
        ];
        for (name, source) in cases {
            let last = source.lines().count() - 1;
            let mut lexer = Lexer::new(language(name).unwrap());
            let lines: Vec<_> = source.lines().map(|text| lexer.line(text)).collect();
            let is_plain = lines[last]
                .iter()
                .all(|(_, token)| !matches!(token, String | Comment));
            assert!(is_plain, "{name}: {:?}", lines[last]);
        }
    }

    #[test]
    fn keeps_words_in_their_place() {
        check("sh", "docker run --set /usr/local/bin", &[]);
        check(
            "js",
            "a = {type: 1, default: <li>x</li>}",
            &[("1", Number), ("default", Keyword)],
        );
        check(
            "css",
            "h1:hover\n  transition: color 1s,\na{color:red}b{color:blue}",
            &[
                ("transition", Key),
                ("1s", Number),
                ("color", Key),
                ("color", Key),
            ],
        );
        check("less", "@c: #fff;", &[("@c", Function), ("#fff", Number)]);
        check(
            "console",
            "$ if x # y\nif x",
            &[("$", Comment), ("if", Keyword), ("# y", Comment)],
        );
    }

    #[test]
    fn survives_any_text() {
        let pieces = [
            "\"", "'", "`", "/", "*", "/*", "*/", "#", "$", "${", "{", "}", "(", ")", "[", "]", "<", ">",
            "!", "-", "--", "=", ":", ".", "@", "\\", "r#\"", "мир", "👋", "a", "0", "0x", "1e", " ", "\t",
            "\n", "\u{301}", "<script>", "</", "\"\"\"", "'\\", "ſ", "İ",
        ];
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut below = |limit: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % limit as u64) as usize
        };
        for _ in 0..300 {
            let source: std::string::String = (0..40).map(|_| pieces[below(pieces.len())]).collect();
            for language in LANGUAGES {
                tokens(language.names[0], &source);
            }
        }
    }
}

//! The tokens and comments of one source file. Anything that cannot be read with
//! certainty is a doubt, and then the file has no outline.
use super::{Language, Stop};
use crate::diff::Budget;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// An identifier or keyword. In JavaScript also `#name`.
    Word,
    /// `r#name` in Rust, which is never a keyword.
    RawWord,
    Number,
    /// A string, character, lifetime or regular expression.
    Text,
    Punct,
    /// The start of a group: a bracket, `${`, the first backtick of a template,
    /// or the `<` of an outermost JSX element. Its pair is the end.
    Open,
    Close,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Token {
    pub(super) start: u32,
    pub(super) end: u32,
    /// The other end of a group.
    pair: u32,
    pub(super) kind: Kind,
    /// Whether a line ends between the previous token and this one.
    pub(super) breaks: bool,
    /// The `(` of `if (...)` and similar, after which a statement follows.
    condition: bool,
}

/// What an expression has reached before some position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Before {
    /// A complete value. An operator can follow.
    Value,
    /// An operator or the beginning. A value must follow.
    Operator,
    /// One of both.
    Unclear,
}

enum Frame {
    /// The index of the opening token.
    Group(usize),
    Template(usize),
    /// Inside `<name ...>`, and between that and `</name>`.
    Tag(Element),
    Children(Element),
}

#[derive(Clone, Copy)]
struct Element {
    name: (usize, usize),
    /// The opening token, for an element that is not inside another one.
    outer: Option<usize>,
}

pub(super) struct Tokens<'a> {
    pub(super) text: &'a str,
    pub(super) tokens: Vec<Token>,
    /// Start and end of each comment.
    pub(super) comments: Vec<(usize, usize)>,
    /// The offset at which each line begins.
    lines: Vec<usize>,
}

/// Brackets, templates and elements inside each other. A file with more of them
/// is a doubt, so that the memory for open ones stays small.
const MAX_NESTING: usize = 4096;

const OPERATORS: [&str; 14] = [
    "...", "=>", "->", "::", "++", "--", "&&", "||", "??", "?.", "==", "!=", "<=", ">=",
];

impl<'a> Tokens<'a> {
    pub(super) fn read(
        text: &'a str,
        language: Language,
        budget: &mut Budget<'_>,
    ) -> Result<Self, Stop> {
        let mut lexer = Lexer {
            language,
            at: 0,
            breaks: false,
            open: Vec::new(),
            out: Self {
                text,
                tokens: Vec::new(),
                comments: Vec::new(),
                lines: vec![0],
            },
        };
        for (at, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                lexer.out.lines.push(at + 1);
            }
        }
        budget.steps(text.len())?;
        lexer.shebang();
        loop {
            let from = lexer.at;
            match lexer.open.last() {
                Some(&Frame::Template(open)) => lexer.template(open)?,
                Some(&Frame::Children(element)) => lexer.children(element)?,
                Some(&Frame::Tag(element)) => lexer.tag(element)?,
                _ if from == text.len() => break,
                _ => lexer.code()?,
            }
            budget.steps(lexer.at - from + 1)?;
            if lexer.open.len() > MAX_NESTING {
                return Err(Stop::Doubt);
            }
        }
        if lexer.open.is_empty() {
            Ok(lexer.out)
        } else {
            Err(Stop::Doubt)
        }
    }

    pub(super) fn len(&self) -> usize {
        self.tokens.len()
    }

    fn kind(&self, index: usize) -> Option<Kind> {
        self.tokens.get(index).map(|token| token.kind)
    }

    /// The source text of a token, or nothing after the last one.
    pub(super) fn source(&self, index: usize) -> &'a str {
        self.tokens.get(index).map_or("", |token| {
            &self.text[token.start as usize..token.end as usize]
        })
    }

    /// The identifier at this position. `r#name` and `name` are the same one.
    pub(super) fn name(&self, index: usize) -> Option<&'a str> {
        match self.kind(index)? {
            Kind::Word => Some(self.source(index)),
            Kind::RawWord => self.source(index).strip_prefix("r#"),
            _ => None,
        }
    }

    pub(super) fn is_word(&self, index: usize, words: &[&str]) -> bool {
        self.kind(index) == Some(Kind::Word) && words.contains(&self.source(index))
    }

    pub(super) fn is_punct(&self, index: usize, text: &str) -> bool {
        self.kind(index) == Some(Kind::Punct) && self.source(index) == text
    }

    pub(super) fn opens(&self, index: usize, text: &str) -> bool {
        self.kind(index) == Some(Kind::Open) && self.source(index) == text
    }

    /// The end of the group that begins here.
    pub(super) fn group_end(&self, index: usize) -> Option<usize> {
        let token = self.tokens.get(index)?;
        (token.kind == Kind::Open).then_some(token.pair as usize)
    }

    /// The start of the group that ends here.
    pub(super) fn group_start(&self, index: usize) -> Option<usize> {
        let token = self.tokens.get(index)?;
        (token.kind == Kind::Close).then_some(token.pair as usize)
    }

    /// The position after this token, or after the group that it begins.
    pub(super) fn after(&self, index: usize) -> usize {
        self.group_end(index).unwrap_or(index) + 1
    }

    /// The line of a byte, counted from 1.
    pub(super) fn line(&self, offset: usize) -> usize {
        self.lines.partition_point(|&start| start <= offset)
    }

    /// Whether only white space precedes this byte on its line.
    pub(super) fn begins_line(&self, offset: usize) -> bool {
        let before = &self.text[..offset];
        let before = before.trim_end_matches(|c: char| c != '\n' && c.is_whitespace());
        before.is_empty() || before.ends_with('\n')
    }

    /// What the JavaScript expression before this position ends with.
    pub(super) fn before(&self, index: usize, language: Language) -> Before {
        let Some(last) = index.checked_sub(1) else {
            return Before::Operator;
        };
        match self.tokens[last].kind {
            Kind::Text | Kind::Number | Kind::RawWord => Before::Value,
            Kind::Open => Before::Operator,
            Kind::Word if self.follows_dot(last) => Before::Value,
            Kind::Word => match self.source(last) {
                "return" | "typeof" | "case" | "in" | "delete" | "void" | "throw" | "new"
                | "else" | "do" | "default" | "instanceof" | "extends" => Before::Operator,
                // Also names, outside of the places where they are keywords.
                "of" | "yield" | "await" => Before::Unclear,
                _ => Before::Value,
            },
            Kind::Close => match self.source(last) {
                ")" if self.tokens[self.tokens[last].pair as usize].condition => Before::Operator,
                // A block or an object.
                "}" => Before::Unclear,
                _ => Before::Value,
            },
            Kind::Punct => match self.source(last) {
                "++" | "--" => Before::Unclear,
                // TypeScript also has a `!` after a value.
                "!" if language != Language::JavaScript => {
                    let mut first = last;
                    while first > 0 && self.is_punct(first - 1, "!") {
                        first -= 1;
                    }
                    if first > 0 && self.ends_value(first - 1) {
                        Before::Unclear
                    } else {
                        Before::Operator
                    }
                }
                _ => Before::Operator,
            },
        }
    }

    /// Whether a value can end with this token.
    fn ends_value(&self, index: usize) -> bool {
        match self.tokens[index].kind {
            Kind::Open => false,
            Kind::Punct => matches!(self.source(index), "++" | "--"),
            _ => true,
        }
    }

    pub(super) fn follows_dot(&self, index: usize) -> bool {
        index > 0 && (self.is_punct(index - 1, ".") || self.is_punct(index - 1, "?."))
    }
}

struct Lexer<'a> {
    language: Language,
    at: usize,
    /// Whether a line ended since the last token.
    breaks: bool,
    open: Vec<Frame>,
    out: Tokens<'a>,
}

fn starts_name(c: char) -> bool {
    c == '_' || c == '$' || c.is_alphabetic()
}

fn continues_name(c: char) -> bool {
    starts_name(c) || c.is_alphanumeric()
}

fn tag_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"_$:.-".contains(&byte)
}

impl Lexer<'_> {
    fn byte(&self, ahead: usize) -> Option<u8> {
        self.out.text.as_bytes().get(self.at + ahead).copied()
    }

    fn rest(&self) -> &str {
        &self.out.text[self.at..]
    }

    fn char_at(&self, at: usize) -> Option<char> {
        self.out.text[at..].chars().next()
    }

    fn rust(&self) -> bool {
        self.language == Language::Rust
    }

    /// The end of the run of characters from `at` that belong to a name.
    fn name_end(&self, at: usize) -> usize {
        let rest = &self.out.text[at..];
        at + rest
            .find(|c: char| {
                let joiner = !self.rust() && matches!(c, '\u{200c}' | '\u{200d}');
                !(continues_name(c) || joiner) || (self.rust() && c == '$')
            })
            .unwrap_or(rest.len())
    }

    fn space_end(&self, at: usize) -> usize {
        let rest = &self.out.text[at..];
        rest.find(|c: char| !c.is_whitespace())
            .map_or(self.out.text.len(), |length| at + length)
    }

    /// Add the token from `start` up to the current position.
    fn push(&mut self, kind: Kind, start: usize) -> usize {
        self.out.tokens.push(Token {
            start: start as u32,
            end: self.at as u32,
            pair: 0,
            kind,
            breaks: self.breaks,
            condition: false,
        });
        self.breaks = false;
        self.out.tokens.len() - 1
    }

    fn close(&mut self, open: usize, start: usize) {
        let close = self.push(Kind::Close, start);
        self.out.tokens[open].pair = close as u32;
        self.out.tokens[close].pair = open as u32;
        self.open.pop();
    }

    fn before(&self) -> Before {
        self.out.before(self.out.len(), self.language)
    }

    /// Skip a first line that names an interpreter.
    fn shebang(&mut self) {
        let attribute = || self.rust() && self.rest()[2..].trim_start().starts_with('[');
        if self.rest().starts_with("#!") && !attribute() {
            self.at = self.rest().find('\n').unwrap_or(self.rest().len());
        }
    }

    fn code(&mut self) -> Result<(), Stop> {
        let start = self.at;
        let (byte, next) = (self.byte(0).ok_or(Stop::Doubt)?, self.byte(1));
        match byte {
            b'\n' => {
                self.breaks = true;
                self.at += 1;
            }
            b' ' | b'\t' | 0x0b | 0x0c => self.at += 1,
            // Alone, it ends a line in JavaScript, but not in the diff.
            b'\r' if self.rust() || next == Some(b'\n') => self.at += 1,
            b'/' if next == Some(b'/') => self.line_comment()?,
            b'/' if next == Some(b'*') => self.block_comment()?,
            b'"' => self.string(start)?,
            b'\'' if self.rust() => self.quote(start)?,
            b'\'' => self.string(start)?,
            b'`' if !self.rust() => {
                self.at += 1;
                let open = self.push(Kind::Open, start);
                self.open.push(Frame::Template(open));
            }
            b'0'..=b'9' => self.number(),
            b'(' | b'[' | b'{' => {
                let last = self.out.len().wrapping_sub(1);
                let condition = byte == b'(' && !self.rust() && self.statement_word(last);
                self.at += 1;
                let open = self.push(Kind::Open, start);
                self.out.tokens[open].condition = condition;
                self.open.push(Frame::Group(open));
            }
            b')' | b']' | b'}' => {
                let Some(&Frame::Group(open)) = self.open.last() else {
                    return Err(Stop::Doubt);
                };
                let expected = match self.out.source(open) {
                    "(" => b')',
                    "[" => b']',
                    _ => b'}',
                };
                if byte != expected {
                    return Err(Stop::Doubt);
                }
                self.at += 1;
                self.close(open, start);
            }
            b'/' if !self.rust() => match self.before() {
                Before::Value => self.punct(),
                Before::Operator => self.regex(start)?,
                Before::Unclear => return Err(Stop::Doubt),
            },
            b'<' if self.language.jsx() => self.less_than()?,
            b'#' if !self.rust() => {
                if !self.char_at(start + 1).is_some_and(starts_name) {
                    return Err(Stop::Doubt);
                }
                self.word(start + 1);
            }
            b'r' | b'b' | b'c' if self.rust() => self.rust_prefix(start)?,
            b'$' if self.rust() => self.punct(),
            _ => {
                let c = self.char_at(start).ok_or(Stop::Doubt)?;
                if starts_name(c) {
                    self.word(start);
                } else if self.space(c) {
                    self.at += c.len_utf8();
                } else if b"+-*/%&|^!~<>=?:;,.@".contains(&byte) || (self.rust() && byte == b'#') {
                    self.punct();
                } else {
                    return Err(Stop::Doubt);
                }
            }
        }
        Ok(())
    }

    /// White space outside ASCII that does not end a line.
    fn space(&self, c: char) -> bool {
        if self.rust() {
            matches!(
                c,
                '\u{85}' | '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}'
            ) || (c == '\u{feff}' && self.at == 0)
        } else {
            c == '\u{feff}'
                || (c.is_whitespace() && !matches!(c, '\r' | '\u{85}' | '\u{2028}' | '\u{2029}'))
        }
    }

    /// `if`, `while`, `for`, `with` or `for await`, as a statement.
    fn statement_word(&self, index: usize) -> bool {
        let words = &["if", "while", "for", "with"];
        let awaited = index > 0
            && index < self.out.len()
            && self.out.is_word(index, &["await"])
            && self.out.is_word(index - 1, &["for"]);
        (self.out.is_word(index, words) && !self.out.follows_dot(index)) || awaited
    }

    fn word(&mut self, from: usize) {
        let start = self.at;
        self.at = self.name_end(from);
        self.push(Kind::Word, start);
    }

    fn punct(&mut self) {
        let start = self.at;
        let length = OPERATORS
            .iter()
            .find(|operator| self.rest().starts_with(**operator))
            .map_or(1, |operator| operator.len());
        self.at += length;
        self.push(Kind::Punct, start);
    }

    fn number(&mut self) {
        let start = self.at;
        let digits = |lexer: &mut Self| {
            while lexer
                .byte(0)
                .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                lexer.at += 1;
            }
        };
        digits(self);
        // Not `1..2` or `1.max(2)`.
        if self.byte(0) == Some(b'.')
            && !self
                .char_at(self.at + 1)
                .is_some_and(|c| c == '.' || starts_name(c))
        {
            self.at += 1;
            digits(self);
        }
        let exponent = matches!(self.out.text.as_bytes()[self.at - 1], b'e' | b'E');
        if exponent
            && matches!(self.byte(0), Some(b'+' | b'-'))
            && self.byte(1).is_some_and(|b| b.is_ascii_digit())
        {
            self.at += 1;
            digits(self);
        }
        self.push(Kind::Number, start);
    }

    fn line_comment(&mut self) -> Result<(), Stop> {
        let start = self.at;
        let line = self.rest();
        let line = &line[..line.find('\n').unwrap_or(line.len())];
        // Other characters that end a line in JavaScript would end the comment.
        let shown = line.strip_suffix('\r').unwrap_or(line);
        if !self.rust() && shown.contains(['\r', '\u{2028}', '\u{2029}']) {
            return Err(Stop::Doubt);
        }
        self.at += shown.len();
        self.out.comments.push((start, self.at));
        Ok(())
    }

    /// Rust comments can contain others.
    fn block_comment(&mut self) -> Result<(), Stop> {
        let start = self.at;
        let mut depth = 1;
        self.at += 2;
        while depth > 0 {
            match (self.byte(0).ok_or(Stop::Doubt)?, self.byte(1)) {
                (b'*', Some(b'/')) => {
                    depth -= 1;
                    self.at += 2;
                }
                (b'/', Some(b'*')) if self.rust() => {
                    depth += 1;
                    self.at += 2;
                }
                (byte, _) => {
                    self.breaks |= byte == b'\n';
                    self.at += 1;
                }
            }
        }
        self.out.comments.push((start, self.at));
        Ok(())
    }

    /// A string from `start`, with the position at its quote.
    fn string(&mut self, start: usize) -> Result<(), Stop> {
        let quote = self.byte(0);
        self.at += 1;
        loop {
            let byte = self.byte(0).ok_or(Stop::Doubt)?;
            self.at += 1;
            match byte {
                _ if Some(byte) == quote => break,
                b'\\' if self.rest().starts_with("\r\n") => self.at += 2,
                b'\\' => self.at += self.char_at(self.at).ok_or(Stop::Doubt)?.len_utf8(),
                b'\n' | b'\r' if !self.rust() => return Err(Stop::Doubt),
                _ => {}
            }
        }
        self.push(Kind::Text, start);
        Ok(())
    }

    /// The text of a template up to its end or the next `${`.
    fn template(&mut self, open: usize) -> Result<(), Stop> {
        loop {
            let start = self.at;
            let byte = self.byte(0).ok_or(Stop::Doubt)?;
            self.at += 1;
            match byte {
                b'\\' => self.at += self.char_at(self.at).ok_or(Stop::Doubt)?.len_utf8(),
                b'`' => {
                    self.breaks = false;
                    self.close(open, start);
                    return Ok(());
                }
                b'$' if self.byte(0) == Some(b'{') => {
                    self.at += 1;
                    let open = self.push(Kind::Open, start);
                    self.open.push(Frame::Group(open));
                    return Ok(());
                }
                _ => {}
            }
        }
    }

    fn regex(&mut self, start: usize) -> Result<(), Stop> {
        self.at += 1;
        let mut class = false;
        loop {
            let c = self.char_at(self.at).ok_or(Stop::Doubt)?;
            self.at += c.len_utf8();
            match c {
                '\n' | '\r' | '\u{2028}' | '\u{2029}' => return Err(Stop::Doubt),
                '\\' if !matches!(self.byte(0), None | Some(b'\n' | b'\r')) => {
                    self.at += self.char_at(self.at).ok_or(Stop::Doubt)?.len_utf8();
                }
                '[' => class = true,
                ']' => class = false,
                '/' if !class => break,
                _ => {}
            }
        }
        self.at = self.name_end(self.at);
        self.push(Kind::Text, start);
        Ok(())
    }

    /// `r"..."`, `b'x'`, `r#name` and similar, or an ordinary name.
    fn rust_prefix(&mut self, start: usize) -> Result<(), Stop> {
        let rest = self.rest();
        for prefix in ["br", "cr", "r"] {
            let Some(raw) = rest.strip_prefix(prefix) else {
                continue;
            };
            // The language allows up to 255.
            let hashes = raw.bytes().take(256).take_while(|&b| b == b'#').count();
            if raw.as_bytes().get(hashes) == Some(&b'"') {
                self.at += prefix.len() + hashes + 1;
                return self.raw_string(start, hashes);
            }
        }
        if rest.starts_with("b\"") || rest.starts_with("c\"") {
            self.at += 1;
            return self.string(start);
        }
        if rest.starts_with("b'") {
            self.at += 1;
            return self.quote(start);
        }
        if rest.starts_with("r#") && self.char_at(start + 2).is_some_and(starts_name) {
            self.at = self.name_end(start + 2);
            self.push(Kind::RawWord, start);
        } else {
            self.word(start);
        }
        Ok(())
    }

    fn raw_string(&mut self, start: usize, hashes: usize) -> Result<(), Stop> {
        loop {
            self.at += self.rest().find('"').ok_or(Stop::Doubt)? + 1;
            let found = self.rest().bytes().take(hashes);
            let found = found.take_while(|&b| b == b'#').count();
            self.at += found;
            if found == hashes {
                self.push(Kind::Text, start);
                return Ok(());
            }
        }
    }

    /// A character or a lifetime from `start`, with the position at its quote.
    fn quote(&mut self, start: usize) -> Result<(), Stop> {
        self.at += 1;
        let c = self.char_at(self.at).ok_or(Stop::Doubt)?;
        self.at += c.len_utf8();
        if c == '\\' {
            let escape = self.char_at(self.at).ok_or(Stop::Doubt)?;
            self.at += escape.len_utf8();
            match escape {
                'x' => self.at += 2,
                'u' => {
                    self.at += self
                        .rest()
                        .bytes()
                        .take(12)
                        .position(|b| b == b'}')
                        .ok_or(Stop::Doubt)?
                        + 1
                }
                _ => {}
            }
            if self.byte(0) != Some(b'\'') {
                return Err(Stop::Doubt);
            }
            self.at += 1;
        } else if !matches!(c, '\'' | '\n' | '\r' | '\t') && self.byte(0) == Some(b'\'') {
            self.at += 1;
        } else if starts_name(c) && c != '$' {
            self.at = self.name_end(self.at);
        } else {
            return Err(Stop::Doubt);
        }
        self.push(Kind::Text, start);
        Ok(())
    }

    /// `<` where JSX is possible: an operator, type parameters, or an element.
    fn less_than(&mut self) -> Result<(), Stop> {
        // A comment in some scripts.
        if self.rest().starts_with("<!--") {
            return Err(Stop::Doubt);
        }
        // The second half of `<<`.
        let last = self.out.len().wrapping_sub(1);
        if self.out.is_punct(last, "<") && self.out.tokens[last].end as usize == self.at {
            self.punct();
            return Ok(());
        }
        let element = self
            .char_at(self.at + 1)
            .is_some_and(|c| c == '>' || starts_name(c));
        match self.before() {
            Before::Value => self.punct(),
            Before::Unclear if element => return Err(Stop::Doubt),
            Before::Unclear => self.punct(),
            Before::Operator if self.type_parameters() => self.punct(),
            Before::Operator if element => self.element(),
            Before::Operator => return Err(Stop::Doubt),
        }
        Ok(())
    }

    /// Whether `<T,`, `<T extends X` or `<T =` follows, which no element begins
    /// with. An attribute can have the name `extends`.
    fn type_parameters(&self) -> bool {
        let word = |at: usize| {
            let start = self.space_end(at);
            let end = self.name_end(start);
            (&self.out.text[start..end], end)
        };
        let (mut name, mut end) = word(self.at + 1);
        if name == "const" {
            (name, end) = word(end);
        }
        if name.is_empty() {
            return false;
        }
        let next = |at| self.char_at(self.space_end(at));
        match word(end) {
            ("extends", end) => !matches!(next(end), None | Some('=' | '/' | '>')),
            ("", _) => matches!(next(end), Some(',' | '=')),
            _ => false,
        }
    }

    /// The `<` and name of an element.
    fn element(&mut self) {
        let start = self.at;
        self.at += 1;
        let outer = match self.open.last() {
            Some(Frame::Children(_)) => None,
            _ => Some(self.push(Kind::Open, start)),
        };
        let name = self.tag_name();
        self.open.push(Frame::Tag(Element { name, outer }));
    }

    fn tag_name(&mut self) -> (usize, usize) {
        let start = self.at;
        while self.byte(0).is_some_and(tag_name) {
            self.at += 1;
        }
        (start, self.at)
    }

    fn end_element(&mut self, element: Element) {
        match element.outer {
            Some(open) => {
                self.breaks = false;
                self.close(open, self.at - 1);
            }
            None => {
                self.open.pop();
            }
        }
    }

    /// One part of a tag after its name.
    fn tag(&mut self, element: Element) -> Result<(), Stop> {
        let start = self.at;
        let byte = self.byte(0).ok_or(Stop::Doubt)?;
        self.at += 1;
        match (byte, self.byte(0)) {
            (b'"' | b'\'', _) => {
                self.at += self.rest().find(byte as char).ok_or(Stop::Doubt)? + 1;
            }
            (b'{', _) => {
                let open = self.push(Kind::Open, start);
                self.open.push(Frame::Group(open));
            }
            (b'>', _) => {
                self.open.pop();
                self.open.push(Frame::Children(element));
            }
            (b'/', Some(b'>')) => {
                self.at += 1;
                self.end_element(element);
            }
            (b'/', Some(b'/' | b'*')) => {
                self.at = start;
                return if self.byte(1) == Some(b'/') {
                    self.line_comment()
                } else {
                    self.block_comment()
                };
            }
            _ if tag_name(byte) || byte == b'=' || byte.is_ascii_whitespace() => {}
            _ => return Err(Stop::Doubt),
        }
        Ok(())
    }

    /// The text of an element up to its end, or the next element or expression.
    fn children(&mut self, element: Element) -> Result<(), Stop> {
        let length = self.rest().find(['<', '{', '>', '}']).ok_or(Stop::Doubt)?;
        self.at += length;
        let start = self.at;
        if self.byte(0) == Some(b'{') {
            self.at += 1;
            let open = self.push(Kind::Open, start);
            self.open.push(Frame::Group(open));
        } else if self.rest().starts_with("</") {
            self.at = self.space_end(self.at + 2);
            let (from, to) = self.tag_name();
            let text = self.out.text;
            self.at = self.space_end(self.at);
            if text[from..to] != text[element.name.0..element.name.1] || self.byte(0) != Some(b'>')
            {
                return Err(Stop::Doubt);
            }
            self.at += 1;
            self.end_element(element);
        } else if self.byte(0) == Some(b'<')
            && self
                .char_at(start + 1)
                .is_some_and(|c| c == '>' || starts_name(c))
        {
            self.element();
        } else {
            return Err(Stop::Doubt);
        }
        Ok(())
    }
}

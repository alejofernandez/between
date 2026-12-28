//! The functions of one version of a source file, found by a small scanner
//! without a parser (ADR 0035). It never guesses: a file that it cannot read
//! with certainty has no functions at all.
use super::{Budget, DiffError};
use std::collections::BTreeMap;

mod rust;
mod script;
mod tokens;

use tokens::Tokens;

/// Containers inside each other. A Rust file with more of them is a doubt, and
/// no functions are read deeper inside TypeScript and JavaScript functions.
const MAX_DEPTH: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Language {
    Rust,
    TypeScript,
    /// TypeScript with JSX, where `<` has more meanings.
    Tsx,
    /// With or without JSX.
    JavaScript,
}

impl Language {
    pub(super) fn of(path: &[u8]) -> Option<Self> {
        let name = path.rsplit(|&byte| byte == b'/').next()?;
        let dot = name.iter().rposition(|&byte| byte == b'.')?;
        match &name[dot + 1..] {
            _ if dot == 0 => None,
            b"rs" => Some(Self::Rust),
            b"ts" | b"mts" | b"cts" => Some(Self::TypeScript),
            b"tsx" => Some(Self::Tsx),
            b"js" | b"mjs" | b"cjs" | b"jsx" => Some(Self::JavaScript),
            _ => None,
        }
    }

    fn jsx(self) -> bool {
        matches!(self, Self::Tsx | Self::JavaScript)
    }
}

/// Why a version has no functions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stop {
    Doubt,
    Budget(DiffError),
}

impl From<DiffError> for Stop {
    fn from(error: DiffError) -> Self {
        Self::Budget(error)
    }
}

/// What functions can be inside of. Both versions of a file share one set, so
/// that equal containers have equal numbers and no text is repeated.
#[derive(Default)]
pub(super) struct Containers {
    /// By the surrounding container, the separator and the own text. Equal keys
    /// give equal complete texts, and only they do.
    known: BTreeMap<(Option<usize>, &'static str, String), usize>,
    /// The surrounding container, what separates the two, the own text, and
    /// how many containers there are up to this one.
    all: Vec<(Option<usize>, &'static str, String, usize)>,
}

impl Containers {
    fn add(&mut self, parent: Option<usize>, separator: &'static str, text: String) -> usize {
        let next = self.all.len();
        // The outermost text is shown without a separator.
        let shown = parent.map_or("", |_| separator);
        let index = *self
            .known
            .entry((parent, shown, text.clone()))
            .or_insert(next);
        if index == next {
            let level = self.level(parent) + 1;
            self.all.push((parent, separator, text, level));
        }
        index
    }

    /// How many containers there are around something in this one.
    fn level(&self, container: Option<usize>) -> usize {
        container.map_or(0, |index| self.all[index].3)
    }

    /// The own text of the outermost container.
    pub(super) fn root(&self, container: usize) -> &str {
        let mut current = container;
        while let Some(parent) = self.all[current].0 {
            current = parent;
        }
        &self.all[current].2
    }

    /// The complete text, or `None` if it is longer than `limit` bytes.
    pub(super) fn text(&self, container: Option<usize>, limit: usize) -> Option<String> {
        let mut parts = Vec::new();
        let mut length = 0;
        let mut current = container;
        while let Some(index) = current {
            let (parent, separator, text, _) = &self.all[index];
            parts.push(text.as_str());
            length += text.len();
            if parent.is_some() {
                parts.push(separator);
                length += separator.len();
            }
            if length > limit {
                return None;
            }
            current = *parent;
        }
        parts.reverse();
        Some(parts.concat())
    }
}

/// A function is identified by its container and name.
pub(super) type Identity<'a> = (Option<usize>, &'a str);

/// Lines are counted from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Function<'a> {
    pub(super) identity: Identity<'a>,
    /// The first line with the comments, attributes and decorators above.
    pub(super) first: usize,
    /// The lines of the declaration itself, with its modifiers.
    pub(super) start: usize,
    pub(super) end: usize,
    /// Where its last token ends, in bytes.
    pub(super) token_end: usize,
}

pub(super) struct Scan<'a> {
    /// In the order of the file.
    pub(super) functions: Vec<Function<'a>>,
    /// Declarations with a name that are no function here, or not clearly one.
    /// The name existed, so a function with it in the other version is not new.
    pub(super) others: Vec<Identity<'a>>,
}

pub(super) fn scan<'a>(
    text: &'a str,
    language: Language,
    containers: &mut Containers,
    budget: &mut Budget<'_>,
) -> Result<Scan<'a>, Stop> {
    let tokens = Tokens::read(text, language, budget)?;
    let mut finder = Finder {
        tokens: &tokens,
        language,
        containers,
        budget,
        found: Scan {
            functions: Vec::new(),
            others: Vec::new(),
        },
    };
    match language {
        Language::Rust => finder.rust_items(0, tokens.len(), None, 0)?,
        _ => finder.statements()?,
    }
    Ok(finder.found)
}

struct Finder<'t, 'a, 'b, 'c> {
    tokens: &'t Tokens<'a>,
    language: Language,
    containers: &'t mut Containers,
    budget: &'b mut Budget<'c>,
    found: Scan<'a>,
}

impl<'a> Finder<'_, 'a, '_, '_> {
    /// Record the function between two tokens, both included.
    fn add(&mut self, identity: Identity<'a>, first: usize, last: usize) -> Result<(), Stop> {
        let start = self.tokens.tokens[first].start as usize;
        // The end of the last token is after it, and it is never empty.
        let end = self.tokens.tokens[last].end as usize - 1;
        let above = self.above(first)?;
        self.found.functions.push(Function {
            identity,
            first: self.tokens.line(above),
            start: self.tokens.line(start),
            end: self.tokens.line(end),
            token_end: end,
        });
        Ok(())
    }

    /// Where the comments, attributes and decorators directly above a token
    /// begin. A blank line or other code ends them.
    fn above(&mut self, token: usize) -> Result<usize, Stop> {
        let text = self.tokens.text;
        let mut token = token;
        let mut from = self.tokens.tokens[token].start as usize;
        // The last start that shares its line with no other code.
        let mut result = from;
        let comments = &self.tokens.comments;
        let mut comment = comments.partition_point(|&(start, _)| start < from);
        loop {
            self.budget.step()?;
            let code = token.checked_sub(1).map(|last| {
                let end = self.tokens.tokens[last].end as usize;
                (self.annotation(token), end)
            });
            let above = comment.checked_sub(1).map(|index| comments[index]);
            let (start, end) = match (above, code) {
                (Some((start, end)), code) if code.is_none_or(|(_, last)| last < end) => {
                    // This one describes what is around the function.
                    let inner = ["//!", "/*!"]
                        .iter()
                        .any(|kind| text[start..].starts_with(kind));
                    if inner && self.language == Language::Rust {
                        break;
                    }
                    comment -= 1;
                    (start, end)
                }
                (_, Some((Some(first), end))) => {
                    token = first;
                    let start = self.tokens.tokens[first].start as usize;
                    // A comment inside belongs to it.
                    comment = comments.partition_point(|&(at, _)| at < start);
                    (start, end)
                }
                _ => break,
            };
            if text[end..from]
                .bytes()
                .filter(|&byte| byte == b'\n')
                .count()
                > 1
            {
                break;
            }
            from = start;
            if self.tokens.begins_line(from) {
                result = from;
            }
        }
        Ok(result)
    }

    /// The first token of an attribute or decorator that ends before `end`.
    fn annotation(&self, end: usize) -> Option<usize> {
        let tokens = self.tokens;
        let last = end.checked_sub(1)?;
        if self.language == Language::Rust {
            let open = tokens
                .group_start(last)
                .filter(|&at| tokens.opens(at, "["))?;
            return open.checked_sub(1).filter(|&at| tokens.is_punct(at, "#"));
        }
        let mut name = last;
        if let Some(open) = tokens.group_start(last) {
            if !tokens.opens(open, "(") {
                return None;
            }
            name = open.checked_sub(1)?;
        }
        // The limit keeps the search short. No real decorator needs more names.
        for _ in 0..16 {
            tokens.name(name)?;
            let before = name.checked_sub(1)?;
            if tokens.is_punct(before, "@") {
                return Some(before);
            }
            name = before
                .checked_sub(1)
                .filter(|_| tokens.is_punct(before, "."))?;
        }
        None
    }
}

#[cfg(test)]
pub(super) mod tests;

//! Functions of Rust: `fn` with a body, in modules, implementations and traits.
use super::{Finder, MAX_DEPTH, Stop};

const MODIFIERS: [&str; 7] = [
    "pub", "const", "async", "unsafe", "extern", "default", "safe",
];

/// The tokens of a header with the usual spaces, so that its layout in the file
/// does not matter.
fn header_text<'a>(tokens: impl Iterator<Item = &'a str>) -> String {
    let mut text = String::new();
    let mut last = "";
    for token in tokens {
        let open =
            matches!(token, "(" | "[") && !matches!(last, "for" | "impl" | "where" | "dyn" | "mut");
        let joined = matches!(
            last,
            "" | "<" | "(" | "[" | "&" | "::" | "." | "#" | "!" | "?" | "*"
        ) || matches!(token, "<" | ">" | ")" | "]" | "," | ";" | ":" | "::" | ".")
            || (open && last.ends_with(|c: char| c.is_alphanumeric() || c == '_'));
        if !joined {
            text.push(' ');
        }
        text.push_str(token);
        last = token;
    }
    text
}

impl Finder<'_, '_, '_, '_> {
    /// The items between two positions. This recurses once for each container.
    pub(super) fn rust_items(
        &mut self,
        from: usize,
        to: usize,
        container: Option<usize>,
        depth: usize,
    ) -> Result<(), Stop> {
        let tokens = self.tokens;
        let mut at = from;
        while at < to {
            self.budget.step()?;
            // `fn(` is a type.
            let function = tokens.is_word(at, &["fn"]);
            if let Some(name) = tokens.name(at + 1).filter(|_| function) {
                let end = self.header_end(at + 2, to)?;
                match tokens.group_end(end) {
                    Some(close) => {
                        let first = self.modifiers(at, from);
                        self.add((container, name), first, close)?;
                    }
                    None => self.found.others.push((container, name)),
                }
                at = tokens.after(end);
            } else if tokens.is_word(at, &["mod", "impl", "trait"]) && self.begins_item(at) {
                let end = self.header_end(at + 1, to)?;
                if let Some(close) = tokens.group_end(end) {
                    if depth == MAX_DEPTH {
                        return Err(Stop::Doubt);
                    }
                    let header = header_text((at..end).map(|token| tokens.source(token)));
                    let inner = self.containers.add(container, " > ", header);
                    self.rust_items(end + 1, close, Some(inner), depth + 1)?;
                }
                at = tokens.after(end);
            } else {
                at = tokens.after(at);
            }
        }
        Ok(())
    }

    /// Not `-> impl Trait` and similar.
    fn begins_item(&self, at: usize) -> bool {
        let Some(last) = at.checked_sub(1) else {
            return true;
        };
        self.tokens.tokens[last].kind != super::tokens::Kind::Punct
            || self.tokens.is_punct(last, ";")
    }

    /// The `{` of the body, or the `;` of an item without one. A `{` between `<`
    /// and `>` is a constant.
    fn header_end(&mut self, from: usize, to: usize) -> Result<usize, Stop> {
        let tokens = self.tokens;
        let mut angles = 0usize;
        let mut at = from;
        while at < to {
            self.budget.step()?;
            if tokens.is_punct(at, "<") {
                angles += 1;
            } else if tokens.is_punct(at, ">") {
                angles = angles.checked_sub(1).ok_or(Stop::Doubt)?;
            } else if tokens.is_punct(at, ";") && angles == 0 {
                return Ok(at);
            } else if tokens.opens(at, "{") {
                if angles == 0 {
                    return Ok(at);
                }
                let constant = ["<", ",", "="]
                    .iter()
                    .any(|text| tokens.is_punct(at - 1, text));
                if !constant {
                    return Err(Stop::Doubt);
                }
            } else if tokens.is_punct(at, ";")
                || (tokens.is_word(at, &["fn"]) && tokens.name(at + 1).is_some())
            {
                return Err(Stop::Doubt);
            }
            at = tokens.after(at);
        }
        Err(Stop::Doubt)
    }

    /// The first modifier before `fn`.
    fn modifiers(&self, function: usize, from: usize) -> usize {
        let tokens = self.tokens;
        let mut first = function;
        while first > from {
            let last = first - 1;
            let visibility = tokens
                .group_start(last)
                .and_then(|open| open.checked_sub(1))
                .filter(|&at| at >= from && tokens.is_word(at, &["pub"]));
            // The name of a calling convention.
            let convention = last > from
                && tokens.is_word(last - 1, &["extern"])
                && tokens.source(last).ends_with(['"', '#']);
            if tokens.is_word(last, &MODIFIERS) {
                first = last;
            } else if let Some(visibility) = visibility {
                first = visibility;
            } else if convention {
                first = last - 1;
            } else {
                break;
            }
        }
        first
    }
}

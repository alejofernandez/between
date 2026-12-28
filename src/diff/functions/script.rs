//! Functions of TypeScript and JavaScript: declarations and constants at the top
//! level and the methods of classes there, and inside these functions, the ones
//! directly in their body and the methods of an object that they return.
//!
//! No semicolon is needed at the end of a line, so every search stops where a
//! statement can end.
use super::{
    Finder, Identity, MAX_DEPTH, Stop,
    tokens::{Before, Kind},
};

/// Tokens and groups that one search follows, so that the time stays linear.
/// What needs more is not clear.
const MAX_SEARCH: usize = 200;

const DECLARATION: [&str; 5] = ["export", "default", "declare", "async", "abstract"];
/// Words that begin a statement when they are first on their line.
const STATEMENT: [&str; 9] = [
    "export", "function", "const", "let", "var", "class", "async", "declare", "abstract",
];
const MEMBER: [&str; 11] = [
    "public",
    "private",
    "protected",
    "static",
    "override",
    "async",
    "get",
    "set",
    "abstract",
    "readonly",
    "declare",
];
/// Words of types that another type follows.
const TYPE_OPERATORS: [&str; 13] = [
    "is",
    "extends",
    "keyof",
    "readonly",
    "infer",
    "asserts",
    "typeof",
    "unique",
    "abstract",
    "new",
    "implements",
    "as",
    "satisfies",
];

impl<'a> Finder<'_, 'a, '_, '_> {
    /// The statements at the top level.
    pub(super) fn statements(&mut self) -> Result<(), Stop> {
        self.statements_in(0, self.tokens.len(), None, false)
    }

    /// The statements directly between two positions: of the file, or of the
    /// body of a function if `inner`.
    fn statements_in(
        &mut self,
        from: usize,
        end: usize,
        container: Option<usize>,
        inner: bool,
    ) -> Result<(), Stop> {
        let tokens = self.tokens;
        let mut begins = true;
        let mut at = from;
        while at < end {
            self.budget.step()?;
            begins |= (tokens.is_word(at, &STATEMENT) || tokens.is_word(at, &["return"]))
                && self.new_line(at);
            let returns = begins && tokens.is_word(at, &["return"]);
            // A `{` on the next line begins a block, not what is returned.
            let object = returns && tokens.opens(at + 1, "{") && !tokens.tokens[at + 1].breaks;
            if let Some(close) = tokens.group_end(at + 1).filter(|_| object) {
                self.object(at + 2, close, container)?;
                at = close + 1;
                continue;
            }
            if begins {
                if let Some(after) = self.decorator(at) {
                    at = after;
                    continue;
                }
                if let Some(after) = self.declaration(at, container, inner)? {
                    at = after;
                    continue;
                }
            }
            self.other_name(at, container);
            begins = tokens.is_punct(at, ";") || tokens.opens(at, "{");
            at = tokens.after(at);
        }
        Ok(())
    }

    /// Whether this token is on a new line, and no expression continues there.
    fn new_line(&self, at: usize) -> bool {
        self.tokens.tokens[at].breaks && self.tokens.before(at, self.language) != Before::Operator
    }

    /// Record a name that is declared or assigned, but not as a function here.
    fn other_name(&mut self, at: usize, container: Option<usize>) {
        let tokens = self.tokens;
        let Some(name) = tokens.name(at).filter(|_| !tokens.follows_dot(at)) else {
            return;
        };
        let assigned = ["=", ":"].iter().any(|text| tokens.is_punct(at + 1, text));
        let declared = at.checked_sub(1).is_some_and(|last| {
            tokens.is_word(last, &["function", "class", "const", "let", "var"])
                || (tokens.is_punct(last, "*")
                    && last > 0
                    && tokens.is_word(last - 1, &["function"]))
        });
        if assigned || declared {
            self.found.others.push((container, name));
        }
    }

    /// The position after `@name`, `@a.b(...)` or `@(...)`.
    fn decorator(&self, at: usize) -> Option<usize> {
        let tokens = self.tokens;
        let mut at = Some(at).filter(|&at| tokens.is_punct(at, "@"))? + 1;
        if tokens.opens(at, "(") {
            return Some(tokens.after(at));
        }
        tokens.name(at)?;
        while tokens.is_punct(at + 1, ".") && tokens.name(at + 2).is_some() {
            at += 2;
        }
        let call = tokens.opens(at + 1, "(");
        Some(if call { tokens.after(at + 1) } else { at + 1 })
    }

    /// The position after a declaration with functions, or `None`.
    fn declaration(
        &mut self,
        first: usize,
        container: Option<usize>,
        inner: bool,
    ) -> Result<Option<usize>, Stop> {
        let tokens = self.tokens;
        let mut at = first;
        // As in `export default abstract class`.
        while at < first + 3 && tokens.is_word(at, &DECLARATION) {
            at += 1;
            // Only `export` and `default` continue on the next line.
            let continues = tokens.is_word(at - 1, &["export", "default"]);
            if !continues && tokens.tokens.get(at).is_none_or(|next| next.breaks) {
                return Ok(None);
            }
        }
        if tokens.is_word(at, &["function"]) {
            let star = usize::from(tokens.is_punct(at + 1, "*"));
            let Some(name) = tokens.name(at + 1 + star) else {
                return Ok(None);
            };
            return self.function((container, name), first, at + 2 + star, inner);
        }
        // A class inside a function is not read.
        if tokens.is_word(at, &["class"]) && !inner {
            return self.class(at);
        }
        if tokens.is_word(at, &["const", "let", "var"]) {
            let Some(name) = tokens.name(at + 1) else {
                return Ok(None);
            };
            let Some(last) = self.function_value(at + 2)? else {
                return Ok(None);
            };
            self.add_script((container, name), first, last, inner)?;
            return Ok(Some(last + 1));
        }
        Ok(None)
    }

    /// A function with its type parameters, parameters and body from `at`.
    fn function(
        &mut self,
        identity: Identity<'a>,
        first: usize,
        at: usize,
        inner: bool,
    ) -> Result<Option<usize>, Stop> {
        let Some(last) = self.function_end(at)? else {
            return Ok(None);
        };
        self.add_script(identity, first, last, inner)?;
        Ok(Some(last + 1))
    }

    /// Record a function and the ones directly in its body. An inner function
    /// of one line is only a name.
    fn add_script(
        &mut self,
        identity: Identity<'a>,
        first: usize,
        last: usize,
        inner: bool,
    ) -> Result<(), Stop> {
        let tokens = self.tokens;
        self.add(identity, first, last)?;
        let index = self.found.functions.len() - 1;
        let function = self.found.functions[index];
        if inner && function.start == function.end {
            self.found.functions.pop();
            self.found.others.push(identity);
            return Ok(());
        }
        let close = last - usize::from(tokens.is_punct(last, ";"));
        let body = tokens.group_start(close);
        let Some(open) = body.filter(|&open| tokens.opens(open, "{")) else {
            return Ok(());
        };
        // Each call reads inside one more container, so the calls are bounded.
        if self.containers.level(identity.0) >= MAX_DEPTH || function.end - function.first < 2 {
            return Ok(());
        }
        let container = self.containers.add(identity.0, ".", identity.1.to_owned());
        self.statements_in(open + 1, close, Some(container), true)
    }

    /// Methods and function properties of an object that is returned.
    fn object(&mut self, from: usize, to: usize, container: Option<usize>) -> Result<(), Stop> {
        let tokens = self.tokens;
        let Some(owner) = container else {
            return Ok(());
        };
        let mut at = from;
        let mut begins = true;
        while at < to {
            self.budget.step()?;
            if begins {
                let property = tokens.name(at).filter(|_| tokens.is_punct(at + 1, ":"));
                if let Some(name) = property {
                    if let Some(last) = self.property_value(at + 2, to)? {
                        self.add_script((container, name), at, last, true)?;
                        at = last + 1;
                        begins = false;
                        continue;
                    }
                    self.found.others.push((container, name));
                } else if let Some(after) = self.member(at, owner, true)? {
                    at = after;
                    begins = false;
                    continue;
                }
            }
            begins = tokens.is_punct(at, ",");
            at = tokens.after(at);
        }
        Ok(())
    }

    /// The last token of a function that is the whole value of a property.
    fn property_value(&mut self, at: usize, to: usize) -> Result<Option<usize>, Stop> {
        let tokens = self.tokens;
        // `async` can also be the name of the only parameter.
        let asynchronous = tokens.is_word(at, &["async"]) && !tokens.is_punct(at + 1, "=>");
        let mut at = at + usize::from(asynchronous);
        let last = if tokens.is_word(at, &["function"]) {
            at += 1 + usize::from(tokens.is_punct(at + 1, "*"));
            at += usize::from(tokens.name(at).is_some());
            self.function_end(at)?
        } else {
            self.arrow(at)?
                .and_then(|arrow| tokens.group_end(arrow + 1))
        };
        Ok(last.filter(|last| last + 1 == to || tokens.is_punct(last + 1, ",")))
    }

    /// The `}` of a function from its type parameters or parameters on.
    fn function_end(&mut self, at: usize) -> Result<Option<usize>, Stop> {
        let Some(mut at) = self.parameters_end(at)? else {
            return Ok(None);
        };
        if self.tokens.is_punct(at, ":") {
            let Some(body) = self.type_end(at + 1, "{")? else {
                return Ok(None);
            };
            at = body;
        }
        let body = self.tokens.opens(at, "{");
        Ok(self.tokens.group_end(at).filter(|_| body))
    }

    /// The position after `<...>`, if any, and `(...)`.
    fn parameters_end(&mut self, at: usize) -> Result<Option<usize>, Stop> {
        let mut at = at;
        if self.tokens.is_punct(at, "<") {
            let Some(end) = self.type_end(at + 1, ">")? else {
                return Ok(None);
            };
            at = end + 1;
        }
        let parameters = self.tokens.opens(at, "(");
        Ok(parameters.then(|| self.tokens.after(at)))
    }

    /// Whether a type must follow the token before this position.
    fn needs_type(&self, at: usize) -> bool {
        let last = at - 1;
        match self.tokens.tokens[last].kind {
            Kind::Punct => !self.tokens.is_punct(last, ">"),
            Kind::Word => self.tokens.is_word(last, &TYPE_OPERATORS),
            Kind::Open => true,
            _ => false,
        }
    }

    /// Follow types from `at` to the first `stop` that is not part of them. If
    /// something else ends them, or nothing does, the declaration is not clear.
    fn type_end(&mut self, at: usize, stop: &str) -> Result<Option<usize>, Stop> {
        let tokens = self.tokens;
        let mut angles = 0usize;
        let mut at = at;
        for _ in 0..MAX_SEARCH {
            if at >= tokens.len() {
                break;
            }
            self.budget.step()?;
            let here = angles == 0;
            let needed = self.needs_type(at)
                || ((!here || stop == ">") && tokens.is_word(at - 1, &["const"]));
            let breaks = tokens.tokens[at].breaks;
            match tokens.tokens[at].kind {
                Kind::Punct => match tokens.source(at) {
                    text if here && text == stop => return Ok(Some(at)),
                    "<" => angles += 1,
                    ">" if angles > 0 => angles -= 1,
                    // Between type parameters, and before the default of one.
                    "," | "=" if !here || stop == ">" => {}
                    "|" | "&" | "?" | ":" | "." | "=>" | "-" => {}
                    _ => return Ok(None),
                },
                Kind::Open => match tokens.source(at) {
                    "{" if !needed => return Ok(Some(at).filter(|_| here && stop == "{")),
                    // The parameters of a function type.
                    "(" if !needed && !tokens.is_punct(at - 1, ">") => return Ok(None),
                    "[" if !needed && breaks => return Ok(None),
                    "(" | "[" | "{" => {}
                    _ if needed && tokens.opens(at, "`") => {}
                    _ => return Ok(None),
                },
                // `extends`, `is` and `implements` stand between two types.
                Kind::Word => {
                    let between = tokens.is_word(at, &["extends", "is", "implements"]);
                    if !needed && !between {
                        return Ok(None);
                    }
                }
                Kind::Close => return Ok(None),
                _ if !needed => return Ok(None),
                _ => {}
            }
            at = tokens.after(at);
        }
        Ok(None)
    }

    /// The last token of `= function` or `= arrow function` with nothing else in
    /// the statement, from after the name on.
    fn function_value(&mut self, at: usize) -> Result<Option<usize>, Stop> {
        let tokens = self.tokens;
        let mut at = at;
        if tokens.is_punct(at, ":") {
            let Some(end) = self.type_end(at + 1, "=")? else {
                return Ok(None);
            };
            at = end;
        }
        if !tokens.is_punct(at, "=") {
            return Ok(None);
        }
        at += 1;
        let function = |at| tokens.is_word(at, &["function"]);
        let asynchronous = tokens.is_word(at, &["async"])
            && !tokens.is_punct(at + 1, "=>")
            && tokens.tokens.get(at + 1).is_some_and(|next| !next.breaks);
        at += usize::from(asynchronous);
        let last = if function(at) {
            at += 1 + usize::from(tokens.is_punct(at + 1, "*"));
            at += usize::from(tokens.name(at).is_some());
            self.function_end(at)?
        } else {
            let Some(arrow) = self.arrow(at)? else {
                return Ok(None);
            };
            if tokens.opens(arrow + 1, "{") {
                tokens.group_end(arrow + 1)
            } else {
                // Without braces, only a semicolon shows the end.
                return self.expression_end(arrow + 1);
            }
        };
        Ok(last.and_then(|last| self.statement_end(last)))
    }

    /// The `=>` after the parameters of an arrow function.
    fn arrow(&mut self, at: usize) -> Result<Option<usize>, Stop> {
        let tokens = self.tokens;
        let mut arrow = at + 1;
        if tokens.name(at).is_none() {
            let Some(end) = self.parameters_end(at)? else {
                return Ok(None);
            };
            arrow = end;
            if tokens.is_punct(end, ":") {
                let Some(end) = self.type_end(end + 1, "=>")? else {
                    return Ok(None);
                };
                arrow = end;
            }
        }
        Ok(Some(arrow).filter(|&at| tokens.is_punct(at, "=>")))
    }

    /// The end of a statement whose value ends with `last`, with its semicolon.
    /// `None` if the value can continue.
    fn statement_end(&self, last: usize) -> Option<usize> {
        let tokens = self.tokens;
        let next = last + 1;
        if tokens.is_punct(next, ";") {
            return Some(next);
        }
        let Some(token) = tokens.tokens.get(next) else {
            return Some(last);
        };
        let ends = match token.kind {
            Kind::Punct => tokens.is_punct(next, "@"),
            Kind::Open => false,
            _ => !tokens.is_word(next, &["in", "instanceof"]),
        };
        (token.breaks && ends).then_some(last)
    }

    /// The semicolon after an expression, if nothing before it can end the
    /// statement and no second name is declared.
    fn expression_end(&mut self, from: usize) -> Result<Option<usize>, Stop> {
        let tokens = self.tokens;
        let mut at = from;
        for _ in 0..MAX_SEARCH {
            if at >= tokens.len() {
                break;
            }
            self.budget.step()?;
            if at > from {
                if tokens.is_punct(at, ";") {
                    return Ok(Some(at));
                }
                let breaks = tokens.tokens[at].breaks;
                // These are also names, so what follows must be on their line.
                let operator = tokens.is_word(
                    at - 1,
                    &["await", "yield", "as", "satisfies", "keyof", "readonly"],
                ) && !tokens.follows_dot(at - 1);
                let complete =
                    tokens.before(at, self.language) != Before::Operator && (breaks || !operator);
                let infix = tokens.is_word(at, &["in", "instanceof"])
                    || (tokens.is_word(at, &["as", "satisfies"]) && !breaks);
                let starts = match tokens.tokens[at].kind {
                    Kind::Punct if breaks => ["++", "--", "@"].contains(&tokens.source(at)),
                    Kind::Punct => false,
                    Kind::Open => tokens.opens(at, "{") || tokens.opens(at, "<"),
                    _ => !infix && !tokens.follows_dot(at),
                };
                if complete && starts {
                    return Ok(None);
                }
            }
            if tokens.is_punct(at, ",") || tokens.is_punct(at, ";") {
                return Ok(None);
            }
            at = tokens.after(at);
        }
        Ok(None)
    }

    /// The position after a class with a name, from `class` on.
    fn class(&mut self, at: usize) -> Result<Option<usize>, Stop> {
        let tokens = self.tokens;
        let named = !tokens.is_word(at + 1, &["extends", "implements"]);
        let Some(name) = tokens.name(at + 1).filter(|_| named) else {
            return Ok(None);
        };
        let Some(body) = self.class_body(at + 2)? else {
            return Ok(None);
        };
        let Some(end) = tokens.group_end(body) else {
            return Ok(None);
        };
        let container = self.containers.add(None, "", name.to_owned());
        self.members(body + 1, end, container)?;
        Ok(Some(end + 1))
    }

    /// The `{` of a class after its type parameters and what it extends.
    fn class_body(&mut self, from: usize) -> Result<Option<usize>, Stop> {
        let tokens = self.tokens;
        let mut at = from;
        if tokens.is_punct(at, "<") {
            let Some(end) = self.type_end(at + 1, ">")? else {
                return Ok(None);
            };
            at = end + 1;
        }
        let mut angles = 0usize;
        for _ in 0..MAX_SEARCH {
            if at >= tokens.len() || tokens.is_word(at, &["class", "function"]) {
                break;
            }
            self.budget.step()?;
            // `extends mixin(A)<B>` is an expression, and the rest are types.
            let needed = self.needs_type(at) && at > from;
            match tokens.source(at) {
                "{" if !needed => return Ok(Some(at).filter(|_| angles == 0)),
                "<" if tokens.is_punct(at, "<") => angles += 1,
                ">" => {
                    let Some(fewer) = angles.checked_sub(1) else {
                        return Ok(None);
                    };
                    angles = fewer;
                }
                ";" | "=" | "=>" => return Ok(None),
                _ => {
                    let between = tokens.is_word(at, &["extends", "implements"]);
                    if tokens.name(at).is_some() && !needed && !between {
                        return Ok(None);
                    }
                }
            }
            at = tokens.after(at);
        }
        Ok(None)
    }

    /// The methods, accessors and constructor of a class.
    fn members(&mut self, from: usize, to: usize, class: usize) -> Result<(), Stop> {
        let tokens = self.tokens;
        let mut begins = true;
        let mut at = from;
        while at < to {
            self.budget.step()?;
            begins |= tokens.name(at).is_some() && self.new_line(at);
            if begins {
                if let Some(after) = self.decorator(at) {
                    at = after;
                    continue;
                }
                if let Some(after) = self.member(at, class, false)? {
                    at = after;
                    continue;
                }
            }
            begins = tokens.is_punct(at, ";") || tokens.opens(at, "{");
            at = tokens.after(at);
        }
        Ok(())
    }

    /// The position after a member with a body, or `None`. The members of an
    /// object that a function returns are `inner`.
    fn member(&mut self, first: usize, class: usize, inner: bool) -> Result<Option<usize>, Stop> {
        let tokens = self.tokens;
        let mut at = first;
        let mut kinds = Vec::new();
        while tokens.is_word(at, &MEMBER)
            && (tokens.name(at + 1).is_some() || tokens.is_punct(at + 1, "*"))
        {
            self.budget.step()?;
            // Only these continue on the next line. Any other word is a field.
            let kind = ["static", "get", "set"]
                .into_iter()
                .find(|kind| tokens.is_word(at, &[kind]));
            if kind.is_none() && tokens.tokens[at + 1].breaks {
                return Ok(None);
            }
            // A word can only repeat in a file that is not valid.
            if kind.is_some_and(|kind| kinds.contains(&kind)) {
                return Ok(None);
            }
            kinds.extend(kind);
            at += 1;
        }
        at += usize::from(tokens.is_punct(at, "*"));
        let Some(name) = tokens.name(at) else {
            return Ok(None);
        };
        let container = if kinds.is_empty() {
            class
        } else {
            self.containers.add(Some(class), " ", kinds.join(" "))
        };
        let identity = (Some(container), name);
        let after = self.function(identity, first, at + 1, inner)?;
        if after.is_none() {
            self.found.others.push(identity);
        }
        Ok(after)
    }
}

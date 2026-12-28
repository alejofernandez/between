//! Which functions were added, removed or changed by a text diff (ADR 0035).
//! A function that does not clearly match one of the three gets no label, and
//! its lines count as other changes, or as those of the function around it.
use super::{
    Budget, DiffError, Hunk, LineKind,
    functions::{Containers, Function, Identity, Language, Scan, Stop, scan},
};
use std::collections::BTreeMap;

/// Above any of these there is no outline. It is never shortened.
pub(crate) const MAX_FUNCTIONS: usize = 200;
/// Bytes of a name, and of a container.
pub(crate) const MAX_NAME: usize = 256;
/// Functions inside one with more lines are named.
const MIN_OUTER: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Change {
    Removed,
    Added,
    Changed,
}

/// The first and last line in one version, counted from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) start: usize,
    pub(crate) end: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) deletions: usize,
    pub(crate) additions: usize,
}

pub(crate) struct ChangedFunction {
    pub(crate) change: Change,
    pub(crate) name: String,
    /// Empty if it is inside nothing.
    pub(crate) container: String,
    pub(crate) old: Option<Span>,
    pub(crate) new: Option<Span>,
    pub(crate) counts: Counts,
}

pub(crate) struct Outline {
    /// In the order of the diff.
    pub(crate) functions: Vec<ChangedFunction>,
    /// The changed lines in none of the functions.
    pub(crate) other: Counts,
    /// The same without inner functions, if some are listed. It takes the place
    /// of an outline that is too long to send.
    pub(crate) outer: Option<Box<Outline>>,
}

/// Sums over the lines of one version. Index `n` is for the first `n` lines.
struct Side {
    changed: Vec<usize>,
    /// Unchanged lines with a letter or digit. The same number means the same
    /// line in both versions.
    kept: Vec<usize>,
    /// The place of each line in the complete diff.
    place: Vec<usize>,
}

impl Side {
    fn new() -> Self {
        Self {
            changed: vec![0],
            kept: vec![0],
            place: Vec::new(),
        }
    }

    fn push(&mut self, place: usize, changed: bool, kept: bool) {
        self.changed
            .push(self.changed[self.place.len()] + usize::from(changed));
        self.kept
            .push(self.kept[self.place.len()] + usize::from(kept));
        self.place.push(place);
    }

    /// Changed lines with the comments above the function.
    fn changed(&self, function: &Function<'_>) -> usize {
        self.changed[function.end] - self.changed[function.first - 1]
    }

    /// The unchanged lines of the declaration itself.
    fn kept(&self, function: &Function<'_>) -> (usize, usize) {
        (self.kept[function.start - 1], self.kept[function.end])
    }

    fn keeps_none(&self, function: &Function<'_>) -> bool {
        let (from, to) = self.kept(function);
        from == to
    }
}

/// Follow every line of the complete diff, also outside of its hunks.
fn sides(new: &str, hunks: &[Hunk<'_>], budget: &mut Budget<'_>) -> Result<[Side; 2], Stop> {
    let mut sides = [Side::new(), Side::new()];
    let mut place = 0;
    let mut unchanged = |sides: &mut [Side; 2], place: &mut usize, line: &str| {
        let kept = line.chars().any(char::is_alphanumeric);
        for side in sides {
            side.push(*place, false, kept);
        }
        *place += 1;
        budget.steps(line.len())
    };
    // Every unchanged line is a line of the new version.
    let mut lines = new.split_inclusive('\n');
    for hunk in hunks {
        while sides[1].place.len() < hunk.new.lines_before() {
            let line = lines.next().ok_or(Stop::Doubt)?;
            unchanged(&mut sides, &mut place, line)?;
        }
        for line in &hunk.lines {
            let side = match line.kind {
                LineKind::Context => {
                    let line = lines.next().ok_or(Stop::Doubt)?;
                    unchanged(&mut sides, &mut place, line)?;
                    continue;
                }
                LineKind::Deletion => 0,
                LineKind::Addition => {
                    lines.next();
                    1
                }
            };
            sides[side].push(place, true, false);
            place += 1;
        }
    }
    for line in lines {
        unchanged(&mut sides, &mut place, line)?;
    }
    Ok(sides)
}

/// Where a function is in each version.
#[derive(Default)]
struct Found {
    count: [usize; 2],
    index: [usize; 2],
}

/// What is known about both versions before any function gets a label.
struct Versions<'a> {
    containers: Containers,
    scans: [Scan<'a>; 2],
    sides: [Side; 2],
    lines: [Vec<&'a str>; 2],
    found: BTreeMap<Identity<'a>, Found>,
    /// For each function of each version, the innermost one around it.
    parents: [Vec<Option<usize>>; 2],
}

struct Labeled<'a> {
    identity: Identity<'a>,
    change: Change,
    pair: [Option<Function<'a>>; 2],
}

/// The lines of a listed function inside another one, in one version.
struct Inner {
    first: usize,
    end: usize,
    /// The changed lines.
    taken: usize,
    /// Whether the inner function is in both versions.
    both: bool,
}

pub(super) fn outline(
    texts: [&str; 2],
    language: Language,
    hunks: &[Hunk<'_>],
    budget: &mut Budget<'_>,
) -> Result<Option<Outline>, Stop> {
    let versions = Versions::read(texts, language, hunks, budget)?;
    let Some((mut outline, nested)) = versions.outline(true, budget)? else {
        return Ok(versions.outline(false, budget)?.map(|(outline, _)| outline));
    };
    if nested {
        outline.outer = match versions.outline(false, budget) {
            Ok(outer) => outer.map(|(outline, _)| Box::new(outline)),
            Err(stop @ Stop::Budget(DiffError::Cancelled)) => return Err(stop),
            // The outline with inner functions is complete without it.
            Err(_) => None,
        };
    }
    Ok(Some(outline))
}

impl<'a> Versions<'a> {
    fn read(
        texts: [&'a str; 2],
        language: Language,
        hunks: &[Hunk<'_>],
        budget: &mut Budget<'_>,
    ) -> Result<Self, Stop> {
        let mut containers = Containers::default();
        let old = scan(texts[0], language, &mut containers, budget)?;
        let new = scan(texts[1], language, &mut containers, budget)?;
        let scans = [old, new];
        let sides = sides(texts[1], hunks, budget)?;
        let mut found = BTreeMap::<Identity<'_>, Found>::new();
        for (side, scan) in scans.iter().enumerate() {
            for (index, function) in scan.functions.iter().enumerate() {
                budget.step()?;
                // Both versions have all their lines in the diff.
                if function.end > sides[side].place.len() {
                    return Err(Stop::Doubt);
                }
                let found = found.entry(function.identity).or_default();
                found.count[side] += 1;
                found.index[side] = index;
            }
        }
        let lines = texts.map(|text| text.split_inclusive('\n').collect::<Vec<_>>());
        let parents = [parents(&scans[0], budget)?, parents(&scans[1], budget)?];
        Ok(Self {
            containers,
            scans,
            sides,
            lines,
            found,
            parents,
        })
    }

    /// The outline, and whether a listed function is inside a function.
    /// Without `inner`, no function inside another one is listed.
    fn outline(
        &self,
        inner: bool,
        budget: &mut Budget<'_>,
    ) -> Result<Option<(Outline, bool)>, Stop> {
        let doubt = self.doubts(inner, budget)?;
        let labeled = self.labels(&doubt, budget)?;
        let label = self.by_function(&labeled, budget)?;
        let mut keep = self.whole(&labeled, &label, budget)?;
        let own = self.divide(&labeled, &label, &mut keep, budget)?;
        let Some(nested) = self.nesting(&labeled, &label, &keep, budget)? else {
            return Ok(None);
        };
        let listed = labeled
            .into_iter()
            .zip(own)
            .zip(keep)
            .filter_map(|(label, keep)| keep.then_some(label))
            .collect::<Vec<_>>();
        Ok(self.build(listed).map(|outline| (outline, nested)))
    }

    /// The functions that are not clear in each version.
    fn doubts(&self, inner: bool, budget: &mut Budget<'_>) -> Result<[Vec<bool>; 2], Stop> {
        let mut doubt = [Vec::new(), Vec::new()];
        for (side, doubt) in doubt.iter_mut().enumerate() {
            let functions = &self.scans[side].functions;
            let shared = shared_lines(&self.scans[side], &self.parents[side], budget)?;
            for (index, function) in functions.iter().enumerate() {
                budget.step()?;
                let one = &self.found[&function.identity];
                // What is inside a function that is not clear, is not clear
                // either, and the functions inside a short one are not named.
                let inside = self.parents[side][index].is_some_and(|parent| {
                    !inner || doubt[parent] || !self.long(side, &functions[parent])
                });
                doubt.push(one.count[side] > 1 || shared[index] || inside);
            }
        }
        Ok(doubt)
    }

    /// Whether the version of a function with more lines has enough of them to
    /// name what is inside.
    fn long(&self, side: usize, function: &Function<'_>) -> bool {
        let lines = |function: &Function<'_>| function.end - function.first + 1;
        let found = &self.found[&function.identity];
        let other = (found.count[1 - side] == 1)
            .then(|| &self.scans[1 - side].functions[found.index[1 - side]]);
        lines(function).max(other.map_or(0, lines)) > MIN_OUTER
    }

    /// The functions with a label, before their lines are counted.
    fn labels(
        &self,
        doubt: &[Vec<bool>; 2],
        budget: &mut Budget<'_>,
    ) -> Result<Vec<Labeled<'a>>, Stop> {
        let mut labeled = Vec::new();
        for (identity, found) in &self.found {
            budget.step()?;
            let function = |side: usize| {
                let index = found.index[side];
                (found.count[side] == 1).then(|| self.scans[side].functions[index])
            };
            // It is not clear which lines belong to a function that shares one.
            let unclear = (0..2).any(|side| {
                found.count[side] > 1 || (found.count[side] == 1 && doubt[side][found.index[side]])
            });
            if unclear {
                continue;
            }
            let pair = [function(0), function(1)];
            if let Some(change) = self.change(&pair, budget)? {
                let identity = *identity;
                labeled.push(Labeled {
                    identity,
                    change,
                    pair,
                });
            }
        }
        self.not_hidden(&mut labeled, budget)?;
        Ok(labeled)
    }

    fn change(
        &self,
        pair: &[Option<Function<'a>>; 2],
        budget: &mut Budget<'_>,
    ) -> Result<Option<Change>, Stop> {
        let [old_side, new_side] = &self.sides;
        Ok(match pair {
            [None, Some(new)] if new_side.keeps_none(new) => Some(Change::Added),
            [Some(old), None] if old_side.keeps_none(old) => Some(Change::Removed),
            [Some(old), Some(new)] => {
                let (old_kept, new_kept) = (old_side.kept(old), new_side.kept(new));
                let common = old_kept.0.max(new_kept.0) < old_kept.1.min(new_kept.1);
                budget.steps(new.end - new.first + 1)?;
                // The diff can take the last `}` of a function that did not change
                // from the one after it, so the text decides too.
                let changed = old_side.changed(old) + new_side.changed(new) > 0
                    && self.lines[0][old.first - 1..old.end]
                        != self.lines[1][new.first - 1..new.end];
                // Rewritten: the same numbers, without a line in common, mean that
                // neither has an unchanged line and none stands between them.
                ((common || old_kept == new_kept) && changed).then_some(Change::Changed)
            }
            _ => None,
        })
    }

    /// The other version can have the same name in a form that is not clear.
    fn not_hidden(
        &self,
        labeled: &mut Vec<Labeled<'a>>,
        budget: &mut Budget<'_>,
    ) -> Result<(), Stop> {
        let mut hidden = [Vec::new(), Vec::new()];
        for (side, scan) in self.scans.iter().enumerate() {
            budget.steps(scan.others.len())?;
            hidden[side].extend(scan.others.iter().copied());
            hidden[side].sort_unstable();
        }
        labeled.retain(|label| {
            let hidden = match label.change {
                Change::Added => &hidden[0],
                Change::Removed => &hidden[1],
                Change::Changed => return true,
            };
            let identity = label.identity;
            let root = identity
                .0
                .map(|container| (None, self.containers.root(container)));
            [Some(identity), root]
                .into_iter()
                .flatten()
                .all(|identity| hidden.binary_search(&identity).is_err())
        });
        Ok(())
    }

    /// For each function of each version, its place among the labeled ones.
    fn by_function(
        &self,
        labeled: &[Labeled<'_>],
        budget: &mut Budget<'_>,
    ) -> Result<[Vec<Option<usize>>; 2], Stop> {
        let mut label = [0, 1].map(|side: usize| vec![None; self.scans[side].functions.len()]);
        for (index, one) in labeled.iter().enumerate() {
            budget.step()?;
            for (side, label) in label.iter_mut().enumerate() {
                if one.pair[side].is_some() {
                    label[self.found[&one.identity].index[side]] = Some(index);
                }
            }
        }
        Ok(label)
    }

    /// A function that is added or removed as a whole is not divided, so
    /// nothing inside it is listed.
    fn whole(
        &self,
        labeled: &[Labeled<'_>],
        label: &[Vec<Option<usize>>; 2],
        budget: &mut Budget<'_>,
    ) -> Result<Vec<bool>, Stop> {
        let mut keep = vec![true; labeled.len()];
        for (side, label) in label.iter().enumerate() {
            let mut whole = vec![false; self.scans[side].functions.len()];
            for index in 0..whole.len() {
                budget.step()?;
                let above = self.parents[side][index].is_some_and(|parent| whole[parent]);
                let mine = label[index];
                if let Some(mine) = mine.filter(|_| above) {
                    keep[mine] = false;
                }
                whole[index] =
                    above || mine.is_some_and(|mine| labeled[mine].change != Change::Changed);
            }
        }
        Ok(keep)
    }

    /// The closest function around a labeled one, in one version, that stays
    /// listed.
    fn around(
        &self,
        one: &Labeled<'_>,
        side: usize,
        label: &[Vec<Option<usize>>; 2],
        keep: &[bool],
        budget: &mut Budget<'_>,
    ) -> Result<Option<usize>, Stop> {
        let mut parent = self.parents[side][self.found[&one.identity].index[side]];
        while let Some(at) = parent {
            budget.step()?;
            if let Some(outer) = label[side][at].filter(|&outer| keep[outer]) {
                return Ok(Some(outer));
            }
            parent = self.parents[side][at];
        }
        Ok(None)
    }

    /// The changed lines that belong to each labeled function itself. A changed
    /// function without any is not listed.
    fn divide(
        &self,
        labeled: &[Labeled<'_>],
        label: &[Vec<Option<usize>>; 2],
        keep: &mut [bool],
        budget: &mut Budget<'_>,
    ) -> Result<Vec<Counts>, Stop> {
        // The innermost first: what is left of an outer one after the listed ones.
        let mut order = Vec::new();
        for (index, one) in labeled.iter().enumerate() {
            let side = usize::from(one.pair[1].is_some());
            let mut at = Some(self.found[&one.identity].index[side]);
            let mut depth = 0;
            while let Some(function) = at {
                budget.step()?;
                depth += 1;
                at = self.parents[side][function];
            }
            order.push((std::cmp::Reverse(depth), index));
        }
        order.sort_unstable();
        let mut own = vec![Counts::default(); labeled.len()];
        let mut inner = labeled
            .iter()
            .map(|_| [Vec::<Inner>::new(), Vec::new()])
            .collect::<Vec<_>>();
        for (_, index) in order {
            if !keep[index] {
                continue;
            }
            let one = &labeled[index];
            let mut rest = [Vec::new(), Vec::new()];
            for (side, rest) in rest.iter_mut().enumerate() {
                let Some(function) = one.pair[side] else {
                    continue;
                };
                let mut at = function.first;
                let mut count = self.sides[side].changed(&function);
                budget.steps(function.end - function.first + 1)?;
                inner[index][side].sort_unstable_by_key(|inner| inner.first);
                for inner in &inner[index][side] {
                    rest.extend_from_slice(&self.lines[side][at - 1..inner.first - 1]);
                    // Where one stands in both versions, a move past it is a change.
                    if inner.both {
                        rest.push("\0");
                    }
                    at = inner.end + 1;
                    count -= inner.taken;
                }
                rest.extend_from_slice(&self.lines[side][at - 1..function.end]);
                if side == 0 {
                    own[index].deletions = count;
                } else {
                    own[index].additions = count;
                }
            }
            let drop = one.change == Change::Changed
                && (own[index] == Counts::default() || rest[0] == rest[1]);
            keep[index] = !drop;
            // Hand the lines to the closest labeled function around, on each side.
            for (side, function) in one.pair.iter().enumerate() {
                let Some(function) = *function else {
                    continue;
                };
                let Some(outer) = self.around(one, side, label, keep, budget)? else {
                    continue;
                };
                if drop {
                    let moved = std::mem::take(&mut inner[index][side]);
                    budget.steps(moved.len())?;
                    inner[outer][side].extend(moved);
                } else {
                    inner[outer][side].push(Inner {
                        first: function.first,
                        end: function.end,
                        taken: self.sides[side].changed(&function),
                        both: one.pair.iter().all(Option::is_some),
                    });
                }
            }
        }
        Ok(own)
    }

    /// Whether a listed function is inside a function, or `None` if two listed
    /// ones are not inside each other in the same way in both versions. The host refuses
    /// that, so it is never sent. Only two declarations with one name, such as
    /// a class and a function, can cause it.
    fn nesting(
        &self,
        labeled: &[Labeled<'_>],
        label: &[Vec<Option<usize>>; 2],
        keep: &[bool],
        budget: &mut Budget<'_>,
    ) -> Result<Option<bool>, Stop> {
        let mut nested = false;
        for (index, one) in labeled.iter().enumerate() {
            if !keep[index] {
                continue;
            }
            let mut around = [None, None];
            for (side, around) in around.iter_mut().enumerate() {
                if one.pair[side].is_none() {
                    continue;
                }
                // Listed or not, what is around it can take its place.
                let function = self.found[&one.identity].index[side];
                nested |= self.parents[side][function].is_some();
                // `whole` leaves nothing inside an added or removed one.
                *around = self.around(one, side, label, keep, budget)?;
            }
            if one.change == Change::Changed && around[0] != around[1] {
                return Ok(None);
            }
        }
        Ok(Some(nested))
    }

    /// The outline of the listed functions and their own lines, if it is not
    /// above a limit.
    fn build(&self, mut listed: Vec<(Labeled<'_>, Counts)>) -> Option<Outline> {
        if listed.is_empty() || listed.len() > MAX_FUNCTIONS {
            return None;
        }
        listed.sort_by_key(|(one, _)| {
            let side = usize::from(one.change != Change::Removed);
            let first = one.pair[side].map_or(0, |function| function.first);
            (self.sides[side].place[first - 1], one.change)
        });
        let [old_side, new_side] = &self.sides;
        let mut other = Counts {
            deletions: old_side.changed[old_side.place.len()],
            additions: new_side.changed[new_side.place.len()],
        };
        let mut functions = Vec::new();
        for (one, counts) in listed {
            let (container, name) = one.identity;
            let container = self.containers.text(container, MAX_NAME)?;
            if name.len() > MAX_NAME {
                return None;
            }
            let [old, new] = one.pair.map(|function| {
                function.map(|function| Span {
                    start: function.first,
                    end: function.end,
                })
            });
            other.deletions -= counts.deletions;
            other.additions -= counts.additions;
            functions.push(ChangedFunction {
                change: one.change,
                name: name.to_owned(),
                container,
                old,
                new,
                counts,
            });
        }
        Some(Outline {
            functions,
            other,
            outer: None,
        })
    }
}

/// For each function, the innermost one around it.
fn parents(scan: &Scan<'_>, budget: &mut Budget<'_>) -> Result<Vec<Option<usize>>, Stop> {
    let mut open = Vec::<usize>::new();
    let mut parents = Vec::new();
    for (index, function) in scan.functions.iter().enumerate() {
        budget.step()?;
        let inside = |&last: &usize| scan.functions[last].token_end > function.token_end;
        while open.last().is_some_and(|last| !inside(last)) {
            open.pop();
        }
        parents.push(open.last().copied());
        open.push(index);
    }
    Ok(parents)
}

/// For each function, whether it shares a line with the one before or after it,
/// or with the first or last line of the one around it.
fn shared_lines(
    scan: &Scan<'_>,
    parents: &[Option<usize>],
    budget: &mut Budget<'_>,
) -> Result<Vec<bool>, Stop> {
    let mut shared = vec![false; scan.functions.len()];
    let mut last = BTreeMap::<Option<usize>, usize>::new();
    for (index, function) in scan.functions.iter().enumerate() {
        budget.step()?;
        let before = last.insert(parents[index], index);
        if let Some(before) = before.filter(|&before| function.first <= scan.functions[before].end)
        {
            shared[before] = true;
            shared[index] = true;
        }
        let outer = parents[index].map(|outer| &scan.functions[outer]);
        shared[index] |=
            outer.is_some_and(|outer| function.first <= outer.start || function.end >= outer.end);
    }
    Ok(shared)
}

#[cfg(test)]
mod tests;

//! Which functions were added, removed or changed by a text diff (ADR 0035).
//! A function that does not clearly match one of the three gets no label, and
//! its lines count as other changes.
use super::{
    Budget, Hunk, LineKind,
    functions::{Containers, Function, Identity, Language, Scan, Stop, scan},
};
use std::collections::BTreeMap;

/// Above any of these there is no outline. It is never shortened.
pub(crate) const MAX_FUNCTIONS: usize = 200;
/// Bytes of a name, and of a container.
pub(crate) const MAX_NAME: usize = 256;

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

pub(super) fn outline(
    texts: [&str; 2],
    language: Language,
    hunks: &[Hunk<'_>],
    budget: &mut Budget<'_>,
) -> Result<Option<Outline>, Stop> {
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
    let shared = [shared_lines(&scans[0]), shared_lines(&scans[1])];
    let mut labeled = Vec::new();
    for (identity, found) in &found {
        budget.step()?;
        let function = |side: usize| {
            let index = found.index[side];
            (found.count[side] == 1).then(|| scans[side].functions[index])
        };
        // It is not clear which lines belong to a function that shares one.
        let unclear = (0..2).any(|side| {
            found.count[side] > 1 || (found.count[side] == 1 && shared[side][found.index[side]])
        });
        if unclear {
            continue;
        }
        let pair = [function(0), function(1)];
        let change = match &pair {
            [None, Some(new)] if sides[1].keeps_none(new) => Change::Added,
            [Some(old), None] if sides[0].keeps_none(old) => Change::Removed,
            [Some(old), Some(new)] => {
                let (old_kept, new_kept) = (sides[0].kept(old), sides[1].kept(new));
                let common = old_kept.0.max(new_kept.0) < old_kept.1.min(new_kept.1);
                // The diff can take the last `}` of a function that did not change
                // from the one after it, so the text decides too.
                let changed = sides[0].changed(old) + sides[1].changed(new) > 0
                    && lines[0][old.first - 1..old.end] != lines[1][new.first - 1..new.end];
                // Rewritten: the same numbers, without a line in common, mean that
                // neither has an unchanged line and none stands between them.
                if !((common || old_kept == new_kept) && changed) {
                    continue;
                }
                Change::Changed
            }
            _ => continue,
        };
        labeled.push((*identity, change, pair));
    }
    // The other version can have the same name in a form that is not clear.
    let mut hidden = [Vec::new(), Vec::new()];
    for (side, scan) in scans.iter().enumerate() {
        hidden[side].extend(scan.others.iter().copied());
        hidden[side].sort_unstable();
        budget.steps(scan.others.len())?;
    }
    labeled.retain(|&(identity, change, _)| {
        let hidden = match change {
            Change::Added => &hidden[0],
            Change::Removed => &hidden[1],
            Change::Changed => return true,
        };
        let root = identity
            .0
            .map(|container| (None, containers.root(container)));
        [Some(identity), root]
            .into_iter()
            .flatten()
            .all(|identity| hidden.binary_search(&identity).is_err())
    });
    if labeled.is_empty() || labeled.len() > MAX_FUNCTIONS {
        return Ok(None);
    }
    labeled.sort_by_key(|(_, change, pair)| {
        let side = usize::from(*change != Change::Removed);
        let first = pair[side].map_or(0, |function| function.first);
        (sides[side].place[first - 1], *change)
    });
    let mut other = Counts {
        deletions: sides[0].changed[sides[0].place.len()],
        additions: sides[1].changed[sides[1].place.len()],
    };
    let mut functions = Vec::new();
    for ((container, name), change, [old, new]) in labeled {
        let container = containers.text(container, MAX_NAME);
        let Some(container) = container.filter(|_| name.len() <= MAX_NAME) else {
            return Ok(None);
        };
        let span = |function: Option<Function<'_>>| {
            function.map(|function| Span {
                start: function.first,
                end: function.end,
            })
        };
        let counts = Counts {
            deletions: old.map_or(0, |old| sides[0].changed(&old)),
            additions: new.map_or(0, |new| sides[1].changed(&new)),
        };
        other.deletions -= counts.deletions;
        other.additions -= counts.additions;
        functions.push(ChangedFunction {
            change,
            name: name.to_owned(),
            container,
            old: span(old),
            new: span(new),
            counts,
        });
    }
    Ok(Some(Outline { functions, other }))
}

/// For each function, whether it shares a line with the one before or after it.
fn shared_lines(scan: &Scan<'_>) -> Vec<bool> {
    let mut shared = vec![false; scan.functions.len()];
    for (index, pair) in scan.functions.windows(2).enumerate() {
        if pair[1].first <= pair[0].end {
            shared[index] = true;
            shared[index + 1] = true;
        }
    }
    shared
}

#[cfg(test)]
mod tests;

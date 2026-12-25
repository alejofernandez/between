//! Exact line edits, from Myers searches with bounded frontier storage and work.
use super::{Budget, CHECK_STEPS, CONTEXT_LINES, DiffError, DiffLimit, charge};
use std::{cmp::Reverse, collections::BTreeMap, fmt, ops::Range};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Addition,
    Deletion,
}

pub struct DiffLine<'a> {
    pub kind: LineKind,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    pub bytes: &'a [u8],
}

impl fmt::Debug for DiffLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DiffLine")
            .field("kind", &self.kind)
            .field("old_line", &self.old_line)
            .field("new_line", &self.new_line)
            .field("byte_count", &self.bytes.len())
            .finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineRange {
    pub start: usize,
    pub count: usize,
}

impl LineRange {
    /// The lines after `start` lines, up to and including line `end`.
    pub(crate) fn from_offsets(start: usize, end: usize) -> Self {
        let count = end - start;
        Self {
            start: start + usize::from(count != 0),
            count,
        }
    }

    pub(crate) fn lines_before(&self) -> usize {
        self.start - usize::from(self.count != 0)
    }
}

pub struct Hunk<'a> {
    pub old: LineRange,
    pub new: LineRange,
    pub lines: Vec<DiffLine<'a>>,
}

impl fmt::Debug for Hunk<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Hunk")
            .field("old", &self.old)
            .field("new", &self.new)
            .field("rows", &self.lines.len())
            .finish()
    }
}

#[derive(Clone, Copy)]
struct Line<'a> {
    bytes: &'a [u8],
    token: u32,
}

fn tokenize<'a>(
    bytes: &'a [u8],
    tokens: &mut BTreeMap<&'a [u8], u32>,
    budget: &mut Budget<'_>,
) -> Result<Vec<Line<'a>>, DiffError> {
    let mut result = Vec::new();
    budget.check()?;
    if bytes.is_empty() {
        return Ok(result);
    }
    for bytes in bytes.split_inclusive(|&byte| byte == b'\n') {
        budget.step()?;
        if result.len() == budget.remaining.input_lines {
            return Err(DiffError::LimitExceeded(DiffLimit::InputLines));
        }
        let next = tokens.len() as u32;
        let token = *tokens.entry(bytes).or_insert(next);
        result.push(Line { bytes, token });
    }
    budget.check()?;
    Ok(result)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edit {
    Equal,
    Delete,
    Add,
}

impl Edit {
    fn old_count(self) -> usize {
        usize::from(self != Self::Add)
    }

    fn new_count(self) -> usize {
        usize::from(self != Self::Delete)
    }
}

const UNREACHABLE: u32 = u32::MAX;

fn diagonal(distance: usize, index: usize) -> isize {
    2 * index as isize - distance as isize
}

fn y_at(x: usize, diagonal: isize) -> usize {
    (x as isize - diagonal) as usize
}

/// The furthest reachable point on this diagonal just after one edit.
/// The same deterministic predecessor selection is used by traceback. An
/// unreachable or out-of-grid predecessor cannot hide a valid path.
fn predecessor(
    previous: &[u32],
    distance: usize,
    index: usize,
    old_len: usize,
    new_len: usize,
) -> Option<(usize, Edit)> {
    let k = diagonal(distance, index);
    let addition = previous
        .get(index)
        .filter(|&&x| x != UNREACHABLE)
        .map(|&x| x as usize)
        .filter(|&x| y_at(x, k + 1) < new_len);
    let deletion = index
        .checked_sub(1)
        .and_then(|i| previous.get(i))
        .filter(|&&x| x != UNREACHABLE)
        .map(|&x| x as usize)
        .filter(|&x| x < old_len)
        .map(|x| x + 1);
    match (addition, deletion) {
        (Some(add), Some(delete)) if add > delete => Some((add, Edit::Add)),
        (_, Some(delete)) => Some((delete, Edit::Delete)),
        (Some(add), None) => Some((add, Edit::Add)),
        (None, None) => None,
    }
}

fn line_edits(
    old: &[Line<'_>],
    new: &[Line<'_>],
    budget: &mut Budget<'_>,
) -> Result<Vec<Edit>, DiffError> {
    budget.check()?;
    let mut prefix = 0;
    while prefix < old.len().min(new.len()) {
        budget.step()?;
        if old[prefix].token != new[prefix].token {
            break;
        }
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < old.len().min(new.len()) - prefix {
        budget.step()?;
        if old[old.len() - 1 - suffix].token != new[new.len() - 1 - suffix].token {
            break;
        }
        suffix += 1;
    }
    let mut result = Vec::with_capacity(old.len() + new.len());
    for _ in 0..prefix {
        budget.step()?;
        result.push(Edit::Equal);
    }
    changed_edits(
        &old[prefix..old.len() - suffix],
        &new[prefix..new.len() - suffix],
        &mut result,
        budget,
    )?;
    for _ in 0..suffix {
        budget.step()?;
        result.push(Edit::Equal);
    }
    budget.check()?;
    Ok(result)
}

/// Search repeatedly, each time from where the previous search stopped. One
/// search gives the shortest script. Several give a complete and correct script
/// that is not always the shortest.
fn changed_edits(
    old: &[Line<'_>],
    new: &[Line<'_>],
    edits: &mut Vec<Edit>,
    budget: &mut Budget<'_>,
) -> Result<(), DiffError> {
    let tokens = |lines: &[Line<'_>]| lines.iter().map(|line| line.token).collect::<Vec<_>>();
    let (old, new) = (tokens(old), tokens(new));
    let mut trace = Vec::new();
    let (mut x, mut y) = (0, 0);
    while x < old.len() && y < new.len() {
        let reached = search(&old[x..], &new[y..], &mut trace, edits, budget)?;
        if reached == (0, 0) {
            return Err(DiffError::InconsistentEdit);
        }
        x += reached.0;
        y += reached.1;
    }
    // Only one side has lines left, so no search is needed for them.
    for _ in x..old.len() {
        budget.step()?;
        edits.push(Edit::Delete);
    }
    for _ in y..new.len() {
        budget.step()?;
        edits.push(Edit::Add);
    }
    Ok(())
}

/// Frontier cells of all rows before `distance`. Row d has d+1 diagonals,
/// spaced by two.
const fn cells_before(distance: usize) -> usize {
    distance * (distance + 1) / 2
}

/// Append the edits of one Myers search and return how far they reach. The
/// search ends at the end of both sides, or at the restart distance.
fn search(
    old: &[u32],
    new: &[u32],
    trace: &mut Vec<u32>,
    edits: &mut Vec<Edit>,
    budget: &mut Budget<'_>,
) -> Result<(usize, usize), DiffError> {
    let (n, m) = (old.len(), new.len());
    trace.clear();
    for distance in 0..=budget.remaining.search_distance {
        // Account for all stored cells before allocating each row, and count
        // both frontier and matching work.
        let start = cells_before(distance);
        let end = cells_before(distance + 1);
        if end > budget.remaining.trace_cells {
            return Err(DiffError::LimitExceeded(DiffLimit::TraceCells));
        }
        trace.resize(end, UNREACHABLE);
        let (earlier, row) = trace.split_at_mut(start);
        let previous = &earlier[start - distance..];
        let mut steps = 0;
        for (index, cell) in row.iter_mut().enumerate() {
            steps += 1;
            let mut x = if distance == 0 {
                0
            } else {
                let Some((x, _)) = predecessor(previous, distance, index, n, m) else {
                    continue;
                };
                x
            };
            let mut y = y_at(x, diagonal(distance, index));
            while x < n && y < m {
                steps += 1;
                if old[x] != new[y] {
                    break;
                }
                x += 1;
                y += 1;
            }
            *cell = x as u32;
            if steps >= CHECK_STEPS {
                budget.steps(steps)?;
                steps = 0;
            }
            if x == n && y == m {
                budget.steps(steps)?;
                traceback(trace, distance, (n, m), (n, m), edits, budget)?;
                return Ok((n, m));
            }
        }
        budget.steps(steps)?;
    }
    let reached = furthest(trace, budget.remaining.search_distance, n, m)
        .ok_or(DiffError::InconsistentEdit)?;
    let distance = budget.remaining.search_distance;
    traceback(trace, distance, (n, m), reached, edits, budget)?;
    Ok(reached)
}

/// The point of the last row that covers the most lines. Points in a long block
/// without matches all cover the same number. Of those, take the one closest to
/// the diagonal on which both sides end, so that the next search can find the
/// unchanged lines after the block. Then take the first.
fn furthest(trace: &[u32], distance: usize, n: usize, m: usize) -> Option<(usize, usize)> {
    let end = n as isize - m as isize;
    trace[cells_before(distance)..]
        .iter()
        .enumerate()
        .filter(|&(_, &x)| x != UNREACHABLE)
        .map(|(index, &x)| (x as usize, diagonal(distance, index)))
        .min_by_key(|&(x, k)| (Reverse(x + y_at(x, k)), (k - end).abs()))
        .map(|(x, k)| (x, y_at(x, k)))
}

/// Append the edits from the start of the search to `reached`, which is a point
/// on row `distance`.
fn traceback(
    trace: &[u32],
    distance: usize,
    (n, m): (usize, usize),
    reached: (usize, usize),
    edits: &mut Vec<Edit>,
    budget: &mut Budget<'_>,
) -> Result<(), DiffError> {
    let (mut x, mut y) = reached;
    let first = edits.len();
    for distance in (1..=distance).rev() {
        budget.step()?;
        let k = x as isize - y as isize;
        let offset =
            usize::try_from(k + distance as isize).map_err(|_| DiffError::InconsistentEdit)?;
        if offset % 2 != 0 || offset > 2 * distance {
            return Err(DiffError::InconsistentEdit);
        }
        let index = offset / 2;
        let previous = &trace[cells_before(distance - 1)..cells_before(distance)];
        let (start_x, edit) =
            predecessor(previous, distance, index, n, m).ok_or(DiffError::InconsistentEdit)?;
        let start_y = y_at(start_x, k);
        while x > start_x && y > start_y {
            budget.step()?;
            edits.push(Edit::Equal);
            x -= 1;
            y -= 1;
        }
        if x != start_x
            || y != start_y
            || (edit == Edit::Add && y == 0)
            || (edit == Edit::Delete && x == 0)
        {
            return Err(DiffError::InconsistentEdit);
        }
        edits.push(edit);
        x -= edit.old_count();
        y -= edit.new_count();
    }
    if x != y {
        return Err(DiffError::InconsistentEdit);
    }
    while x > 0 {
        budget.step()?;
        edits.push(Edit::Equal);
        x -= 1;
    }
    edits[first..].reverse();
    budget.check()
}

/// Put the deletions of each changed block before its additions, as Git does.
/// This runs on the complete script, since a search can restart inside a block.
/// Unchanged lines stay where they are.
fn deletions_first(edits: &mut [Edit], budget: &mut Budget<'_>) -> Result<(), DiffError> {
    // Where the next deletion of the current block goes. From here to the
    // current position there are only additions.
    let mut first_addition = 0;
    for index in 0..edits.len() {
        budget.step()?;
        match edits[index] {
            Edit::Equal => first_addition = index + 1,
            Edit::Delete => {
                edits.swap(first_addition, index);
                first_addition += 1;
            }
            Edit::Add => {}
        }
    }
    budget.check()
}

/// Verify the entire script before selecting display context. The same token
/// equality used by the search must hold for every unchanged row, even when
/// that row lies outside the hunks.
fn validate_edits(
    old: &[Line<'_>],
    new: &[Line<'_>],
    edits: &[Edit],
    budget: &mut Budget<'_>,
) -> Result<(), DiffError> {
    let (mut old_pos, mut new_pos) = (0, 0);
    for &edit in edits {
        budget.step()?;
        if edit == Edit::Equal
            && (old.get(old_pos).map(|line| line.token) != new.get(new_pos).map(|line| line.token))
        {
            return Err(DiffError::InconsistentEdit);
        }
        old_pos += edit.old_count();
        new_pos += edit.new_count();
        if old_pos > old.len() || new_pos > new.len() {
            return Err(DiffError::InconsistentEdit);
        }
    }
    if old_pos != old.len() || new_pos != new.len() {
        return Err(DiffError::InconsistentEdit);
    }
    Ok(())
}

fn context_ranges(edits: &[Edit], budget: &mut Budget<'_>) -> Result<Vec<Range<usize>>, DiffError> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for (index, edit) in edits.iter().enumerate() {
        budget.step()?;
        if *edit == Edit::Equal {
            continue;
        }
        let start = index.saturating_sub(CONTEXT_LINES);
        let end = (index + 1 + CONTEXT_LINES).min(edits.len());
        if let Some(last) = ranges.last_mut().filter(|last| last.end >= start) {
            last.end = end;
        } else {
            charge(&mut budget.remaining.hunks, 1, DiffLimit::Hunks)?;
            ranges.push(start..end);
        }
    }
    Ok(ranges)
}

/// The hunks of a script, which is checked first and in full.
fn make_hunks<'a>(
    old: &[Line<'a>],
    new: &[Line<'a>],
    edits: &[Edit],
    budget: &mut Budget<'_>,
) -> Result<Vec<Hunk<'a>>, DiffError> {
    validate_edits(old, new, edits, budget)?;
    let ranges = context_ranges(edits, budget)?;
    let mut result = Vec::new();
    let (mut old_pos, mut new_pos, mut cursor) = (0, 0, 0);
    for range in ranges {
        for edit in &edits[cursor..range.start] {
            budget.step()?;
            old_pos += edit.old_count();
            new_pos += edit.new_count();
        }
        let (old_start, new_start) = (old_pos, new_pos);
        charge(
            &mut budget.remaining.output_rows,
            range.len(),
            DiffLimit::OutputRows,
        )?;
        let mut rows = Vec::with_capacity(range.len());
        for &edit in &edits[range.clone()] {
            budget.step()?;
            let (kind, bytes) = match edit {
                Edit::Equal => (
                    LineKind::Context,
                    old.get(old_pos).ok_or(DiffError::InconsistentEdit)?.bytes,
                ),
                Edit::Delete => (
                    LineKind::Deletion,
                    old.get(old_pos).ok_or(DiffError::InconsistentEdit)?.bytes,
                ),
                Edit::Add => (
                    LineKind::Addition,
                    new.get(new_pos).ok_or(DiffError::InconsistentEdit)?.bytes,
                ),
            };
            charge(
                &mut budget.remaining.output_bytes,
                bytes.len(),
                DiffLimit::OutputBytes,
            )?;
            rows.push(DiffLine {
                kind,
                old_line: (edit.old_count() == 1).then_some(old_pos + 1),
                new_line: (edit.new_count() == 1).then_some(new_pos + 1),
                bytes,
            });
            old_pos += edit.old_count();
            new_pos += edit.new_count();
        }
        result.push(Hunk {
            old: LineRange::from_offsets(old_start, old_pos),
            new: LineRange::from_offsets(new_start, new_pos),
            lines: rows,
        });
        cursor = range.end;
    }
    budget.check()?;
    Ok(result)
}

pub(super) fn diff<'a>(
    old: &'a [u8],
    new: &'a [u8],
    budget: &mut Budget<'_>,
) -> Result<Vec<Hunk<'a>>, DiffError> {
    let mut tokens = BTreeMap::new();
    let old = tokenize(old, &mut tokens, budget)?;
    let new = tokenize(new, &mut tokens, budget)?;
    drop(tokens);
    let mut edits = line_edits(&old, &new, budget)?;
    deletions_first(&mut edits, budget)?;
    make_hunks(&old, &new, &edits, budget)
}

#[cfg(test)]
mod tests;

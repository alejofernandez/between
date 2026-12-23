//! Exact line edits, with bounded Myers frontier storage and work.
use super::{Budget, CONTEXT_LINES, DiffError, DiffLimit, charge};
use std::{collections::BTreeMap, fmt, ops::Range};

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
    fn from_offsets(start: usize, end: usize) -> Self {
        let count = end - start;
        Self {
            start: start + usize::from(count != 0),
            count,
        }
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
    token: usize,
}

fn tokenize<'a>(
    bytes: &'a [u8],
    tokens: &mut BTreeMap<&'a [u8], usize>,
    budget: &mut Budget<'_>,
) -> Result<Vec<Line<'a>>, DiffError> {
    let mut result = Vec::new();
    budget.check()?;
    if bytes.is_empty() {
        return Ok(result);
    }
    for bytes in bytes.split_inclusive(|&byte| byte == b'\n') {
        budget.step()?;
        charge(&mut budget.remaining.input_lines, 1, DiffLimit::InputLines)?;
        let next = tokens.len();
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

const UNREACHABLE: usize = usize::MAX;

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
    previous: &[usize],
    distance: usize,
    index: usize,
    old_len: usize,
    new_len: usize,
) -> Option<(usize, Edit)> {
    let k = diagonal(distance, index);
    let addition = previous
        .get(index)
        .copied()
        .filter(|&x| x != UNREACHABLE && y_at(x, k + 1) < new_len);
    let deletion = index
        .checked_sub(1)
        .and_then(|i| previous.get(i).copied())
        .filter(|&x| x != UNREACHABLE && x < old_len)
        .map(|x| x + 1);
    match (addition, deletion) {
        (Some(add), Some(delete)) if add > delete => Some((add, Edit::Add)),
        (_, Some(delete)) => Some((delete, Edit::Delete)),
        (Some(add), None) => Some((add, Edit::Add)),
        (None, None) => None,
    }
}

fn shortest_edits(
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
    let old_middle = &old[prefix..old.len() - suffix];
    let new_middle = &new[prefix..new.len() - suffix];
    let mut result = Vec::with_capacity(old.len() + new.len());
    for _ in 0..prefix {
        budget.step()?;
        result.push(Edit::Equal);
    }
    if old_middle.is_empty() || new_middle.is_empty() {
        let kind = if old_middle.is_empty() {
            Edit::Add
        } else {
            Edit::Delete
        };
        for _ in 0..old_middle.len() + new_middle.len() {
            budget.step()?;
            result.push(kind);
        }
    } else {
        let middle = myers(old_middle, new_middle, budget)?;
        for edit in middle {
            budget.step()?;
            result.push(edit);
        }
    }
    for _ in 0..suffix {
        budget.step()?;
        result.push(Edit::Equal);
    }
    budget.check()?;
    Ok(result)
}

fn myers(
    old: &[Line<'_>],
    new: &[Line<'_>],
    budget: &mut Budget<'_>,
) -> Result<Vec<Edit>, DiffError> {
    let mut trace: Vec<Vec<usize>> = Vec::new();
    let (n, m) = (old.len(), new.len());
    // Row d has d+1 diagonals spaced by two. Account for all stored cells
    // before allocating each row, and count both frontier and snake work.
    for distance in 0..=n + m {
        budget.check()?;
        charge(
            &mut budget.remaining.trace_cells,
            distance + 1,
            DiffLimit::TraceCells,
        )?;
        let mut row = vec![UNREACHABLE; distance + 1];
        for (index, cell) in row.iter_mut().enumerate() {
            budget.step()?;
            let mut x = if distance == 0 {
                0
            } else {
                let Some((x, _)) = predecessor(&trace[distance - 1], distance, index, n, m) else {
                    continue;
                };
                x
            };
            let mut y = y_at(x, diagonal(distance, index));
            while x < n && y < m {
                budget.step()?;
                if old[x].token != new[y].token {
                    break;
                }
                x += 1;
                y += 1;
            }
            *cell = x;
            if x == n && y == m {
                // Traceback needs only the earlier full rows.
                return traceback(&trace, n, m, budget);
            }
        }
        trace.push(row);
    }
    Err(DiffError::InconsistentEdit)
}

fn traceback(
    trace: &[Vec<usize>],
    n: usize,
    m: usize,
    budget: &mut Budget<'_>,
) -> Result<Vec<Edit>, DiffError> {
    let (mut x, mut y) = (n, m);
    let mut edits = Vec::with_capacity(n + m);
    for distance in (1..=trace.len()).rev() {
        budget.step()?;
        let k = x as isize - y as isize;
        let offset =
            usize::try_from(k + distance as isize).map_err(|_| DiffError::InconsistentEdit)?;
        if offset % 2 != 0 || offset > 2 * distance {
            return Err(DiffError::InconsistentEdit);
        }
        let index = offset / 2;
        let (start_x, edit) = predecessor(&trace[distance - 1], distance, index, n, m)
            .ok_or(DiffError::InconsistentEdit)?;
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
    edits.reverse();
    budget.check()?;
    Ok(edits)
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

fn make_hunks<'a>(
    old: &[Line<'a>],
    new: &[Line<'a>],
    edits: &[Edit],
    budget: &mut Budget<'_>,
) -> Result<Vec<Hunk<'a>>, DiffError> {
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
    let edits = shortest_edits(&old, &new, budget)?;
    validate_edits(&old, &new, &edits, budget)?;
    make_hunks(&old, &new, &edits, budget)
}

#[cfg(test)]
mod tests;

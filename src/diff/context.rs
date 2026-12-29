//! The unchanged lines that the hunks of a text diff leave out.
use super::{DiffError, DiffLine, FileChange, Hunk, LineKind};
use crate::repository::{CapturedContent, CapturedEntry, CapturedEntryKind};

/// The lines of one side, with their endings. An absent side has none.
fn lines(entry: Option<&CapturedEntry>) -> Result<impl Iterator<Item = &[u8]>, DiffError> {
    let bytes: &[u8] = match entry.map(CapturedEntry::content) {
        None => &[],
        Some(CapturedContent::Bytes(bytes)) => bytes,
        Some(_) => return Err(DiffError::NotCaptured),
    };
    Ok(bytes.split_inclusive(|&byte| byte == b'\n'))
}

/// The number of lines on each side up to the end of a hunk.
fn end(hunk: &Hunk<'_>) -> (usize, usize) {
    (
        hunk.old.lines_before() + hunk.old.count,
        hunk.new.lines_before() + hunk.new.count,
    )
}

impl<'a> FileChange<'a> {
    /// All lines of one side, without their line feeds. `None` if the file has
    /// no text diff, or this side has no content here.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(crate) fn text_lines(&self, new: bool) -> Option<Vec<&'a [u8]>> {
        let regular = |entry: &CapturedEntry| {
            matches!(
                entry.kind(),
                CapturedEntryKind::Regular | CapturedEntryKind::Executable
            )
        };
        let text = |entry: &CapturedEntry| match entry.content() {
            CapturedContent::Bytes(bytes) => super::looks_like_text(bytes),
            _ => false,
        };
        if !self.content_changed() || !self.sides().all(|side| regular(side) && text(side)) {
            return None;
        }
        let entry = if new { self.target } else { self.base }?;
        let lines = lines(Some(entry)).ok()?;
        Some(
            lines
                .map(|line| line.strip_suffix(b"\n").unwrap_or(line))
                .collect(),
        )
    }

    /// The number of unchanged lines after the last of `hunks`, which are all
    /// hunks of this file.
    pub(crate) fn rest(&self, hunks: &[Hunk<'_>]) -> Result<usize, DiffError> {
        let (old, new) = hunks.last().map(end).unwrap_or_default();
        let old = lines(self.base)?.count().checked_sub(old);
        let new = lines(self.target)?.count().checked_sub(new);
        old.filter(|_| old == new)
            .ok_or(DiffError::InconsistentEdit)
    }

    /// The `count` lines from line `start` of the new side, only if one gap
    /// that `hunks` leave out has all of them. They are all hunks of this file.
    pub(crate) fn unchanged(
        &self,
        hunks: &[Hunk<'_>],
        start: usize,
        count: usize,
    ) -> Result<Option<Vec<DiffLine<'a>>>, DiffError> {
        // Lines on the new side before the range, and up to its end.
        let Some(first) = start.checked_sub(1) else {
            return Ok(None);
        };
        let Some(last) = first.checked_add(count).filter(|_| count > 0) else {
            return Ok(None);
        };
        // The gap that starts at the last hunk end before the range.
        let next = hunks.partition_point(|hunk| end(hunk).1 <= first);
        let (old_end, new_end) = next
            .checked_sub(1)
            .map(|index| end(&hunks[index]))
            .unwrap_or_default();
        let gap_end = match hunks.get(next) {
            Some(hunk) => hunk.new.lines_before(),
            None => new_end + self.rest(hunks)?,
        };
        if last > gap_end {
            return Ok(None);
        }
        let old_first = old_end + (first - new_end);
        let old = lines(self.base)?.skip(old_first).take(count);
        let new = lines(self.target)?.skip(first).take(count);
        let rows: Vec<_> = old
            .zip(new)
            .enumerate()
            // The diff found them equal. Never show a line that is not.
            .take_while(|(_, (old, new))| old == new)
            .map(|(index, (_, bytes))| DiffLine {
                kind: LineKind::Context,
                old_line: Some(old_first + index + 1),
                new_line: Some(start + index),
                bytes,
            })
            .collect();
        if rows.len() != count {
            return Err(DiffError::InconsistentEdit);
        }
        Ok(Some(rows))
    }
}

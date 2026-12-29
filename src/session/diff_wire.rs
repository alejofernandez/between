//! Bounded wire conversion of a computed manifest or a single selected detail.
use crate::diff::{
    Change, ClosedReason, Counts, DiffError, DiffLine, DiffManifest, FileChange, FileChangeKind,
    FileDetail, Hunk, LineKind, LineRange, MAX_LINES, MAX_LISTED_FILES as MAX_FILES,
    MAX_ROWS as MAX_DETAIL_ROWS, Outline, Span,
};
use crate::repository::{CapturedEntry, CapturedEntryKind};
use serde::{Deserialize, Serialize};
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub(super) const VERSION: u32 = 11;
/// The largest integer that the viewer can represent exactly.
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;
const MAX_REQUEST_ID: u64 = MAX_SAFE_INTEGER;
const MAX_GENERATION: u64 = 2_147_483_647;

pub(super) fn valid_request_id(id: u64) -> bool {
    (1..=MAX_REQUEST_ID).contains(&id)
}

pub(super) fn valid_generation(generation: u64) -> bool {
    (1..=MAX_GENERATION).contains(&generation)
}

/// A refresh needs a generation after the current one.
pub(super) fn valid_refresh(generation: u64) -> bool {
    (1..MAX_GENERATION).contains(&generation)
}

/// A list position: the number of files the caller already received.
pub(super) fn valid_position(after: u64) -> bool {
    after < MAX_FILES as u64
}

/// A diff position: the number of rows the caller already received.
pub(super) fn valid_row(after: u64) -> bool {
    after < MAX_DETAIL_ROWS as u64
}

/// The most unchanged lines in one request.
const MAX_CONTEXT_LINES: u32 = 500;

/// A range of lines of the new side. Whether it is hidden is decided later.
pub(super) fn valid_range(start: u32, count: u32) -> bool {
    (1..=MAX_LINES as u32).contains(&start) && (1..=MAX_CONTEXT_LINES).contains(&count)
}

/// The end of a requested range that touches rows already shown. A reply with
/// fewer rows keeps those next to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Start,
    End,
}

pub(super) fn selection(id: &str) -> Option<usize> {
    let digits = id.strip_prefix('f')?;
    if digits.is_empty()
        || digits.len() > 4
        || digits.starts_with('0')
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    digits
        .parse::<usize>()
        .ok()?
        .checked_sub(1)
        .filter(|n| *n < MAX_FILES)
}

/// Hexadecimal bytes in all old and new paths of one listed comparison.
const MAX_PATH_TOTAL: usize = 2 * 1024 * 1024;
/// Hexadecimal bytes of one path: the repository reader accepts 4096 raw bytes.
const MAX_PATH_FIELD: usize = 8192;
/// Hunks and rows in one page.
const MAX_HUNKS: usize = 128;
const MAX_ROWS: usize = 2048;
/// A longer line is shortened. Any other longer field is refused.
const MAX_FIELD: usize = 4096;
/// Bytes shown of a shortened line, and how many of them come before the first
/// difference from the line it is paired with. Few, so that the difference is
/// visible without scrolling sideways.
const MAX_CUT_TEXT: usize = 512;
const CUT_LEAD: usize = 32;
const MAX_RESPONSE: usize = 256 * 1024;
/// The encoded functions of one diff, which are part of its first page.
const MAX_OUTLINE: usize = 64 * 1024;
/// The host and the connection both give up after five seconds, so a limit
/// reached here can still be reported.
const DEADLINE: Duration = Duration::from_millis(4500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ConversionError {
    Limit,
    /// A working file no longer matches the snapshot.
    #[cfg_attr(not(unix), allow(dead_code))]
    Changed,
    /// A Git object could not be read and verified.
    #[cfg_attr(not(unix), allow(dead_code))]
    Unreadable,
    Cancelled,
    Invalid,
    Selection,
}

impl From<DiffError> for ConversionError {
    fn from(error: DiffError) -> Self {
        match error {
            DiffError::LimitExceeded(_) | DiffError::DeadlineExceeded | DiffError::NotCaptured => {
                Self::Limit
            }
            DiffError::Cancelled => Self::Cancelled,
            DiffError::UnknownFile => Self::Selection,
            _ => Self::Invalid,
        }
    }
}

pub(super) struct Budget<'a> {
    cancelled: &'a AtomicBool,
    deadline: Instant,
}

impl<'a> Budget<'a> {
    pub(super) fn new(cancelled: &'a AtomicBool) -> Self {
        Self {
            cancelled,
            deadline: Instant::now() + DEADLINE,
        }
    }
    #[cfg(unix)]
    pub(super) fn is_used_up(&self) -> bool {
        self.check().is_err()
    }
    fn check(&self) -> Result<(), ConversionError> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(ConversionError::Cancelled);
        }
        if Instant::now() >= self.deadline {
            return Err(ConversionError::Limit);
        }
        Ok(())
    }
    /// A page is bounded by its exact encoded size, so only one field is
    /// checked here.
    fn field(&self, len: usize) -> Result<(), ConversionError> {
        self.check()?;
        if len > MAX_FIELD {
            return Err(ConversionError::Limit);
        }
        Ok(())
    }
    /// Paths have their own field limit.
    fn path(&self, bytes: &[u8]) -> Result<String, ConversionError> {
        self.check()?;
        if bytes.len() > MAX_PATH_FIELD / 2 {
            return Err(ConversionError::Limit);
        }
        Ok(super::encode_hex(bytes))
    }
    fn hex(&self, bytes: &[u8]) -> Result<String, ConversionError> {
        let len = bytes.len().checked_mul(2).ok_or(ConversionError::Limit)?;
        self.field(len)?;
        Ok(super::encode_hex(bytes))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct File {
    id: String,
    change: &'static str,
    old_path: Option<String>,
    new_path: Option<String>,
    old_mode: Option<&'static str>,
    new_mode: Option<&'static str>,
    closed: Option<&'static str>,
}

fn mode(entry: &CapturedEntry) -> &'static str {
    match entry.kind() {
        CapturedEntryKind::Regular => "100644",
        CapturedEntryKind::Executable => "100755",
        CapturedEntryKind::Symlink => "120000",
        CapturedEntryKind::Gitlink => "160000",
    }
}

fn closed_reason(reason: ClosedReason) -> &'static str {
    match reason {
        ClosedReason::Lockfile => "lockfile",
        ClosedReason::Large => "large",
        ClosedReason::Deferred => "deferred",
    }
}

fn file(
    change: &FileChange<'_>,
    selection: usize,
    budget: &Budget<'_>,
) -> Result<File, ConversionError> {
    let (old, new) = (change.base(), change.target());
    let label = match change.kind() {
        FileChangeKind::Added => "added",
        FileChangeKind::Deleted => "deleted",
        FileChangeKind::Modified if change.mode_changed() && !change.content_changed() => {
            "mode-changed"
        }
        FileChangeKind::Modified => "modified",
        FileChangeKind::TypeChanged => "type-changed",
        FileChangeKind::Renamed => "renamed",
    };
    Ok(File {
        id: format!("f{}", selection + 1),
        change: label,
        old_path: old.map(|entry| budget.path(entry.path())).transpose()?,
        new_path: new.map(|entry| budget.path(entry.path())).transpose()?,
        old_mode: old.map(mode),
        new_mode: new.map(mode),
        closed: change.closed().map(closed_reason),
    })
}

/// Whether the whole comparison can be listed and selected from. This only
/// counts files and path bytes; nothing is encoded.
fn listable(changes: &[FileChange<'_>]) -> bool {
    changes.len() <= MAX_FILES
        && changes
            .iter()
            .flat_map(|change| [change.base(), change.target()])
            .flatten()
            .map(|entry| 2 * entry.path().len())
            .sum::<usize>()
            <= MAX_PATH_TOTAL
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Detail<'a> {
    Text {
        total: usize,
        after: usize,
        /// Only on the first page.
        outline: Option<WireOutline<'a>>,
        /// Unchanged lines after the last hunk, the same on every page.
        rest: usize,
        hunks: Vec<WireHunk<'a>>,
    },
    Binary {
        old: Option<Content>,
        new: Option<Content>,
    },
    Metadata,
    Closed {
        reason: &'static str,
        old: Option<Content>,
        new: Option<Content>,
        openable: bool,
    },
    Unavailable {
        reason: &'static str,
    },
    Symlink {
        old: Option<String>,
        new: Option<String>,
    },
    Gitlink {
        old: Option<String>,
        new: Option<String>,
    },
}

/// The functions that changed, and the changed lines outside of them.
#[derive(Clone, Serialize)]
struct WireOutline<'a> {
    functions: Vec<WireFunction<'a>>,
    other: WireCounts,
}

#[derive(Clone, Copy, Serialize)]
struct WireCounts {
    deletions: usize,
    additions: usize,
}

#[derive(Clone, Serialize)]
struct WireFunction<'a> {
    change: &'static str,
    name: &'a str,
    container: &'a str,
    old: Option<WireSpan>,
    new: Option<WireSpan>,
    #[serde(flatten)]
    counts: WireCounts,
}

#[derive(Clone, Copy, Serialize)]
struct WireSpan {
    start: usize,
    end: usize,
}

/// Nothing if it is too long. An outline is never shortened, but one without
/// inner functions can take its place.
fn wire_outline(outline: &Outline) -> Result<Option<WireOutline<'_>>, ConversionError> {
    let counts = |counts: Counts| WireCounts {
        deletions: counts.deletions,
        additions: counts.additions,
    };
    let span = |span: Option<Span>| span.map(|Span { start, end }| WireSpan { start, end });
    let functions = outline.functions.iter().map(|function| WireFunction {
        change: match function.change {
            Change::Added => "added",
            Change::Removed => "removed",
            Change::Changed => "changed",
        },
        name: &function.name,
        container: &function.container,
        old: span(function.old),
        new: span(function.new),
        counts: counts(function.counts),
    });
    let wire = WireOutline {
        functions: functions.collect(),
        other: counts(outline.other),
    };
    if encoded_len(&wire)? <= MAX_OUTLINE {
        return Ok(Some(wire));
    }
    match &outline.outer {
        Some(outer) => wire_outline(outer),
        None => Ok(None),
    }
}

/// The recorded size and object ID of one side.
#[derive(Serialize)]
struct Content {
    size: u64,
    oid: String,
}

fn contents(change: &FileChange<'_>) -> Result<[Option<Content>; 2], ConversionError> {
    let content = |entry: &CapturedEntry| {
        Ok::<_, ConversionError>(Content {
            // A malformed object can declare any size. The file must stay
            // listed, so report the largest value that the viewer accepts.
            size: entry
                .size()
                .ok_or(ConversionError::Invalid)?
                .min(MAX_SAFE_INTEGER),
            oid: entry.id().to_string(),
        })
    };
    Ok([
        change.base().map(content).transpose()?,
        change.target().map(content).transpose()?,
    ])
}

/// The part of one hunk that a page holds. Its ranges cover only these rows.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WireHunk<'a> {
    old_start: usize,
    old_count: usize,
    new_start: usize,
    new_count: usize,
    /// Whether earlier rows of this hunk were on the previous page.
    continues: bool,
    rows: Vec<WireRow<'a>>,
}

impl WireHunk<'_> {
    fn new(old: LineRange, new: LineRange, continues: bool) -> Self {
        Self {
            old_start: old.start,
            old_count: old.count,
            new_start: new.start,
            new_count: new.count,
            continues,
            rows: Vec::new(),
        }
    }
}

#[derive(Serialize)]
struct WireRow<'a> {
    kind: &'static str,
    old: Option<usize>,
    new: Option<usize>,
    text: &'a str,
    ending: &'static str,
    cut: Option<Cut>,
}

/// The bytes of a long line that are not shown on each side of its text.
#[derive(Serialize)]
struct Cut {
    before: usize,
    after: usize,
}

fn without_ending(line: &[u8]) -> (&[u8], &'static str) {
    if let Some(bytes) = line.strip_suffix(b"\r\n") {
        (bytes, "crlf")
    } else if let Some(bytes) = line.strip_suffix(b"\n") {
        (bytes, "lf")
    } else {
        (line, "none")
    }
}

/// Where the text of each row starts if the row is shortened: near the first
/// difference in a pair, otherwise at the beginning. In each block of changed
/// rows, the first deletion is paired with the first addition, and so on. This
/// needs the complete hunk, because a page can end between the two rows.
fn cut_starts(lines: &[DiffLine<'_>], budget: &Budget<'_>) -> Result<Vec<usize>, ConversionError> {
    let mut starts = vec![0; lines.len()];
    let mut first = 0;
    for block in lines.split(|line| line.kind == LineKind::Context) {
        let rows = |kind| {
            (first..)
                .zip(block)
                .filter(move |(_, line)| line.kind == kind)
        };
        for ((old, deleted), (new, added)) in rows(LineKind::Deletion).zip(rows(LineKind::Addition))
        {
            let (deleted, _) = without_ending(deleted.bytes);
            let (added, _) = without_ending(added.bytes);
            if deleted.len().max(added.len()) > MAX_FIELD {
                budget.check()?;
                let start = pair_start(deleted, added);
                starts[old] = start;
                starts[new] = start;
            }
        }
        first += block.len() + 1;
    }
    Ok(starts)
}

/// Both lines are equal up to the result, so it starts a character in both.
fn pair_start(old: &[u8], new: &[u8]) -> usize {
    if old == new {
        return 0;
    }
    let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let mut start = same.saturating_sub(CUT_LEAD);
    while start > 0 && old[start] & 0xc0 == 0x80 {
        start -= 1;
    }
    start
}

fn wire_row<'a>(line: &DiffLine<'a>, start: usize) -> Result<WireRow<'a>, ConversionError> {
    let (bytes, ending) = without_ending(line.bytes);
    let mut text = std::str::from_utf8(bytes).map_err(|_| ConversionError::Invalid)?;
    let mut cut = None;
    if text.len() > MAX_FIELD {
        let mut end = text.len().min(start + MAX_CUT_TEXT);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        cut = Some(Cut {
            before: start,
            after: text.len() - end,
        });
        text = text.get(start..end).ok_or(ConversionError::Invalid)?;
    }
    Ok(WireRow {
        kind: match line.kind {
            LineKind::Addition => "addition",
            LineKind::Deletion => "deletion",
            LineKind::Context => "context",
        },
        old: line.old_line,
        new: line.new_line,
        text,
        ending,
        cut,
    })
}

fn encoded_len(value: &impl Serialize) -> Result<usize, ConversionError> {
    let bytes = serde_json::to_vec(value).map_err(|_| ConversionError::Invalid)?;
    Ok(bytes.len())
}

/// The consecutive rows after `after`, as many as fit in `max_rows` and in
/// `room` encoded bytes. Each row is encoded once to measure it.
fn text_page<'a>(
    hunks: &[Hunk<'a>],
    after: usize,
    max_rows: usize,
    mut room: usize,
    budget: &Budget<'_>,
) -> Result<Vec<WireHunk<'a>>, ConversionError> {
    let mut page: Vec<WireHunk<'a>> = Vec::new();
    let mut skipped = after;
    let mut free_rows = max_rows;
    for hunk in hunks {
        if skipped >= hunk.lines.len() {
            skipped -= hunk.lines.len();
            continue;
        }
        if page.len() == MAX_HUNKS {
            break;
        }
        budget.check()?;
        let starts = cut_starts(&hunk.lines, budget)?;
        let (earlier, lines) = hunk.lines.split_at(skipped);
        let old = hunk.old.lines_before() + earlier.iter().filter_map(|l| l.old_line).count();
        let new = hunk.new.lines_before() + earlier.iter().filter_map(|l| l.new_line).count();
        let (mut old_end, mut new_end) = (old, new);
        let mut rows = Vec::new();
        let mut rows_len = 0;
        let mut piece = None;
        for (line, &start) in lines.iter().zip(&starts[skipped..]).take(free_rows) {
            let row = wire_row(line, start)?;
            old_end += usize::from(row.old.is_some());
            new_end += usize::from(row.new.is_some());
            // The ranges grow with the rows, and so can their digits.
            let ranges = WireHunk::new(
                LineRange::from_offsets(old, old_end),
                LineRange::from_offsets(new, new_end),
                skipped > 0,
            );
            let added = usize::from(!rows.is_empty()) + encoded_len(&row)?;
            let len = usize::from(!page.is_empty()) + encoded_len(&ranges)? + rows_len + added;
            if len > room {
                break;
            }
            rows_len += added;
            rows.push(row);
            piece = Some((ranges, len));
        }
        let Some((mut piece, len)) = piece else { break };
        let complete = rows.len() == lines.len();
        room -= len;
        free_rows -= rows.len();
        piece.rows = rows;
        page.push(piece);
        if !complete {
            break;
        }
        skipped = 0;
    }
    Ok(page)
}

/// Every kind of detail except text, which has pages.
fn detail<'a>(
    change: &FileChange<'_>,
    value: FileDetail<'_>,
    budget: &Budget<'_>,
) -> Result<Detail<'a>, ConversionError> {
    budget.check()?;
    Ok(match value {
        FileDetail::MetadataOnly | FileDetail::TypeChanged => Detail::Metadata,
        FileDetail::Binary { .. } => {
            let [old, new] = contents(change)?;
            Detail::Binary { old, new }
        }
        FileDetail::Symlink { base, target } => Detail::Symlink {
            old: base.map(|bytes| budget.hex(bytes)).transpose()?,
            new: target.map(|bytes| budget.hex(bytes)).transpose()?,
        },
        FileDetail::Gitlink { base, target } => Detail::Gitlink {
            old: base.map(|id| id.to_string()),
            new: target.map(|id| id.to_string()),
        },
        FileDetail::Text(_) => return Err(ConversionError::Invalid),
    })
}

struct BoundedWriter<'a, 'b> {
    bytes: Vec<u8>,
    budget: &'a Budget<'b>,
    error: Option<ConversionError>,
    limit: usize,
}
impl io::Write for BoundedWriter<'_, '_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let check = self.budget.check().and_then(|_| {
            if bytes.len() > self.limit - self.bytes.len() {
                Err(ConversionError::Limit)
            } else {
                Ok(())
            }
        });
        if let Err(error) = check {
            self.error = Some(error);
            return Err(io::Error::other("response unavailable"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Serialize)]
struct Envelope<T> {
    v: u32,
    id: u64,
    result: T,
}
pub(super) fn encode<T: Serialize>(
    id: u64,
    result: T,
    budget: &Budget<'_>,
) -> Result<Vec<u8>, ConversionError> {
    encode_with_limit(id, result, budget, MAX_RESPONSE)
}

fn encode_with_limit<T: Serialize>(
    id: u64,
    result: T,
    budget: &Budget<'_>,
    limit: usize,
) -> Result<Vec<u8>, ConversionError> {
    let mut out = BoundedWriter {
        bytes: Vec::new(),
        budget,
        error: None,
        limit,
    };
    serde_json::to_writer(
        &mut out,
        &Envelope {
            v: VERSION,
            id,
            result,
        },
    )
    .map_err(|_| out.error.unwrap_or(ConversionError::Invalid))?;
    budget.check()?;
    Ok(out.bytes)
}

/// `review` is the number of seconds that a review session has left. Every other
/// reply has no such field.
pub(super) fn session_reply(
    request_id: u64,
    comparison_id: &str,
    generation: u64,
    scopes: &[super::Scope],
    review: Option<u64>,
    budget: &Budget<'_>,
) -> Result<Vec<u8>, ConversionError> {
    if !valid_generation(generation) || !valid_request_id(request_id) {
        return Err(ConversionError::Invalid);
    }
    let scopes: Vec<_> = scopes
        .iter()
        .map(|scope| match scope {
            super::Scope::SessionRead => "session:read",
            super::Scope::DiffRead => "diff:read",
            super::Scope::ContextRead => "context:read",
            super::Scope::DiffRefresh => "diff:refresh",
            super::Scope::ReviewSend => "review:send",
        })
        .collect();
    let mut result = serde_json::json!({"comparison": comparison_id, "generation": generation, "scopes": scopes});
    if let Some(remaining) = review {
        result["review"] = serde_json::json!({"remaining": remaining});
    }
    encode(request_id, result, budget)
}

/// What a refresh did. Only `Refreshed` replaces the comparison, and nothing
/// else about a failure is returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(not(unix), allow(dead_code))]
pub enum RefreshOutcome {
    Refreshed,
    /// A file changed while it was read, or could not be opened safely.
    Changed,
    /// A size, count or time limit.
    Limit,
    /// A state that Between does not support, such as unmerged entries.
    Unsupported,
    /// Missing or damaged data.
    Unreadable,
}

/// `generation` is the one that is current after the refresh.
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) fn refresh_reply(
    request_id: u64,
    comparison_id: &str,
    generation: u64,
    outcome: RefreshOutcome,
    budget: &Budget<'_>,
) -> Result<Vec<u8>, ConversionError> {
    if !valid_generation(generation) || !valid_request_id(request_id) {
        return Err(ConversionError::Invalid);
    }
    encode(
        request_id,
        serde_json::json!({"id": comparison_id, "generation": generation, "outcome": outcome}),
        budget,
    )
}

/// Encode one page of the file list: as many consecutive files after `after`
/// as fit in a complete response. An unlistable comparison is a normal result
/// with its true total and no files.
pub(super) fn manifest_reply(
    request_id: u64,
    comparison_id: &str,
    title: &str,
    value: &DiffManifest<'_>,
    after: u64,
    budget: &mut Budget<'_>,
) -> Result<Vec<u8>, ConversionError> {
    #[derive(Serialize)]
    struct Result<'a> {
        id: &'a str,
        text: &'a str,
        generation: u64,
        listed: bool,
        total: usize,
        after: usize,
        files: Vec<File>,
    }
    if !valid_request_id(request_id) {
        return Err(ConversionError::Invalid);
    }
    let changes = value.changes();
    let total = changes.len();
    let listed = listable(changes);
    let start = usize::try_from(after)
        .ok()
        .filter(|&start| start == 0 || (listed && start < total))
        .ok_or(ConversionError::Selection)?;
    let mut result = Result {
        id: comparison_id,
        text: title,
        generation: value.generation(),
        listed,
        total,
        after: start,
        files: Vec::new(),
    };
    if listed {
        // Size the page with the longest correlation ID, so page boundaries do
        // not depend on how many digits this request's ID has.
        let mut size = encode(MAX_REQUEST_ID, &result, budget)?.len();
        for (index, change) in changes.iter().enumerate().skip(start) {
            let file = file(change, index, budget)?;
            let added = usize::from(!result.files.is_empty())
                + serde_json::to_vec(&file)
                    .map_err(|_| ConversionError::Invalid)?
                    .len();
            if added > MAX_RESPONSE - size {
                break;
            }
            size += added;
            result.files.push(file);
        }
        if result.files.is_empty() && total > 0 {
            return Err(ConversionError::Limit);
        }
    }
    encode(request_id, result, budget)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DetailResult<'a> {
    id: &'a str,
    generation: u64,
    file_id: &'a str,
    detail: Detail<'a>,
}

/// Both sides of one change, holding their content.
pub(super) type LoadedSides = [Option<CapturedEntry>; 2];

pub(super) struct DetailReply {
    pub(super) bytes: Vec<u8>,
    pub(super) unavailable: bool,
}

/// A file of a comparison that can be listed.
#[cfg(unix)]
pub(super) fn change<'m, 'a>(
    value: &'m DiffManifest<'a>,
    index: usize,
) -> Option<&'m FileChange<'a>> {
    listable(value.changes())
        .then(|| value.changes().get(index))
        .flatten()
}

/// Resolve a selection only within a comparison that can be listed, and `open`
/// only for a closed file that can be loaded.
fn selected<'m, 'a>(
    value: &'m DiffManifest<'a>,
    file_id: &str,
    open: bool,
) -> Result<&'m FileChange<'a>, ConversionError> {
    selection(file_id)
        .filter(|_| listable(value.changes()))
        .and_then(|index| value.changes().get(index))
        .filter(|change| !open || (change.closed().is_some() && change.openable()))
        .ok_or(ConversionError::Selection)
}

/// Why content is unavailable. Every other error ends the request.
fn unavailable(error: ConversionError) -> Result<&'static str, ConversionError> {
    match error {
        ConversionError::Limit => Ok("limit"),
        ConversionError::Changed => Ok("changed"),
        ConversionError::Unreadable => Ok("unreadable"),
        error => Err(error),
    }
}

/// Encode one page of the detail of one selected file. A closed file is
/// described unless `open` is set, and only then may `load` read what the
/// snapshot omitted. A selected file may independently exceed its budget.
/// Only a text diff has rows after a position other than 0. Every page is
/// computed again from the content.
#[allow(clippy::too_many_arguments)]
pub(super) fn detail_reply(
    request_id: u64,
    comparison_id: &str,
    value: &DiffManifest<'_>,
    file_id: &str,
    open: bool,
    after: u64,
    load: impl FnOnce(&FileChange<'_>) -> Result<LoadedSides, ConversionError>,
    budget: &mut Budget<'_>,
) -> Result<DetailReply, ConversionError> {
    let change = selected(value, file_id, open)?;
    let closed = change.closed();
    if !valid_request_id(request_id) {
        return Err(ConversionError::Invalid);
    }

    let after = usize::try_from(after).map_err(|_| ConversionError::Selection)?;
    let encode_detail = |id: u64, detail: Detail<'_>, budget: &Budget<'_>| {
        let result = DetailResult {
            id: comparison_id,
            generation: value.generation(),
            file_id,
            detail,
        };
        encode(id, result, budget)
    };
    let compute = |change: &FileChange<'_>, budget: &Budget<'_>| {
        let (value, outline) = if after == 0 {
            change.detail_with_outline(budget.deadline, budget.cancelled)?
        } else {
            (change.detail_by(budget.deadline, budget.cancelled)?, None)
        };
        let hunks = match value {
            FileDetail::Text(hunks) => hunks,
            _ if after != 0 => return Err(ConversionError::Selection),
            other => return encode_detail(request_id, detail(change, other, budget)?, budget),
        };
        let total = hunks.iter().map(|hunk| hunk.lines.len()).sum();
        let rest = change.rest(&hunks)?;
        if after != 0 && after >= total {
            return Err(ConversionError::Selection);
        }
        let outline = outline.as_ref().map(wire_outline).transpose()?.flatten();
        let page = |hunks| Detail::Text {
            total,
            after,
            outline: outline.clone(),
            rest,
            hunks,
        };
        // Size the page with the longest correlation ID, as for the file list.
        let empty = encode_detail(MAX_REQUEST_ID, page(Vec::new()), budget)?.len();
        let hunks = text_page(&hunks, after, MAX_ROWS, MAX_RESPONSE - empty, budget)?;
        if hunks.is_empty() && total > 0 {
            return Err(ConversionError::Limit);
        }
        encode_detail(request_id, page(hunks), budget)
    };
    let encoded = match closed {
        // A description has no rows.
        Some(_) if !open && after != 0 => Err(ConversionError::Selection),
        None => compute(change, budget),
        Some(_) if open => load(change).and_then(|[base, target]| {
            compute(&change.with_content(base.as_ref(), target.as_ref()), budget)
        }),
        Some(reason) => contents(change).and_then(|[old, new]| {
            let detail = Detail::Closed {
                reason: closed_reason(reason),
                old,
                new,
                openable: change.openable(),
            };
            encode_detail(request_id, detail, budget)
        }),
    };
    let reason = match encoded {
        Ok(bytes) => {
            return Ok(DetailReply {
                bytes,
                unavailable: false,
            });
        }
        Err(error) => unavailable(error)?,
    };
    // No partial rows or metadata survive a failed or exhausted detail.
    let bytes = encode_detail(
        request_id,
        Detail::Unavailable { reason },
        &Budget::new(budget.cancelled),
    )?;
    Ok(DetailReply {
        bytes,
        unavailable: true,
    })
}

/// The unchanged lines that a request asks for, in one file of the list.
#[derive(Clone, Copy)]
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) struct ContextRange<'a> {
    pub(super) file_id: &'a str,
    pub(super) open: bool,
    /// The first line, on the new side.
    pub(super) start: u32,
    pub(super) count: u32,
    pub(super) edge: Edge,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
#[cfg_attr(not(unix), allow(dead_code))]
enum Context<'a> {
    Lines { rows: Vec<WireRow<'a>> },
    Wait { seconds: u64 },
    Unavailable { reason: &'static str },
}

#[cfg_attr(not(unix), allow(dead_code))]
fn encode_context(
    request_id: u64,
    comparison_id: &str,
    generation: u64,
    range: ContextRange<'_>,
    context: Context<'_>,
    budget: &Budget<'_>,
) -> Result<Vec<u8>, ConversionError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Result<'a> {
        id: &'a str,
        generation: u64,
        file_id: &'a str,
        start: u32,
        context: Context<'a>,
    }
    let result = Result {
        id: comparison_id,
        generation,
        file_id: range.file_id,
        start: range.start,
        context,
    };
    encode(request_id, result, budget)
}

/// The request was refused before anything about the file was looked at.
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) fn context_wait_reply(
    request_id: u64,
    comparison_id: &str,
    generation: u64,
    range: ContextRange<'_>,
    seconds: u64,
    budget: &Budget<'_>,
) -> Result<Vec<u8>, ConversionError> {
    let context = Context::Wait { seconds };
    encode_context(
        request_id,
        comparison_id,
        generation,
        range,
        context,
        budget,
    )
}

/// Encode unchanged lines of one selected file. Its text diff is computed again
/// from the content, and one gap of it must hide the complete range. Lines that
/// do not fit are left out at the end of the range away from `edge`.
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) fn context_reply(
    request_id: u64,
    comparison_id: &str,
    value: &DiffManifest<'_>,
    range: ContextRange<'_>,
    load: impl FnOnce(&FileChange<'_>) -> Result<LoadedSides, ConversionError>,
    budget: &Budget<'_>,
) -> Result<DetailReply, ConversionError> {
    let change = selected(value, range.file_id, range.open)?;
    if !valid_request_id(request_id) {
        return Err(ConversionError::Invalid);
    }
    let generation = value.generation();
    let encode_rows = |id: u64, rows: Vec<WireRow<'_>>| {
        let context = Context::Lines { rows };
        encode_context(id, comparison_id, generation, range, context, budget)
    };
    let compute = |change: &FileChange<'_>| {
        let FileDetail::Text(hunks) = change.detail_by(budget.deadline, budget.cancelled)? else {
            return Err(ConversionError::Selection);
        };
        // An added or deleted file has no unchanged line, so this denies it.
        let lines = change
            .unchanged(&hunks, range.start as usize, range.count as usize)?
            .ok_or(ConversionError::Selection)?;
        let mut rows = lines
            .iter()
            .map(|line| wire_row(line, 0))
            .collect::<Result<Vec<_>, _>>()?;
        // Size the reply with the longest correlation ID, as for a detail.
        let mut room = MAX_RESPONSE - encode_rows(MAX_REQUEST_ID, Vec::new())?.len();
        let mut fits = |row: &WireRow<'_>| {
            budget.check()?;
            // A comma is counted for every row, also for the first one.
            let left = room.checked_sub(encoded_len(row)? + 1);
            room = left.unwrap_or_default();
            Ok::<_, ConversionError>(left.is_some())
        };
        match range.edge {
            Edge::Start => {
                let mut kept = 0;
                while kept < rows.len() && fits(&rows[kept])? {
                    kept += 1;
                }
                rows.truncate(kept);
            }
            Edge::End => {
                let mut dropped = rows.len();
                while dropped > 0 && fits(&rows[dropped - 1])? {
                    dropped -= 1;
                }
                rows.drain(..dropped);
            }
        }
        if rows.is_empty() {
            return Err(ConversionError::Limit);
        }
        encode_rows(request_id, rows)
    };
    let encoded = match change.closed() {
        None => compute(change),
        // Nothing of a closed file is shown until it is opened.
        Some(_) if !range.open => Err(ConversionError::Selection),
        Some(_) => load(change).and_then(|[base, target]| {
            compute(&change.with_content(base.as_ref(), target.as_ref()))
        }),
    };
    let reason = match encoded {
        Ok(bytes) => {
            return Ok(DetailReply {
                bytes,
                unavailable: false,
            });
        }
        Err(error) => unavailable(error)?,
    };
    let bytes = encode_context(
        request_id,
        comparison_id,
        generation,
        range,
        Context::Unavailable { reason },
        &Budget::new(budget.cancelled),
    )?;
    Ok(DetailReply {
        bytes,
        unavailable: true,
    })
}

#[cfg(test)]
mod context_tests;
#[cfg(test)]
mod cut_tests;
#[cfg(test)]
mod detail_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_writer_counts_full_envelope_and_escaping() {
        let cancelled = AtomicBool::new(false);
        let budget = Budget::new(&cancelled);
        let overhead = encode(1, "", &budget).unwrap().len();
        assert_eq!(
            encode(1, "a".repeat(MAX_RESPONSE - overhead), &budget)
                .unwrap()
                .len(),
            MAX_RESPONSE
        );
        assert_eq!(
            encode(1, "a".repeat(MAX_RESPONSE - overhead + 1), &budget),
            Err(ConversionError::Limit)
        );
        assert_eq!(
            encode(1, "\u{1}".repeat(MAX_RESPONSE / 6), &budget),
            Err(ConversionError::Limit)
        );
        cancelled.store(true, Ordering::Relaxed);
        assert_eq!(encode(1, "x", &budget), Err(ConversionError::Cancelled));
    }

    #[test]
    fn api_document_limits_match_the_backend() {
        let (_, rest) = include_str!("../../docs/API.md")
            .split_once("\n```json limits\n")
            .unwrap();
        let (json, _) = rest.split_once("\n```").unwrap();
        let limits: serde_json::Value = serde_json::from_str(json).unwrap();
        for (name, value) in [
            ("files", MAX_FILES),
            ("pathBytes", MAX_PATH_TOTAL),
            ("path", MAX_PATH_FIELD),
            ("hunks", MAX_HUNKS),
            ("rows", MAX_ROWS),
            ("field", MAX_FIELD),
            ("cutText", MAX_CUT_TEXT),
            ("line", MAX_LINES),
            ("detailRows", MAX_DETAIL_ROWS),
            ("contextLines", MAX_CONTEXT_LINES as usize),
            ("functions", crate::diff::MAX_FUNCTIONS),
            ("functionName", crate::diff::MAX_NAME),
            ("outlineBytes", MAX_OUTLINE),
            ("textBytes", MAX_RESPONSE),
            ("responseBytes", MAX_RESPONSE),
        ] {
            assert_eq!(limits[name], value, "{name}");
        }
        #[cfg(unix)]
        assert_eq!(
            limits["contextWait"],
            crate::session::allowance::MAX_WAIT.as_secs()
        );
        assert_eq!(limits["largeBytes"], crate::diff::LARGE_FILE_BYTES);
    }

    const CMP: &str = "fixture";

    // Modified files share a raw path on both sides; `length` is that raw length.
    fn modified(lengths: &[usize]) -> (Vec<CapturedEntry>, Vec<CapturedEntry>) {
        let side = |oid: u8, body: &[u8]| {
            lengths
                .iter()
                .enumerate()
                .map(|(i, length)| {
                    let mut path = format!("{i:05}").into_bytes();
                    path.resize((*length).max(5), b'x');
                    CapturedEntry::synthetic(
                        &path,
                        gix_hash::ObjectId::from_bytes_or_panic(&[oid; 20]),
                        CapturedEntryKind::Regular,
                        Some(body),
                    )
                })
                .collect::<Vec<_>>()
        };
        (side(1, b"old\n"), side(2, b"new\n"))
    }

    fn with_manifest<T>(
        (base, target): (Vec<CapturedEntry>, Vec<CapturedEntry>),
        check: impl FnOnce(&DiffManifest<'_>) -> T,
    ) -> T {
        let cancelled = AtomicBool::new(false);
        check(&DiffManifest::from_entries(1, &base, &target, &cancelled).unwrap())
    }

    fn page(
        id: u64,
        title: &str,
        value: &DiffManifest<'_>,
        after: u64,
    ) -> Result<Vec<u8>, ConversionError> {
        let cancelled = AtomicBool::new(false);
        manifest_reply(id, CMP, title, value, after, &mut Budget::new(&cancelled))
    }

    fn selected(value: &DiffManifest<'_>, file: &str) -> Result<DetailReply, ConversionError> {
        let cancelled = AtomicBool::new(false);
        let load = |_: &FileChange<'_>| panic!("not opened");
        let mut budget = Budget::new(&cancelled);
        detail_reply(1, CMP, value, file, false, 0, load, &mut budget)
    }

    fn decoded(bytes: &[u8]) -> serde_json::Value {
        serde_json::from_slice::<serde_json::Value>(bytes).unwrap()["result"].clone()
    }

    /// Follow every page, checking each one, and return the per-page sizes.
    fn all_pages(value: &DiffManifest<'_>) -> Vec<usize> {
        let total = value.changes().len();
        let mut sizes = Vec::new();
        let mut after = 0;
        loop {
            let bytes = page(MAX_REQUEST_ID, "demo", value, after as u64).unwrap();
            assert!(bytes.len() <= MAX_RESPONSE);
            let result = decoded(&bytes);
            assert_eq!(result["listed"], true);
            assert_eq!(result["total"], total);
            assert_eq!(result["after"], after);
            let files = result["files"].as_array().unwrap();
            assert!(total == 0 || !files.is_empty());
            for (i, file) in files.iter().enumerate() {
                assert_eq!(file["id"], format!("f{}", after + i + 1));
                let path = value.changes()[after + i].target().unwrap().path();
                assert_eq!(file["newPath"], super::super::encode_hex(path));
                assert_eq!(file["oldPath"], file["newPath"]);
            }
            sizes.push(files.len());
            after += files.len();
            if after == total {
                return sizes;
            }
        }
    }

    // M2-05, SR-31, T-11: every file is delivered once, in order, in bounded pages.
    #[test]
    fn pages_cover_lists_of_every_size() {
        for count in [0, 1, 64, 65, 2000] {
            with_manifest(modified(&vec![40; count]), |manifest| {
                let sizes = all_pages(manifest);
                assert_eq!(sizes.iter().sum::<usize>(), count);
                // Short paths fill far more than 64 entries in one page.
                if count == 2000 {
                    assert!(sizes.len() > 1 && sizes[0] > 900, "{sizes:?}");
                } else {
                    assert_eq!(sizes, [count]);
                }
            });
        }
    }

    // T-14: an unlistable comparison is a normal result with the true total.
    #[test]
    fn more_than_2000_files_are_not_listed_and_never_look_empty() {
        for count in [2001, 32768 / 2] {
            with_manifest(modified(&vec![8; count]), |manifest| {
                let result = decoded(&page(1, "demo", manifest, 0).unwrap());
                assert_eq!(
                    result,
                    serde_json::json!({"id":CMP,"text":"demo","generation":1,
                        "listed":false,"total":count,"after":0,"files":[]})
                );
                assert_eq!(
                    page(1, "demo", manifest, 1),
                    Err(ConversionError::Selection)
                );
                for file in ["f1", "f2000"] {
                    assert!(matches!(
                        selected(manifest, file),
                        Err(ConversionError::Selection)
                    ));
                }
            });
        }
    }

    // The viewer accepts totals up to this value (`limits.total` in contract.ts).
    #[test]
    fn the_largest_possible_total_is_reported() {
        let side = |prefix: &str| {
            (0..crate::repository::MAX_SIDE_FILES)
                .map(|n| {
                    CapturedEntry::synthetic(
                        format!("{prefix}{n:05}").as_bytes(),
                        gix_hash::ObjectId::from_bytes_or_panic(&[prefix.as_bytes()[0]; 20]),
                        CapturedEntryKind::Regular,
                        None,
                    )
                })
                .collect::<Vec<_>>()
        };
        with_manifest((side("a"), side("b")), |manifest| {
            let result = decoded(&page(1, "demo", manifest, 0).unwrap());
            assert_eq!(result["listed"], false);
            assert_eq!(result["total"], 65536);
        });
    }

    #[test]
    fn hex_path_total_is_listed_at_two_mebibytes_and_not_above() {
        // 128 files with two 4096-byte paths are exactly 2 MiB of hexadecimal.
        let at = vec![4096; 128];
        with_manifest(modified(&at), |manifest| {
            assert_eq!(all_pages(manifest).iter().sum::<usize>(), 128);
            assert!(!selected(manifest, "f128").unwrap().unavailable);
        });
        let (base, mut target) = modified(&at);
        target.push(CapturedEntry::synthetic(
            b"z",
            gix_hash::ObjectId::from_bytes_or_panic(&[3; 20]),
            CapturedEntryKind::Regular,
            Some(b"added"),
        ));
        with_manifest((base, target), |manifest| {
            let result = decoded(&page(1, "demo", manifest, 0).unwrap());
            assert_eq!(result["listed"], false);
            assert_eq!(result["total"], 129);
            assert_eq!(result["files"], serde_json::json!([]));
            assert!(matches!(
                selected(manifest, "f1"),
                Err(ConversionError::Selection)
            ));
        });
    }

    // Every raw path the reader accepts can be sent, so a page always progresses.
    #[test]
    fn maximum_length_paths_make_small_pages() {
        with_manifest(modified(&[4096]), |manifest| {
            let title = "x".repeat(512);
            let bytes = page(MAX_REQUEST_ID, &title, manifest, 0).unwrap();
            assert!(bytes.len() > 4 * 4096 && bytes.len() < MAX_RESPONSE);
            assert_eq!(
                decoded(&bytes)["files"][0]["oldPath"]
                    .as_str()
                    .unwrap()
                    .len(),
                8192
            );
        });
        with_manifest(modified(&vec![4096; 100]), |manifest| {
            let sizes = all_pages(manifest);
            assert_eq!(sizes.iter().sum::<usize>(), 100);
            assert!(sizes.len() >= 7 && sizes[0] == 15, "{sizes:?}");
        });
        with_manifest(modified(&[4097]), |manifest| {
            assert_eq!(page(1, "demo", manifest, 0), Err(ConversionError::Limit));
        });
    }

    // A page with no room for its next file is an error, never an empty page.
    #[test]
    fn a_page_that_cannot_progress_is_an_error() {
        with_manifest(modified(&[40]), |manifest| {
            let title = "x".repeat(MAX_RESPONSE - 200);
            assert_eq!(page(1, &title, manifest, 0), Err(ConversionError::Limit));
        });
    }

    #[test]
    fn denied_positions_and_selections() {
        with_manifest(modified(&[]), |manifest| {
            assert_eq!(decoded(&page(1, "demo", manifest, 0).unwrap())["total"], 0);
            assert_eq!(
                page(1, "demo", manifest, 1),
                Err(ConversionError::Selection)
            );
        });
        with_manifest(modified(&vec![8; 65]), |manifest| {
            assert!(page(1, "demo", manifest, 64).is_ok());
            for after in [65, 66, 1999, u64::MAX] {
                assert_eq!(
                    page(1, "demo", manifest, after),
                    Err(ConversionError::Selection)
                );
            }
        });
        with_manifest(modified(&vec![8; 2000]), |manifest| {
            for file in ["f1", "f65", "f2000"] {
                assert!(!selected(manifest, file).unwrap().unavailable);
            }
            for file in ["f2001", "f10000", "f0", "f01", "f0001"] {
                assert!(matches!(
                    selected(manifest, file),
                    Err(ConversionError::Selection)
                ));
            }
        });
        with_manifest(modified(&vec![8; 65]), |manifest| {
            assert!(matches!(
                selected(manifest, "f66"),
                Err(ConversionError::Selection)
            ));
        });
    }

    // SR-31: a malformed object can declare any size and must stay listed. The
    // viewer accepts only integers that it can represent.
    #[test]
    fn declared_sizes_are_bounded_on_the_wire() {
        let (base, mut target) = modified(&[1]);
        target[0] =
            CapturedEntry::synthetic(target[0].path(), target[0].id(), target[0].kind(), None);
        target[0].set_size(u64::MAX);
        with_manifest((base, target), |manifest| {
            let reply = selected(manifest, "f1").unwrap();
            assert!(!reply.unavailable);
            let detail = &decoded(&reply.bytes)["detail"];
            assert_eq!(detail["kind"], "closed");
            assert_eq!(detail["openable"], false);
            assert_eq!(detail["new"]["size"], MAX_SAFE_INTEGER);
        });
    }

    #[test]
    fn detail_needs_a_valid_request_id() {
        with_manifest(modified(&[8]), |manifest| {
            let cancelled = AtomicBool::new(false);
            for id in [0, MAX_REQUEST_ID + 1] {
                let mut budget = Budget::new(&cancelled);
                assert!(matches!(
                    detail_reply(
                        id,
                        CMP,
                        manifest,
                        "f1",
                        false,
                        0,
                        |_| panic!("not opened"),
                        &mut budget
                    ),
                    Err(ConversionError::Invalid)
                ));
            }
        });
    }

    #[test]
    fn page_boundaries_are_independent_of_request_id_width() {
        with_manifest(modified(&vec![700; 200]), |manifest| {
            let first = page(MAX_REQUEST_ID, "", manifest, 0).unwrap();
            let count = decoded(&first)["files"].as_array().unwrap().len();
            assert!(count < 200);
            let slack = MAX_RESPONSE - first.len();
            for (padding, expected) in [(slack, count), (slack + 1, count - 1)] {
                let title = "x".repeat(padding);
                for id in [1, MAX_REQUEST_ID] {
                    let bytes = page(id, &title, manifest, 0).unwrap();
                    assert_eq!(decoded(&bytes)["files"].as_array().unwrap().len(), expected);
                    if padding == slack {
                        let width = (MAX_REQUEST_ID.ilog10() - id.ilog10()) as usize;
                        assert_eq!(bytes.len(), MAX_RESPONSE - width);
                    }
                }
            }
        });
    }

    #[test]
    fn cancelled_page_is_not_produced() {
        with_manifest(modified(&vec![8; 65]), |manifest| {
            let cancelled = AtomicBool::new(true);
            assert_eq!(
                manifest_reply(1, CMP, "demo", manifest, 64, &mut Budget::new(&cancelled)),
                Err(ConversionError::Cancelled)
            );
        });
    }

    #[test]
    fn wire_conversion_field_and_hex_limits() {
        let cancelled = AtomicBool::new(false);
        let budget = Budget::new(&cancelled);
        assert_eq!(
            budget.hex(&vec![0; MAX_FIELD / 2]).unwrap().len(),
            MAX_FIELD
        );
        assert_eq!(
            budget.hex(&vec![0; MAX_FIELD / 2 + 1]),
            Err(ConversionError::Limit)
        );
    }
}

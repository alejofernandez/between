//! Bounded wire conversion of a computed manifest or a single selected detail.
use crate::diff::{
    DiffError, DiffManifest, FileChange, FileChangeKind, FileDetail, Hunk, LineKind,
};
use crate::repository::{CapturedEntry, CapturedEntryKind};
use serde::Serialize;
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub(super) const VERSION: u32 = 2;
const MAX_REQUEST_ID: u64 = 9_007_199_254_740_991;

pub(super) fn valid_request_id(id: u64) -> bool {
    (1..=MAX_REQUEST_ID).contains(&id)
}

pub(super) fn valid_generation(generation: u64) -> bool {
    (1..=2_147_483_647).contains(&generation)
}

pub(super) fn selection(id: &str) -> Option<usize> {
    let digits = id.strip_prefix('f')?;
    if digits.is_empty()
        || digits.len() > 2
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

const MAX_FILES: usize = 64;
const MAX_HUNKS: usize = 128;
const MAX_ROWS: usize = 2048;
const MAX_FIELD: usize = 4096;
const MAX_RESPONSE: usize = 256 * 1024;
const MAX_LINE: usize = 32768;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ConversionError {
    Limit,
    Cancelled,
    Invalid,
    Selection,
}

impl From<DiffError> for ConversionError {
    fn from(error: DiffError) -> Self {
        match error {
            DiffError::LimitExceeded(_) | DiffError::DeadlineExceeded => Self::Limit,
            DiffError::Cancelled => Self::Cancelled,
            DiffError::UnknownFile => Self::Selection,
            _ => Self::Invalid,
        }
    }
}

pub(super) struct Budget<'a> {
    cancelled: &'a AtomicBool,
    deadline: Instant,
    text: usize,
}

impl<'a> Budget<'a> {
    pub(super) fn new(cancelled: &'a AtomicBool) -> Self {
        Self {
            cancelled,
            deadline: Instant::now() + Duration::from_secs(5),
            text: MAX_RESPONSE,
        }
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
    fn charge(&mut self, len: usize) -> Result<(), ConversionError> {
        self.check()?;
        if len > MAX_FIELD {
            return Err(ConversionError::Limit);
        }
        self.text = self.text.checked_sub(len).ok_or(ConversionError::Limit)?;
        Ok(())
    }
    fn hex(&mut self, bytes: &[u8]) -> Result<String, ConversionError> {
        let len = bytes.len().checked_mul(2).ok_or(ConversionError::Limit)?;
        self.charge(len)?;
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
}

fn mode(entry: &CapturedEntry) -> &'static str {
    match entry.kind() {
        CapturedEntryKind::Regular => "100644",
        CapturedEntryKind::Executable => "100755",
        CapturedEntryKind::Symlink => "120000",
        CapturedEntryKind::Gitlink => "160000",
    }
}

fn file(
    change: &FileChange<'_>,
    selection: usize,
    budget: &mut Budget<'_>,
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
        old_path: old.map(|entry| budget.hex(entry.path())).transpose()?,
        new_path: new.map(|entry| budget.hex(entry.path())).transpose()?,
        old_mode: old.map(mode),
        new_mode: new.map(mode),
    })
}

fn manifest(
    value: &DiffManifest<'_>,
    budget: &mut Budget<'_>,
) -> Result<Vec<File>, ConversionError> {
    if value.changes().len() > MAX_FILES {
        return Err(ConversionError::Limit);
    }
    value
        .changes()
        .iter()
        .enumerate()
        .map(|(i, change)| file(change, i, budget))
        .collect()
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Detail<'a> {
    Text {
        hunks: Vec<WireHunk<'a>>,
    },
    Binary,
    Metadata,
    Unavailable,
    Symlink {
        old: Option<String>,
        new: Option<String>,
    },
    Gitlink {
        old: Option<String>,
        new: Option<String>,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WireHunk<'a> {
    old_start: usize,
    old_count: usize,
    new_start: usize,
    new_count: usize,
    rows: Vec<WireRow<'a>>,
}

#[derive(Serialize)]
struct WireRow<'a> {
    kind: &'static str,
    old: Option<usize>,
    new: Option<usize>,
    text: &'a str,
    ending: &'static str,
}

fn text_hunks<'a>(
    hunks: Vec<Hunk<'a>>,
    budget: &mut Budget<'_>,
) -> Result<Vec<WireHunk<'a>>, ConversionError> {
    if hunks.len() > MAX_HUNKS {
        return Err(ConversionError::Limit);
    }
    let mut remaining = MAX_ROWS;
    let mut result = Vec::with_capacity(hunks.len());
    for hunk in hunks {
        budget.check()?;
        remaining = remaining
            .checked_sub(hunk.lines.len())
            .ok_or(ConversionError::Limit)?;
        if hunk.old.start > MAX_LINE || hunk.new.start > MAX_LINE {
            return Err(ConversionError::Limit);
        }
        let mut rows = Vec::with_capacity(hunk.lines.len());
        for line in hunk.lines {
            let (bytes, ending) = if let Some(bytes) = line.bytes.strip_suffix(b"\r\n") {
                (bytes, "crlf")
            } else if let Some(bytes) = line.bytes.strip_suffix(b"\n") {
                (bytes, "lf")
            } else {
                (line.bytes, "none")
            };
            budget.charge(bytes.len())?;
            if line.old_line.is_some_and(|n| n > MAX_LINE)
                || line.new_line.is_some_and(|n| n > MAX_LINE)
            {
                return Err(ConversionError::Limit);
            }
            rows.push(WireRow {
                kind: match line.kind {
                    LineKind::Addition => "addition",
                    LineKind::Deletion => "deletion",
                    LineKind::Context => "context",
                },
                old: line.old_line,
                new: line.new_line,
                text: std::str::from_utf8(bytes).map_err(|_| ConversionError::Invalid)?,
                ending,
            });
        }
        result.push(WireHunk {
            old_start: hunk.old.start,
            old_count: hunk.old.count,
            new_start: hunk.new.start,
            new_count: hunk.new.count,
            rows,
        });
    }
    Ok(result)
}

fn detail<'a>(
    value: FileDetail<'a>,
    budget: &mut Budget<'_>,
) -> Result<Detail<'a>, ConversionError> {
    budget.check()?;
    Ok(match value {
        FileDetail::MetadataOnly | FileDetail::TypeChanged => Detail::Metadata,
        FileDetail::Binary { .. } => Detail::Binary,
        FileDetail::Symlink { base, target } => Detail::Symlink {
            old: base.map(|bytes| budget.hex(bytes)).transpose()?,
            new: target.map(|bytes| budget.hex(bytes)).transpose()?,
        },
        FileDetail::Gitlink { base, target } => Detail::Gitlink {
            old: base.map(|id| id.to_string()),
            new: target.map(|id| id.to_string()),
        },
        FileDetail::Text(hunks) => Detail::Text {
            hunks: text_hunks(hunks, budget)?,
        },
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

pub(super) fn session_reply(
    request_id: u64,
    comparison_id: &str,
    generation: u64,
    scopes: &[super::Scope],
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
            super::Scope::DiffRefresh => "diff:refresh",
        })
        .collect();
    encode(
        request_id,
        serde_json::json!({"comparison": comparison_id, "generation": generation, "scopes": scopes}),
        budget,
    )
}

/// Encode the complete manifest within the same bound as the selected detail.
pub(super) fn manifest_reply(
    request_id: u64,
    comparison_id: &str,
    title: &str,
    value: &DiffManifest<'_>,
    budget: &mut Budget<'_>,
) -> Result<Vec<u8>, ConversionError> {
    #[derive(Serialize)]
    struct Result<'a> {
        id: &'a str,
        text: &'a str,
        generation: u64,
        files: Vec<File>,
    }
    if !valid_request_id(request_id) {
        return Err(ConversionError::Invalid);
    }
    let files = manifest(value, budget)?;
    // Reserve room for the longest supported correlation ID. A manifest that
    // fits at one request ID must still fit when a later detail uses more digits.
    let limit = MAX_RESPONSE - (MAX_REQUEST_ID.ilog10() - request_id.ilog10()) as usize;
    encode_with_limit(
        request_id,
        Result {
            id: comparison_id,
            text: title,
            generation: value.generation(),
            files,
        },
        budget,
        limit,
    )
}

pub(super) struct DetailReply {
    pub(super) bytes: Vec<u8>,
    pub(super) unavailable: bool,
}

/// Resolve a selection only within a complete, encodable manifest. The same
/// conversion deadline applies to both checks; each response has its own byte
/// budget. A valid selected file may independently exceed the detail budget.
pub(super) fn detail_reply(
    request_id: u64,
    comparison_id: &str,
    title: &str,
    value: &DiffManifest<'_>,
    file_id: &str,
    budget: &mut Budget<'_>,
) -> Result<DetailReply, ConversionError> {
    let index = selection(file_id).ok_or(ConversionError::Selection)?;
    if index >= value.changes().len() {
        return Err(ConversionError::Selection);
    }
    let mut manifest_budget = Budget {
        cancelled: budget.cancelled,
        deadline: budget.deadline,
        text: MAX_RESPONSE,
    };
    // Fully validate the manifest's encoded bound before allowing a detail.
    // Discard the manifest bytes, as only the selected detail can be delivered.
    manifest_reply(
        request_id,
        comparison_id,
        title,
        value,
        &mut manifest_budget,
    )?;

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Result<'a> {
        id: &'a str,
        generation: u64,
        file_id: &'a str,
        detail: Detail<'a>,
    }
    let result = |detail| Result {
        id: comparison_id,
        generation: value.generation(),
        file_id,
        detail,
    };
    let encoded = value
        .detail(index, budget.cancelled)
        .map_err(ConversionError::from)
        .and_then(|value| detail(value, budget))
        .and_then(|detail| encode(request_id, result(detail), budget));
    match encoded {
        Ok(bytes) => Ok(DetailReply {
            bytes,
            unavailable: false,
        }),
        Err(ConversionError::Limit) => {
            // No partial rows or metadata survive an exhausted detail budget.
            let bytes = encode(
                request_id,
                result(Detail::Unavailable),
                &Budget::new(budget.cancelled),
            )?;
            Ok(DetailReply {
                bytes,
                unavailable: true,
            })
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::{DiffLine, LineRange};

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
    fn manifest_encodability_is_independent_of_correlation_id_width() {
        let cancelled = AtomicBool::new(false);
        let entries = |extra_path_bytes: usize| {
            let mut base = Vec::new();
            let mut target = Vec::new();
            // Equal raw paths identify modified files. Distribute bytes to stay
            // below the individual field limit while exercising the total cap.
            for i in 0..MAX_FILES {
                let mut path = format!("fixture-{i:02}-").into_bytes();
                let extra =
                    extra_path_bytes / MAX_FILES + usize::from(i < extra_path_bytes % MAX_FILES);
                path.extend(std::iter::repeat_n(b'x', extra));
                base.push(CapturedEntry::synthetic(
                    &path,
                    gix_hash::ObjectId::from_bytes_or_panic(&[1; 20]),
                    CapturedEntryKind::Regular,
                    Some(b"old"),
                ));
                target.push(CapturedEntry::synthetic(
                    &path,
                    gix_hash::ObjectId::from_bytes_or_panic(&[2; 20]),
                    CapturedEntryKind::Regular,
                    Some(b"new"),
                ));
            }
            (base, target)
        };
        let (base, target) = entries(0);
        let manifest = DiffManifest::from_entries(1, &base, &target, &cancelled).unwrap();
        let baseline = manifest_reply(
            MAX_REQUEST_ID,
            "fixture",
            "demo",
            &manifest,
            &mut Budget::new(&cancelled),
        )
        .unwrap()
        .len();
        // Each added path byte is present as two hex digits in both oldPath
        // and newPath, and the trusted title fills any remainder.
        let (base, target) = entries((MAX_RESPONSE - baseline) / 4);
        let manifest = DiffManifest::from_entries(1, &base, &target, &cancelled).unwrap();
        let title = format!("demo{}", "x".repeat((MAX_RESPONSE - baseline) % 4));
        for id in [1, MAX_REQUEST_ID] {
            let bytes = manifest_reply(
                id,
                "fixture",
                &title,
                &manifest,
                &mut Budget::new(&cancelled),
            )
            .unwrap();
            assert_eq!(
                bytes.len(),
                MAX_RESPONSE - (MAX_REQUEST_ID.ilog10() - id.ilog10()) as usize
            );
            let reply = detail_reply(
                id,
                "fixture",
                &title,
                &manifest,
                "f1",
                &mut Budget::new(&cancelled),
            )
            .unwrap();
            assert!(!reply.unavailable);
            let oversized = format!("{title}x");
            assert_eq!(
                manifest_reply(
                    id,
                    "fixture",
                    &oversized,
                    &manifest,
                    &mut Budget::new(&cancelled)
                ),
                Err(ConversionError::Limit)
            );
            assert!(matches!(
                detail_reply(
                    id,
                    "fixture",
                    &oversized,
                    &manifest,
                    "f1",
                    &mut Budget::new(&cancelled)
                ),
                Err(ConversionError::Limit)
            ));
        }
    }

    #[test]
    fn wire_conversion_row_hunk_field_and_hex_limits() {
        let cancelled = AtomicBool::new(false);
        let mut budget = Budget::new(&cancelled);
        assert_eq!(
            budget.hex(&vec![0; MAX_FIELD / 2]).unwrap().len(),
            MAX_FIELD
        );
        assert_eq!(
            budget.hex(&vec![0; MAX_FIELD / 2 + 1]),
            Err(ConversionError::Limit)
        );
        let hunks = |n: usize| Hunk {
            old: LineRange { start: 0, count: 0 },
            new: LineRange { start: 1, count: n },
            lines: (1..=n)
                .map(|i| DiffLine {
                    kind: LineKind::Addition,
                    old_line: None,
                    new_line: Some(i),
                    bytes: b"x\n",
                })
                .collect(),
        };
        assert!(text_hunks(vec![hunks(MAX_ROWS)], &mut Budget::new(&cancelled)).is_ok());
        assert!(matches!(
            text_hunks(vec![hunks(MAX_ROWS + 1)], &mut Budget::new(&cancelled)),
            Err(ConversionError::Limit)
        ));
        assert!(matches!(
            text_hunks(
                (0..=MAX_HUNKS).map(|_| hunks(1)).collect(),
                &mut Budget::new(&cancelled)
            ),
            Err(ConversionError::Limit)
        ));
        assert!(Budget::new(&cancelled).charge(MAX_FIELD).is_ok());
        assert_eq!(
            Budget::new(&cancelled).charge(MAX_FIELD + 1),
            Err(ConversionError::Limit)
        );
    }
}

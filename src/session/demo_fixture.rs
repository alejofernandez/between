//! Fixed captured bytes for the standalone demo. No repository discovery or I/O.
use crate::repository::{CapturedEntry, CapturedEntryKind as Kind};
use gix_hash::ObjectId;

pub(super) struct DemoSnapshot {
    pub(super) base: Vec<CapturedEntry>,
    pub(super) target: Vec<CapturedEntry>,
}

pub(super) const GENERATION: u64 = 1;

// Identity labels are explicit synthetic IDs. Equal identities represent exactly
// equal fixture bytes, including the renamed and mode-only entries.
fn entry(path: &[u8], kind: Kind, identity: u8, bytes: Option<&[u8]>) -> CapturedEntry {
    CapturedEntry::synthetic(
        path,
        ObjectId::from_bytes_or_panic(&[identity; 20]),
        kind,
        bytes,
    )
}

fn file(path: &[u8], identity: u8, bytes: &[u8]) -> CapturedEntry {
    entry(path, Kind::Regular, identity, Some(bytes))
}

impl DemoSnapshot {
    pub(super) fn new(comparison: super::ComparisonId) -> Self {
        if comparison == super::ComparisonId::DemoB {
            return Self {
                base: Vec::new(),
                target: Vec::new(),
            };
        }
        let old = b"export function greet(name: string) {\n  const prefix = \"Hello\";\n  return prefix + name;\r\n}\n\n// Demonstration\n// Unchanged one\n// Unchanged two\n// Unchanged three\n// Unchanged four\n// Unchanged five\n// Display example\nconsole.log(greet(\"world\"));";
        let new = b"export function greet(name: string) {\n  const prefix = \"Hello\";\n  const message = `<em>literal markup</em> & \"quotes\"`;\r\n  return `${prefix}, ${name}!`;\n}\n\n// Demonstration\n// Unchanged one\n// Unchanged two\n// Unchanged three\n// Unchanged four\n// Unchanged five\n// Display example\nconsole.log(greet(\"Between\"));";
        let mut base = vec![
            file(b"src/greeting.ts", 1, old),
            file(b"src/legacy.ts", 2, b"export const legacy = true;\n"),
            file(b"docs/intro.md", 3, b"# Overview\n"),
            file(b"scripts/check.sh", 4, b"#!/bin/sh\n"),
            file(b"assets/icon.bin", 5, b"\x00\xff"),
            file(b"config", 6, b"setting=old\n"),
            entry(b"current", Kind::Symlink, 7, Some(b"old\xff")),
            entry(b"vendor/example", Kind::Gitlink, 8, None),
            file(b"src/unchanged.ts", 9, b"unchanged\n"),
        ];
        let long = vec![b'x'; 4097];
        let mut target = vec![
            file(b"src/greeting.ts", 10, new),
            file(
                b"src/<b>literal</b>&\"quotes\"-\xff.ts",
                11,
                "// literal \u{202e}\tcontrol\n".as_bytes(),
            ),
            file(b"docs/overview.md", 3, b"# Overview\n"),
            entry(
                b"scripts/check.sh",
                Kind::Executable,
                4,
                Some(b"#!/bin/sh\n"),
            ),
            file(b"assets/icon.bin", 12, b"\x00\xfe"),
            entry(b"config", Kind::Symlink, 13, Some(b"new-config")),
            entry(b"current", Kind::Symlink, 14, Some(b"new\xfe")),
            entry(b"vendor/example", Kind::Gitlink, 15, None),
            file(b"src/unchanged.ts", 9, b"unchanged\n"),
            file(b"generated/large.txt", 16, &long),
            file(b"src/empty.ts", 17, b""),
        ];
        base.sort_by(|a, b| a.path().cmp(b.path()));
        target.sort_by(|a, b| a.path().cmp(b.path()));
        Self { base, target }
    }
}

//! Measure captures of a synthetic repository at the target size of ADR 0022:
//!
//! `cargo test --release --lib scale -- --ignored --nocapture`
//!
//! Each case runs in its own process, so that its peak memory excludes the
//! fixture and the other cases.
use super::*;
use crate::repository::reader::tests::packed;
use gix_pack::data::entry::Header;
use std::{env, ffi::OsStr, process::Command};

const FILES: usize = 20_000;
const CHANGED: usize = 2_000;
const PER_DIRECTORY: usize = 40;
const NAME: &str = "repository::reader::snapshot::tests::scale::capture_at_target_size";
const ENDPOINTS: [(&str, &str); 4] = [
    ("base", "tip"),
    ("base", "INDEX"),
    ("base", "WORK"),
    ("INDEX", "WORK"),
];

/// About 5 KiB of text that differs in every file, with one edited line.
fn text(file: usize, version: usize) -> Vec<u8> {
    let mut state = file as u64 + 1;
    let mut text = String::new();
    for line in 0..100 + file % 60 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let version = if line == 50 { version } else { 0 };
        let word = state >> 40;
        text += &format!("line {line:03} {state:016x} {word:08x} {version}\n");
    }
    text.into_bytes()
}

fn path(file: usize) -> String {
    let directory = file / PER_DIRECTORY;
    format!("d{:02}/s{:02}/f{file:05}", directory / 25, directory % 25)
}

fn fixture(packed_objects: bool) -> (Repo, [ObjectId; 2]) {
    let repo = Repo::new();
    let mut objects: Vec<(ObjectId, Kind, Vec<u8>)> = Vec::new();
    let mut add = |kind, body: Vec<u8>| {
        let id = gix_object::compute_hash(HashKind::Sha1, kind, &body).unwrap();
        objects.push((id, kind, body));
        id
    };
    let is_changed = |file: usize| file.is_multiple_of(FILES / CHANGED);
    let old: Vec<_> = (0..FILES).map(|n| add(Kind::Blob, text(n, 0))).collect();
    let new: Vec<_> = (0..FILES)
        .map(|n| {
            if is_changed(n) {
                add(Kind::Blob, text(n, 1))
            } else {
                old[n]
            }
        })
        .collect();
    let mut trees = |blobs: &[ObjectId]| {
        let mut levels: [Vec<u8>; 2] = Default::default();
        let mut directories = Vec::new();
        for (n, blobs) in blobs.chunks(PER_DIRECTORY).enumerate() {
            let mut body = Vec::new();
            for (m, id) in blobs.iter().enumerate() {
                body.extend(format!("100644 f{:05}\0", n * PER_DIRECTORY + m).bytes());
                body.extend_from_slice(id.as_slice());
            }
            directories.push(add(Kind::Tree, body));
        }
        for (n, group) in directories.chunks(25).enumerate() {
            levels[1].clear();
            for (m, id) in group.iter().enumerate() {
                levels[1].extend(format!("40000 s{m:02}\0").bytes());
                levels[1].extend_from_slice(id.as_slice());
            }
            let id = add(Kind::Tree, levels[1].clone());
            levels[0].extend(format!("40000 d{n:02}\0").bytes());
            levels[0].extend_from_slice(id.as_slice());
        }
        add(Kind::Tree, std::mem::take(&mut levels[0]))
    };
    let (old_tree, new_tree) = (trees(&old), trees(&new));
    objects.sort_by_key(|object| object.0);
    objects.dedup_by_key(|object| object.0);
    if packed_objects {
        let mut pack = packed::start_pack(objects.len() as u32);
        let entries: Vec<_> = objects
            .iter()
            .map(|(id, kind, body)| {
                let header = if *kind == Kind::Tree {
                    Header::Tree
                } else {
                    Header::Blob
                };
                packed::append_entry(&mut pack, *id, header, body)
            })
            .collect();
        println!("pack: {} objects, {} bytes", entries.len(), pack.len());
        packed::write_pack(&repo, pack, &entries);
    } else {
        for (_, kind, body) in &objects {
            repo.write_object(*kind, body);
        }
    }
    let base = commit(&repo, old_tree, &[], "base", 1);
    let tip = commit(&repo, new_tree, &[base], "tip", 1);
    let paths: Vec<_> = (0..FILES).map(path).collect();
    let staged: Vec<_> = (paths.iter().zip(&old).enumerate())
        .map(|(n, (path, id))| {
            // Half of the changes are staged, and all are in the working copy.
            let id = if n % (2 * FILES / CHANGED) == 0 {
                new[n]
            } else {
                *id
            };
            (0o100644, id, path.as_bytes(), 0, None)
        })
        .collect();
    fs::write(repo.git.join("index"), index(2, &staged, b"")).unwrap();
    let root = repo.git.parent().unwrap();
    for (n, path) in paths.iter().enumerate() {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text(n, usize::from(is_changed(n)))).unwrap();
    }
    (repo, [base, tip])
}

fn report(label: &str, reads: &ReadBudget, entries: &tree::TreeBudget) {
    let full = (ReadBudget::comparison(), tree::TreeBudget::new());
    println!(
        "  {label}: used lookups {}, file bytes {}, work bytes {}, entries {}, path bytes {}",
        full.0.lookups - reads.lookups,
        full.0.files - reads.files,
        full.0.work - reads.work,
        full.1.entries - entries.entries,
        full.1.path_bytes - entries.path_bytes,
    );
}

fn measure(git: &Path, base: &[u8], target: &[u8]) {
    let open = || {
        let layout = RepositoryLayout::authorize(RepositoryGrants {
            worktree: git.parent().unwrap(),
            git_dir: None,
            common_dir: None,
        });
        RepositoryReader::new(layout.unwrap()).unwrap()
    };
    let cancelled = AtomicBool::new(false);
    let mode = Some(ComparisonMode::Direct);
    let start = Instant::now();
    let mut owner = SnapshotOwner::new(open(), base, target, mode, &cancelled).unwrap();
    println!("  capture: {:?}", start.elapsed());
    let captured = |owner: &SnapshotOwner| {
        let entries = owner
            .current()
            .base()
            .iter()
            .chain(owner.current().target());
        let sizes = entries.map(|entry| entry.bytes().expect("captured").len());
        sizes.fold((0, 0), |(count, total), size| (count + 1, total + size))
    };
    println!("  differing entries and bytes: {:?}", captured(&owner));
    if env::var_os("BETWEEN_SCALE_REFRESH").is_some() {
        let start = Instant::now();
        assert_eq!(owner.refresh(1, &cancelled), Ok(2));
        println!("  refresh: {:?}", start.elapsed());
    }
    drop(owner);

    // The same steps again, keeping the budgets.
    let reader = open();
    let mut entries = tree::TreeBudget::new();
    let budget = ReadBudget::comparison();
    if target != b"INDEX" && target != b"WORK" {
        let comparison = reader
            .resolve_comparison(base, target, mode, &cancelled)
            .unwrap();
        let mut budget = budget;
        tree::capture(&reader, comparison, &cancelled, &mut budget, &mut entries).unwrap();
        report("without resolution", &budget, &entries);
        return;
    }
    let (pinned, mut budget) = if base == b"INDEX" {
        (None, budget)
    } else {
        let (endpoint, mut budget) =
            revision::resolve_one(&reader, base, &cancelled, budget).unwrap();
        let listing = tree::list(
            &reader,
            endpoint.tree,
            &cancelled,
            &mut budget,
            &mut entries,
        );
        (Some(listing.unwrap()), budget)
    };
    report("committed listing", &budget, &entries);
    content::LocalCapture {
        pinned: pinned.as_deref(),
        work: target == b"WORK",
        local_is_base: false,
        previous: None,
    }
    .capture(&reader, &cancelled, &mut budget, &mut entries)
    .unwrap();
    report("whole capture", &budget, &entries);
}

#[test]
#[ignore = "a measurement; run it in a release build"]
fn capture_at_target_size() {
    if let Some(git) = env::var_os("BETWEEN_SCALE_GIT") {
        let value = |name| env::var(name).unwrap().into_bytes();
        measure(
            Path::new(&git),
            &value("BETWEEN_SCALE_BASE"),
            &value("BETWEEN_SCALE_TARGET"),
        );
        return;
    }
    for packed_objects in [true, false] {
        let (repo, commits) = fixture(packed_objects);
        let [base, tip] = commits.map(|id| id.to_string());
        let name = |endpoint: &str| match endpoint {
            "base" => base.clone(),
            "tip" => tip.clone(),
            other => other.to_owned(),
        };
        for (old, new) in ENDPOINTS {
            for refresh in [false, true] {
                if refresh && new == "tip" {
                    continue;
                }
                println!("packed={packed_objects} {old}..{new} refresh={refresh}");
                let mut command = Command::new("/usr/bin/time");
                command
                    .arg(if cfg!(target_os = "macos") {
                        "-l"
                    } else {
                        "-v"
                    })
                    .arg(env::current_exe().unwrap())
                    .args([OsStr::new(NAME), OsStr::new("--exact")])
                    .args(["--ignored", "--nocapture"])
                    .env("BETWEEN_SCALE_GIT", &repo.git)
                    .env("BETWEEN_SCALE_BASE", name(old))
                    .env("BETWEEN_SCALE_TARGET", name(new));
                if refresh {
                    command.env("BETWEEN_SCALE_REFRESH", "1");
                }
                let output = command.output().unwrap();
                let errors = String::from_utf8_lossy(&output.stderr);
                assert!(output.status.success(), "{errors}");
                for line in String::from_utf8_lossy(&output.stdout).lines() {
                    if line.starts_with("  ") {
                        println!("{line}");
                    }
                }
                for line in errors.lines() {
                    if line.to_lowercase().contains("maximum resident") {
                        println!("  {}", line.trim());
                    }
                }
            }
        }
    }
}

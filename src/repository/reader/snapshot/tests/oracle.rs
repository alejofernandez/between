//! Compare every capture with a simple complete one over random repositories.
//!
//! The complete capture reads all files of both sides, as the reader did before
//! US-023, and lets the manifest find the differences. It shares only object
//! lookup and index decoding with the code under test. The working copy is read
//! with the standard library and a fixed model of the generated ignore rules.
use super::*;
use crate::{
    diff::{ClosedReason, DiffError, DiffManifest, FileChangeKind, FileDetail},
    repository::CapturedContent,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    time::{Duration, UNIX_EPOCH},
};

struct Random(u64);
impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % bound as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())].clone()
    }
}

const LARGE: usize = 512 * 1024;

type Kind_ = CapturedEntryKind;
/// Path to kind and bytes. The bytes of a gitlink are its commit ID.
type Files = BTreeMap<Vec<u8>, (Kind_, Vec<u8>)>;

// Names whose raw order differs from Git's directory order, and names that the
// fixed ignore rules match.
const NAMES: [&[u8]; 10] = [
    b"Cargo.lock",
    b"a",
    b"a.c",
    b"a-b",
    b"a0",
    b"b",
    b"dir",
    b"skip",
    b"x.ign",
    b"z",
];
const RULES: &[u8] = b"*.ign\nskip/\n";

fn random_path(random: &mut Random) -> Vec<u8> {
    let depth = 1 + random.below(3);
    let names: Vec<_> = (0..depth).map(|_| random.pick(&NAMES)).collect();
    names.join(&b'/')
}

fn random_bytes(random: &mut Random) -> Vec<u8> {
    // Rare, because every one is hashed and compared several times.
    if random.chance(6) {
        let mut text = b"x\n".to_vec();
        text.resize(LARGE + random.below(2), b'x');
        return text;
    }
    match random.below(8) {
        0 => Vec::new(),
        1 => b"binary\0\xff".to_vec(),
        // Few values of equal length make duplicates and same-size edits common.
        2..=5 => format!("line {}\n", random.below(4)).into_bytes(),
        _ => {
            let mut text = Vec::new();
            for n in 0..random.below(30) {
                let ending = if random.chance(10) { "\r\n" } else { "\n" };
                text.extend(format!("{n} {}{ending}", random.below(3)).bytes());
            }
            text
        }
    }
}

fn random_file(random: &mut Random) -> (Kind_, Vec<u8>) {
    match random.below(10) {
        0 => (Kind_::Symlink, format!("t{}", random.below(3)).into_bytes()),
        1 => (Kind_::Gitlink, vec![1 + random.below(3) as u8; 20]),
        2 => (Kind_::Executable, random_bytes(random)),
        _ => (Kind_::Regular, random_bytes(random)),
    }
}

/// Insert a file, replacing any file or directory that is in its way.
fn put(files: &mut Files, path: Vec<u8>, file: (Kind_, Vec<u8>)) {
    let below = [path.as_slice(), b"/"].concat();
    files.retain(|other, _| {
        !other.starts_with(&below) && !path.starts_with(&[other.as_slice(), b"/"].concat())
    });
    files.insert(path, file);
}

fn mutate(files: &mut Files, random: &mut Random) {
    for _ in 0..random.below(7) {
        let paths: Vec<_> = files.keys().cloned().collect();
        if paths.is_empty() || random.chance(20) {
            let (path, file) = (random_path(random), random_file(random));
            put(files, path, file);
            continue;
        }
        let path = random.pick(&paths);
        match random.below(8) {
            0 => {
                files.remove(&path);
            }
            1 => {
                files.get_mut(&path).unwrap().0 = match files[&path].0 {
                    Kind_::Regular => Kind_::Executable,
                    Kind_::Executable => Kind_::Regular,
                    other => other,
                };
            }
            2 => {
                files.insert(path, random_file(random));
            }
            3 => {
                // An exact rename, or with a copy left behind an ambiguous one.
                let file = files.remove(&path).unwrap();
                put(files, random_path(random), file.clone());
                if random.chance(40) {
                    put(files, random_path(random), file);
                }
            }
            4 => {
                // Move or copy a whole directory.
                let Some(end) = path.iter().position(|&b| b == b'/') else {
                    continue;
                };
                let prefix = &path[..=end];
                let moved: Vec<_> = files
                    .iter()
                    .filter(|(path, _)| path.starts_with(prefix))
                    .map(|(path, file)| (path[end + 1..].to_vec(), file.clone()))
                    .collect();
                if random.chance(70) {
                    files.retain(|path, _| !path.starts_with(prefix));
                }
                let to = random_path(random);
                for (rest, file) in moved {
                    put(files, [to.as_slice(), b"/", &rest].concat(), file);
                }
            }
            5 => {
                // Replace a file with a directory.
                put(
                    files,
                    [path.as_slice(), b"/", random.pick(&NAMES)].concat(),
                    random_file(random),
                );
            }
            _ => {
                let bytes = random_bytes(random);
                let file = files.get_mut(&path).unwrap();
                if matches!(file.0, Kind_::Regular | Kind_::Executable) {
                    file.1 = bytes;
                }
            }
        }
    }
}

fn mode(kind: Kind_) -> u32 {
    match kind {
        Kind_::Regular => 0o100644,
        Kind_::Executable => 0o100755,
        Kind_::Symlink => 0o120000,
        Kind_::Gitlink => 0o160000,
    }
}

fn store(repo: &Repo, kind: Kind_, bytes: &[u8]) -> ObjectId {
    if kind == Kind_::Gitlink {
        ObjectId::from_bytes_or_panic(bytes)
    } else {
        repo.write_object(Kind::Blob, bytes)
    }
}

/// Write a tree in Git's order, where a directory sorts as if it ended in '/'.
fn write_tree(repo: &Repo, files: &Files) -> ObjectId {
    let mut children: BTreeMap<Vec<u8>, (u32, ObjectId)> = BTreeMap::new();
    let mut directories: BTreeMap<&[u8], Files> = BTreeMap::new();
    for (path, (kind, bytes)) in files {
        match path.iter().position(|&b| b == b'/') {
            Some(end) => {
                let directory = directories.entry(&path[..end]).or_default();
                directory.insert(path[end + 1..].to_vec(), (*kind, bytes.clone()));
            }
            None => {
                children.insert(path.clone(), (mode(*kind), store(repo, *kind, bytes)));
            }
        }
    }
    for (name, files) in directories {
        children.insert([name, b"/"].concat(), (0o40000, write_tree(repo, &files)));
    }
    let mut body = Vec::new();
    for (name, (mode, id)) in children {
        body.extend(format!("{mode:o} ").bytes());
        body.extend_from_slice(name.strip_suffix(b"/").unwrap_or(&name));
        body.push(0);
        body.extend_from_slice(id.as_slice());
    }
    repo.write_object(Kind::Tree, &body)
}

fn write_commit(repo: &Repo, files: &Files, parents: &[ObjectId]) -> CommittedEndpoint {
    let tree = write_tree(repo, files);
    let commit = commit(repo, tree, parents, "random", 1);
    CommittedEndpoint { commit, tree }
}

fn write_staged(repo: &Repo, files: &Files) {
    let entries: Vec<_> = files
        .iter()
        .map(|(path, (kind, bytes))| {
            let id = store(repo, *kind, bytes);
            (mode(*kind), id, path.as_slice(), 0, None)
        })
        .collect();
    fs::write(repo.git.join("index"), index(2, &entries, b"")).unwrap();
}

/// Replace the working copy. All files get the same time, so that only their
/// content can reveal an edit.
fn write_work(repo: &Repo, files: &Files) {
    let root = repo.git.parent().unwrap();
    for item in fs::read_dir(root).unwrap() {
        let item = item.unwrap();
        if item.file_name() == ".git" {
            continue;
        }
        if item.file_type().unwrap().is_dir() {
            fs::remove_dir_all(item.path()).unwrap();
        } else {
            fs::remove_file(item.path()).unwrap();
        }
    }
    let time = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    for (path, (kind, bytes)) in files {
        let path = root.join(OsStr::from_bytes(path));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        match kind {
            Kind_::Symlink => symlink(OsStr::from_bytes(bytes), path).unwrap(),
            Kind_::Gitlink => {
                fs::create_dir(&path).unwrap();
                fs::write(path.join("inside"), b"unread").unwrap();
            }
            _ => {
                fs::write(&path, bytes).unwrap();
                let file = fs::File::open(&path).unwrap();
                file.set_modified(time).unwrap();
                let mode = mode(*kind) & 0o777;
                fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            }
        }
    }
}

fn full(path: Vec<u8>, id: ObjectId, kind: Kind_, bytes: Option<&[u8]>) -> CapturedEntry {
    CapturedEntry::synthetic(&path, id, kind, bytes)
}

fn blob(reader: &RepositoryReader, id: ObjectId, kind: Kind_) -> Option<Vec<u8>> {
    if kind == Kind_::Gitlink {
        return None;
    }
    let object = reader.read_object(id, &AtomicBool::new(false)).unwrap();
    assert_eq!(object.kind(), Kind::Blob);
    Some(object.data().to_vec())
}

fn complete_tree(reader: &RepositoryReader, id: ObjectId) -> Vec<CapturedEntry> {
    fn visit(
        reader: &RepositoryReader,
        id: ObjectId,
        prefix: &[u8],
        entries: &mut Vec<CapturedEntry>,
    ) {
        let object = reader.read_object(id, &AtomicBool::new(false)).unwrap();
        let mut data = object.data();
        while !data.is_empty() {
            let space = data.iter().position(|&b| b == b' ').unwrap();
            let nul = data.iter().position(|&b| b == 0).unwrap();
            let path = [prefix, &data[space + 1..nul]].concat();
            let id = ObjectId::from_bytes_or_panic(&data[nul + 1..nul + 21]);
            let kind = match &data[..space] {
                b"40000" => None,
                b"100644" => Some(Kind_::Regular),
                b"100755" => Some(Kind_::Executable),
                b"120000" => Some(Kind_::Symlink),
                b"160000" => Some(Kind_::Gitlink),
                _ => panic!("unexpected mode"),
            };
            match kind {
                None => visit(reader, id, &[&path[..], b"/"].concat(), entries),
                Some(kind) => {
                    let bytes = blob(reader, id, kind);
                    entries.push(full(path, id, kind, bytes.as_deref()));
                }
            }
            data = &data[nul + 21..];
        }
    }
    let mut entries = Vec::new();
    visit(reader, id, b"", &mut entries);
    entries.sort_by(|a, b| a.path().cmp(b.path()));
    entries
}

fn staged_plan(reader: &RepositoryReader) -> Vec<(Vec<u8>, ObjectId, Kind_)> {
    let cancelled = AtomicBool::new(false);
    let mut budget = ReadBudget::unlimited();
    let bytes = index::read_index(reader, &cancelled, &mut budget).unwrap();
    let mut entries = tree::TreeBudget::new();
    index::plan(bytes.as_deref(), &cancelled, &budget, &mut entries)
        .unwrap()
        .iter()
        .map(|entry| (entry.path.to_vec(), entry.id, entry.kind))
        .collect()
}

fn complete_index(reader: &RepositoryReader) -> Vec<CapturedEntry> {
    staged_plan(reader)
        .into_iter()
        .map(|(path, id, kind)| {
            let bytes = blob(reader, id, kind);
            full(path, id, kind, bytes.as_deref())
        })
        .collect()
}

fn complete_work(repo: &Repo, reader: &RepositoryReader, filemode: bool) -> Vec<CapturedEntry> {
    let root = repo.git.parent().unwrap();
    let rules = root.join(".gitignore").exists();
    let staged: BTreeMap<_, _> = staged_plan(reader)
        .into_iter()
        .map(|(path, id, kind)| (path, (id, kind)))
        .collect();
    let mut entries = Vec::new();
    let mut pending = vec![(root.to_path_buf(), Vec::new(), false)];
    while let Some((directory, prefix, parent_ignored)) = pending.pop() {
        for item in fs::read_dir(directory).unwrap() {
            let item = item.unwrap();
            let name = item.file_name();
            if name == ".git" {
                continue;
            }
            let path = [prefix.as_slice(), name.as_bytes()].concat();
            let file_type = item.file_type().unwrap();
            let matched = name.as_bytes().ends_with(b".ign")
                || (file_type.is_dir() && name.as_bytes() == b"skip");
            let ignored = parent_ignored || (rules && matched);
            let tracked = staged.get(&path).copied();
            if file_type.is_dir() {
                match tracked {
                    Some((id, Kind_::Gitlink)) => {
                        entries.push(full(path, id, Kind_::Gitlink, None));
                    }
                    _ => pending.push((item.path(), [&path[..], b"/"].concat(), ignored)),
                }
                continue;
            }
            if ignored && tracked.is_none() {
                continue;
            }
            let (kind, bytes) = if file_type.is_symlink() {
                let target = fs::read_link(item.path()).unwrap();
                (Kind_::Symlink, target.as_os_str().as_bytes().to_vec())
            } else {
                let executable = item.metadata().unwrap().permissions().mode() & 0o100 != 0;
                let kind = match tracked {
                    Some((_, kind @ (Kind_::Regular | Kind_::Executable))) if !filemode => kind,
                    _ if executable => Kind_::Executable,
                    _ => Kind_::Regular,
                };
                (kind, fs::read(item.path()).unwrap())
            };
            let id = gix_object::compute_hash(HashKind::Sha1, Kind::Blob, &bytes).unwrap();
            entries.push(full(path, id, kind, Some(&bytes)));
        }
    }
    entries.sort_by(|a, b| a.path().cmp(b.path()));
    entries
}

fn identity(entry: Option<&CapturedEntry>) -> Option<(Vec<u8>, ObjectId, Kind_)> {
    entry.map(|entry| (entry.path().to_vec(), entry.id(), entry.kind()))
}

/// An owned, complete rendering of one detail.
fn render(detail: FileDetail<'_>) -> String {
    match detail {
        FileDetail::Text(hunks) => {
            let mut result = String::from("text");
            for hunk in hunks {
                result += &format!("\n@ {:?} {:?}", hunk.old, hunk.new);
                for line in hunk.lines {
                    result += &format!(
                        "\n{:?} {:?} {:?} {:?}",
                        line.kind,
                        line.old_line,
                        line.new_line,
                        line.bytes.to_vec()
                    );
                }
            }
            result
        }
        FileDetail::Symlink { base, target } => format!("symlink {base:?} {target:?}"),
        FileDetail::Gitlink { base, target } => {
            let hex = |id: Option<ObjectId>| id.map(|id| id.to_string());
            format!("gitlink {:?} {:?}", hex(base), hex(target))
        }
        // The remaining Debug forms hold no redacted data.
        other => format!("{other:?}"),
    }
}

type Sides = (Vec<CapturedEntry>, Vec<CapturedEntry>);

/// Whether only a closed lockfile would need the content of this entry.
fn is_lockfile(entry: &CapturedEntry) -> bool {
    matches!(entry.kind(), Kind_::Regular | Kind_::Executable)
        && entry.path().rsplit(|&byte| byte == b'/').next() == Some(b"Cargo.lock")
}

/// The manifests must be equal, and every detail equal or closed. Opening a
/// closed file must then give the same detail as the complete capture. Returns
/// the number of changes and how often each reason closed one.
fn assert_equal(owner: &SnapshotOwner, complete: &Sides, limit: usize) -> Counts {
    let (base, target) = (owner.current().base(), owner.current().target());
    let cancelled = AtomicBool::new(false);
    let actual = DiffManifest::from_entries(1, base, target, &cancelled).unwrap();
    let expected = DiffManifest::from_entries(1, &complete.0, &complete.1, &cancelled).unwrap();
    let summary = |manifest: &DiffManifest<'_>| {
        manifest
            .changes()
            .iter()
            .map(|c| (c.kind(), identity(c.base()), identity(c.target())))
            .collect::<Vec<_>>()
    };
    assert!(summary(&actual) == summary(&expected), "manifests differ");

    // Independently recompute which content fits, in path order.
    let differs = |entry: &CapturedEntry, other: &[CapturedEntry]| {
        !other
            .iter()
            .any(|o| identity(Some(o)) == identity(Some(entry)))
    };
    let mut entries = Vec::new();
    for (rank, side, other) in [(0, &complete.0, &complete.1), (1, &complete.1, &complete.0)] {
        entries.extend(
            side.iter()
                .filter(|entry| differs(entry, other))
                .map(|entry| ((entry.path(), rank), entry)),
        );
    }
    entries.sort_by_key(|(position, _)| *position);
    let mut kept = BTreeSet::new();
    let mut total = 0;
    for (_, entry) in &entries {
        if let CapturedContent::Bytes(bytes) = entry.content() {
            if kept.contains(&entry.id()) || is_lockfile(entry) || bytes.len() > LARGE {
                continue;
            }
            total += bytes.len();
            if total > limit {
                break;
            }
            kept.insert(entry.id());
        }
    }
    let mut held: Vec<_> = (base.iter().map(|e| ((e.path(), 0), e)))
        .chain(target.iter().map(|e| ((e.path(), 1), e)))
        .collect();
    held.sort_by_key(|(position, _)| *position);
    assert_eq!(held.len(), entries.len(), "snapshot entry count");
    for ((at, entry), (expected_at, expected)) in held.iter().zip(&entries) {
        assert!(at == expected_at && identity(Some(entry)) == identity(Some(expected)));
        let content = if expected.kind() == Kind_::Gitlink || kept.contains(&expected.id()) {
            expected.content()
        } else {
            CapturedContent::NotCaptured
        };
        assert!(entry.content() == content, "captured content differs");
        let size = expected.bytes().map(|bytes| bytes.len() as u64);
        assert_eq!(entry.size(), size, "recorded size");
    }

    let mut counts = [expected.changes().len(), 0, 0, 0];
    for (n, change) in actual.changes().iter().enumerate() {
        let full = &expected.changes()[n];
        let sides: Vec<_> = [full.base(), full.target()].into_iter().flatten().collect();
        let needs_content = full.kind() != FileChangeKind::TypeChanged
            && full.content_changed()
            && sides[0].kind() != Kind_::Gitlink;
        let bytes = |entry: &CapturedEntry| entry.bytes().map_or(0, <[u8]>::len);
        let reason = if !needs_content {
            None
        } else if sides.iter().any(|entry| is_lockfile(entry)) {
            Some(ClosedReason::Lockfile)
        } else if sides.iter().any(|entry| bytes(entry) > LARGE) {
            Some(ClosedReason::Large)
        } else if sides.iter().any(|entry| !kept.contains(&entry.id())) {
            Some(ClosedReason::Deferred)
        } else {
            None
        };
        assert_eq!(change.closed(), reason, "reason {n}");
        let complete = expected.detail(n, &cancelled).map(render);
        match reason {
            None => match actual.detail(n, &cancelled).map(render) {
                // An exact rename of a symlink shows its target.
                Err(DiffError::NotCaptured) => assert!(sides[0].kind() == Kind_::Symlink),
                detail => assert_eq!(detail, complete, "detail {n}"),
            },
            Some(reason) => {
                counts[1 + reason as usize] += 1;
                assert!(change.openable());
                let [base, target] = owner.load(change, &cancelled).unwrap();
                let opened = change.with_content(base.as_ref(), target.as_ref());
                let deadline = Instant::now() + Duration::from_secs(5);
                let detail = opened.detail_by(deadline, &cancelled).map(render);
                assert_eq!(detail, complete, "opened {n}");
            }
        }
    }
    counts
}

/// Changes, then lockfiles, large and deferred files.
type Counts = [usize; 4];

struct World {
    repo: Repo,
    commits: [CommittedEndpoint; 2],
    staged: Files,
    work: Files,
    filemode: bool,
}

impl World {
    fn new(random: &mut Random) -> Self {
        let repo = Repo::new();
        let mut first = Files::new();
        for _ in 0..random.below(16) {
            put(&mut first, random_path(random), random_file(random));
        }
        let mut second = first.clone();
        // A name that the filesystem cannot hold stays in the object database.
        first.insert(b"raw\xff".to_vec(), random_file(random));
        mutate(&mut second, random);
        if random.chance(70) {
            put(&mut second, b"raw\xff".to_vec(), random_file(random));
        }
        let base = write_commit(&repo, &first, &[]);
        let tip = write_commit(&repo, &second, &[base.commit]);
        let mut staged = random.pick(&[first, second]);
        mutate(&mut staged, random);
        let filemode = random.chance(60);
        if !filemode {
            let config = b"[core]\nrepositoryformatversion = 0\nbare = false\nfilemode = false\n";
            fs::write(repo.git.join("config"), config).unwrap();
        }
        let mut world = Self {
            repo,
            commits: [base, tip],
            work: staged.clone(),
            staged,
            filemode,
        };
        world.edit(random);
        world
    }

    fn edit(&mut self, random: &mut Random) {
        if random.chance(60) {
            mutate(&mut self.staged, random);
        }
        if random.chance(20) {
            self.work = self.staged.clone();
        }
        mutate(&mut self.work, random);
        self.work.retain(|path, _| !path.contains(&0xff));
        if random.chance(80) {
            let rules = (Kind_::Regular, RULES.to_vec());
            put(&mut self.work, b".gitignore".to_vec(), rules);
        } else {
            self.work.retain(|path, _| !path.starts_with(b".gitignore"));
        }
        write_staged(&self.repo, &self.staged);
        write_work(&self.repo, &self.work);
    }

    fn complete(
        &self,
        reader: &RepositoryReader,
        endpoint: SnapshotEndpoint,
    ) -> Vec<CapturedEntry> {
        match endpoint {
            SnapshotEndpoint::Committed(endpoint) => complete_tree(reader, endpoint.tree),
            SnapshotEndpoint::Index => complete_index(reader),
            SnapshotEndpoint::Work => complete_work(&self.repo, reader, self.filemode),
        }
    }

    fn compare(&self, owner: &SnapshotOwner, limit: usize) -> Counts {
        let comparison = owner.current().comparison();
        let reader = self.repo.open().unwrap();
        let complete = (
            self.complete(&reader, comparison.effective_base),
            self.complete(&reader, comparison.target),
        );
        assert_equal(owner, &complete, limit)
    }

    /// Damage every object that a comparison must not need, then repeat it.
    fn compare_without_unchanged_blobs(&self, base: &[u8], target: &[u8]) {
        let reader = self.repo.open().unwrap();
        let cancelled = AtomicBool::new(false);
        let mode = Some(ComparisonMode::Direct);
        let first =
            SnapshotOwner::new(self.repo.open().unwrap(), base, target, mode, &cancelled).unwrap();
        let comparison = first.current().comparison();
        let complete = (
            self.complete(&reader, comparison.effective_base),
            self.complete(&reader, comparison.target),
        );
        let ids = |entries: &[CapturedEntry]| -> BTreeSet<_> {
            entries.iter().map(CapturedEntry::id).collect()
        };
        let needed: BTreeSet<_> = &ids(first.current().base()) | &ids(first.current().target());
        let unread: Vec<_> = (&ids(&complete.0) | &ids(&complete.1))
            .difference(&needed)
            .map(|id| self.repo.loose_path(*id))
            .filter(|path| path.exists())
            .map(|path| (fs::read(&path).unwrap(), path))
            .collect();
        for (_, path) in &unread {
            fs::write(path, b"damaged").unwrap();
        }
        let owner = SnapshotOwner::new(self.repo.open().unwrap(), base, target, mode, &cancelled)
            .expect("an unchanged object was read");
        for (bytes, path) in unread {
            fs::write(path, bytes).unwrap();
        }
        assert_equal(&owner, &complete, usize::MAX);
    }
}

fn check(seed: u64) -> Counts {
    const FULL: usize = 64 * 1024 * 1024;
    let mut random = Random(seed);
    let mut world = World::new(&mut random);
    let cancelled = AtomicBool::new(false);
    let [first, second] = world.commits.map(|endpoint| endpoint.commit.to_string());
    let (first, second) = (first.as_bytes(), second.as_bytes());
    let endpoints: [&[u8]; 4] = [first, second, b"INDEX", b"WORK"];
    let mut counts = Counts::default();
    let mut add = |more: Counts| {
        for (count, more) in counts.iter_mut().zip(more) {
            *count += more;
        }
    };
    let mut owners = Vec::new();
    for base in endpoints {
        for target in endpoints {
            if base == target {
                continue;
            }
            let mode = Some(ComparisonMode::Direct);
            let open = || world.repo.open().unwrap();
            let owner = SnapshotOwner::new(open(), base, target, mode, &cancelled).unwrap();
            add(world.compare(&owner, FULL));
            if (base, target) == (first, second) {
                let merge = SnapshotOwner::new(open(), base, target, None, &cancelled).unwrap();
                add(world.compare(&merge, FULL));
            }
            owners.push(owner);
        }
    }
    let base = random.below(4);
    let target = (base + 1 + random.below(3)) % 4;
    world.compare_without_unchanged_blobs(endpoints[base], endpoints[target]);

    owners.retain(|owner| {
        let comparison = owner.current().comparison();
        comparison.includes(SnapshotEndpoint::Index) || comparison.includes(SnapshotEndpoint::Work)
    });
    for generation in 1..=3 {
        world.edit(&mut random);
        for owner in &mut owners {
            // Alternate full captures with ones that cannot retain everything.
            let limit = if random.chance(50) {
                FULL
            } else {
                random.below(200)
            };
            let mut entries = tree::TreeBudget::new();
            entries.content_bytes = limit;
            let budget = ReadBudget::comparison();
            assert_eq!(
                owner.refresh_budgeted(generation, &cancelled, budget, entries),
                Ok(generation + 1)
            );
            add(world.compare(owner, limit));
        }
    }
    counts
}

/// Reproduce one failure with `BETWEEN_ORACLE_SEED=<seed>`, or run more seeds
/// with `BETWEEN_ORACLE_SEEDS=<count>`.
#[test]
fn captures_equal_a_complete_capture() {
    let number = |name| {
        std::env::var(name)
            .ok()
            .map(|value| value.parse::<u64>().expect("a number"))
    };
    let seeds = match number("BETWEEN_ORACLE_SEED") {
        Some(seed) => seed..seed + 1,
        None => 0..number("BETWEEN_ORACLE_SEEDS").unwrap_or(24),
    };
    let next = std::sync::atomic::AtomicU64::new(seeds.start);
    let totals = std::sync::Mutex::new(Counts::default());
    let many = seeds.end - seeds.start >= 24;
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed >= seeds.end {
                        break;
                    }
                    let run = std::panic::AssertUnwindSafe(|| check(seed));
                    match std::panic::catch_unwind(run) {
                        Ok(counts) => {
                            let mut totals = totals.lock().unwrap();
                            for (total, count) in totals.iter_mut().zip(counts) {
                                *total += count;
                            }
                        }
                        Err(panic) => {
                            eprintln!("oracle failed: rerun with BETWEEN_ORACLE_SEED={seed}");
                            std::panic::resume_unwind(panic);
                        }
                    }
                }
            });
        }
    });
    let [changes, closed @ ..] = totals.into_inner().unwrap();
    println!("{changes} changes compared, closed for each reason: {closed:?}");
    // The generator must keep exercising every outcome.
    assert!(!many || (changes > 1000 && closed.iter().all(|&count| count > 30)));
}

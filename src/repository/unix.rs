use super::{LayoutError, RepositoryGrants};
use rustix::{
    fd::OwnedFd,
    fs::{self, AtFlags, FileType, Mode, OFlags},
    io::Errno,
};
use std::{
    ffi::OsStr,
    io::Read,
    os::unix::{ffi::OsStrExt, fs::FileExt},
    path::{Component, Path, PathBuf},
};

#[cfg(test)]
pub(super) mod race;

const POINTER_LIMIT: usize = 4096;
/// Apple's `st_flags` bit for an entry whose content is held by a cloud provider.
#[cfg(target_vendor = "apple")]
const SF_DATALESS: u32 = 0x4000_0000;

/// How many names a file may have.
#[derive(Clone, Copy)]
pub(super) enum Links {
    /// The rule for everything whose content cannot be checked against what was
    /// asked for. A second name can lie outside the repository.
    One,
    /// Only for loose objects, packs and pack indices, which a local clone
    /// shares through hard links. Every object used must hash to the requested
    /// ID, so the other names do not matter.
    Shared,
}

impl Links {
    fn allows(self, count: u64) -> bool {
        match self {
            Self::One => count == 1,
            Self::Shared => count >= 1,
        }
    }

    /// Whether two states of one file show no change to it. Making or removing
    /// a clone changes the link count and status change time of a shared file.
    fn unchanged(self, before: &fs::Stat, now: &fs::Stat) -> bool {
        match self {
            Self::One => same_stamp(before, now),
            Self::Shared => same_data_stamp(before, now),
        }
    }
}

/// Directory identity and authority acquired once at layout selection.
pub struct AuthorizedDirectory {
    fd: OwnedFd,
    display_path: PathBuf,
    kind: DirectoryKind,
}

#[derive(Clone, Copy)]
enum DirectoryKind {
    Worktree,
    Metadata,
}

impl DirectoryKind {
    /// Names that need their own authorization, by depth below the directory.
    fn reserved_names(self, depth: usize) -> &'static [&'static str] {
        match self {
            Self::Metadata if depth == 0 => &[".git", "worktrees", "modules"],
            _ => &[".git"],
        }
    }
}

impl AuthorizedDirectory {
    /// Informational only: reads use the retained directory descriptor.
    pub fn display_path(&self) -> &Path {
        &self.display_path
    }

    /// Read a regular file beneath this directory with a caller-provided byte limit.
    /// Future readers must enforce the existing session policy and aggregate budgets.
    /// Descendant mount and hardlink checks cover this read primitive, but do not
    /// establish containment for same-device mounts or nested working copies.
    pub fn read_file(&self, relative: &Path, max_bytes: usize) -> Result<Vec<u8>, LayoutError> {
        self.read_optional_file(relative, max_bytes)?
            .ok_or(LayoutError::Unavailable)
    }

    fn checked_components<'a>(&self, relative: &'a Path) -> Result<Vec<&'a OsStr>, LayoutError> {
        let components = relative_components(relative)?;
        for (depth, component) in components.iter().enumerate() {
            let reserved = self.kind.reserved_names(depth);
            if reserved
                .iter()
                .any(|name| component.eq_ignore_ascii_case(name))
            {
                return Err(LayoutError::InvalidPath);
            }
        }
        Ok(components)
    }

    pub(super) fn read_optional_file(
        &self,
        relative: &Path,
        max_bytes: usize,
    ) -> Result<Option<Vec<u8>>, LayoutError> {
        self.read_components(&self.checked_components(relative)?, max_bytes)
    }

    /// Open a file under the same checks, so its size and first bytes can be
    /// examined before deciding whether to read it.
    pub(super) fn open_optional_file<'a>(
        &self,
        relative: &'a Path,
    ) -> Result<Option<CheckedFile<'a>>, LayoutError> {
        self.open_components(&self.checked_components(relative)?, Links::One)
    }

    /// `open_optional_file` for a loose object or a pack. Nothing else may be
    /// opened this way, as the consumer has to verify every object by its ID.
    pub(super) fn open_shared_object<'a>(
        &self,
        relative: &'a Path,
    ) -> Result<Option<CheckedFile<'a>>, LayoutError> {
        self.open_components(&self.checked_components(relative)?, Links::Shared)
    }

    /// `read_optional_file` for a pack index, under the rule of
    /// `open_shared_object`.
    pub(super) fn read_shared_index(
        &self,
        relative: &Path,
        max_bytes: usize,
    ) -> Result<Option<Vec<u8>>, LayoutError> {
        self.open_shared_object(relative)?
            .map(|file| file.read(max_bytes))
            .transpose()
    }

    pub(super) fn entry_exists(&self, relative: &Path) -> Result<bool, LayoutError> {
        let components = self.checked_components(relative)?;
        let (name, parents) = components.split_last().ok_or(LayoutError::InvalidPath)?;
        let Some(parent) = self.open_directories_optional(parents)? else {
            return Ok(false);
        };
        match fs::statat(&parent, *name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(entry) => {
                self.check_alias(&parent, name, &entry, parents.len())?;
                Ok(true)
            }
            Err(Errno::NOENT) => Ok(false),
            Err(_) => Err(LayoutError::Unavailable),
        }
    }

    /// The filesystem may find a reserved entry by a name that differs in more
    /// than ASCII case. Compare identities rather than guess its rules.
    fn check_alias(
        &self,
        parent: &OwnedFd,
        name: &OsStr,
        entry: &fs::Stat,
        depth: usize,
    ) -> Result<(), LayoutError> {
        if name.is_ascii() {
            return Ok(());
        }
        for reserved in self.kind.reserved_names(depth) {
            match fs::statat(parent, *reserved, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(other) if same_entry(entry, &other) => return Err(LayoutError::InvalidPath),
                Ok(_) | Err(Errno::NOENT) => (),
                Err(_) => return Err(LayoutError::Unavailable),
            }
        }
        Ok(())
    }

    pub(super) fn object_directory(&self) -> Result<Self, LayoutError> {
        self.metadata_child(&[OsStr::new("objects")])
    }

    /// Open a directory of this one, or return `None` if it does not exist.
    pub(super) fn optional_directory(&self, name: &str) -> Result<Option<Self>, LayoutError> {
        let Some(fd) = self.open_directories_optional(&[OsStr::new(name)])? else {
            return Ok(None);
        };
        Ok(Some(Self {
            fd,
            display_path: self.display_path.join(name),
            kind: DirectoryKind::Metadata,
        }))
    }

    pub(super) fn entries(&self) -> Result<fs::Dir, LayoutError> {
        fs::Dir::read_from(&self.fd).map_err(|_| LayoutError::Unavailable)
    }

    pub(super) fn check_regular_entry(
        &self,
        name: &std::ffi::CStr,
        links: Links,
    ) -> Result<u64, LayoutError> {
        if name.to_bytes().is_empty()
            || name.to_bytes().contains(&b'/')
            || matches!(name.to_bytes(), b"." | b"..")
        {
            return Err(LayoutError::InvalidPath);
        }
        let device = fs::fstat(&self.fd)
            .map_err(|_| LayoutError::Unavailable)?
            .st_dev;
        let stat = fs::statat(&self.fd, name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|_| LayoutError::Unavailable)?;
        self.check_alias(&self.fd, OsStr::from_bytes(name.to_bytes()), &stat, 0)?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile
            || !links.allows(stat.st_nlink.into())
            || stat.st_dev != device
        {
            return Err(LayoutError::Unavailable);
        }
        #[cfg(test)]
        race::point(&self.fd, OsStr::from_bytes(name.to_bytes()));
        u64::try_from(stat.st_size).map_err(|_| LayoutError::Unavailable)
    }

    fn open_worktree(path: &Path) -> Result<Self, LayoutError> {
        // The explicitly selected working root may resolve a platform alias.
        let canonical = std::fs::canonicalize(path).map_err(|_| LayoutError::Unavailable)?;
        #[cfg(test)]
        race::point(fs::CWD, path);
        let directory = Self::open_absolute(canonical, DirectoryKind::Worktree)?;
        #[cfg(test)]
        race::point(fs::CWD, path);
        // The path may have changed since it was resolved. It must still name
        // the directory that was opened.
        let named = fs::stat(path).map_err(|_| LayoutError::Unavailable)?;
        if !same_entry(&named, &directory.work_stamp()?) {
            return Err(LayoutError::Unavailable);
        }
        Ok(directory)
    }

    fn open_absolute(path: PathBuf, kind: DirectoryKind) -> Result<Self, LayoutError> {
        // This path is an explicit grant normalized lexically; never canonicalize
        // linked metadata paths, since their ancestors may contain symlinks.
        if !path.is_absolute() {
            return Err(LayoutError::InvalidPath);
        }
        let mut fd = fs::open("/", directory_flags(), Mode::empty())
            .map_err(|_| LayoutError::Unavailable)?;
        for component in path.components() {
            match component {
                Component::RootDir => (),
                Component::Normal(name) => {
                    let entry = fs::statat(&fd, name, AtFlags::SYMLINK_NOFOLLOW)
                        .map_err(|_| LayoutError::Unavailable)?;
                    check_local(&entry)?;
                    #[cfg(test)]
                    race::point(&fd, name);
                    fd = open_dir(&fd, name)?;
                }
                _ => return Err(LayoutError::InvalidPath),
            }
        }
        Ok(Self {
            fd,
            display_path: path,
            kind,
        })
    }

    /// What `CheckedFile::stamp` would give for this entry, without opening it.
    /// Equal stamps mean that the entry still passes the checks made on opening.
    pub(super) fn entry_stamp(&self, relative: &Path) -> Result<Option<fs::Stat>, LayoutError> {
        let components = self.checked_components(relative)?;
        let (name, parents) = components.split_last().ok_or(LayoutError::InvalidPath)?;
        let Some(parent) = self.open_directories_optional(parents)? else {
            return Ok(None);
        };
        match fs::statat(&parent, *name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(entry) => Ok(Some(entry)),
            Err(Errno::NOENT) => Ok(None),
            Err(_) => Err(LayoutError::Unavailable),
        }
    }

    fn metadata_child(&self, components: &[&OsStr]) -> Result<Self, LayoutError> {
        let fd = self.open_directories(components)?;
        let mut path = self.display_path.clone();
        path.extend(components);
        Ok(Self {
            fd,
            display_path: path,
            kind: DirectoryKind::Metadata,
        })
    }

    fn open_directories(&self, components: &[&OsStr]) -> Result<OwnedFd, LayoutError> {
        self.open_directories_optional(components)?
            .ok_or(LayoutError::Unavailable)
    }

    fn open_directories_optional(
        &self,
        components: &[&OsStr],
    ) -> Result<Option<OwnedFd>, LayoutError> {
        let device = fs::fstat(&self.fd)
            .map_err(|_| LayoutError::Unavailable)?
            .st_dev;
        let mut current = fs::openat(&self.fd, ".", directory_flags(), Mode::empty())
            .map_err(|_| LayoutError::Unavailable)?;
        for (depth, name) in components.iter().enumerate() {
            // Inspect without following symlinks before the open. A missing component
            // is optional absence; any incompatible entry is an error.
            let before = match fs::statat(&current, *name, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(stat) => stat,
                Err(Errno::NOENT) => return Ok(None),
                Err(_) => return Err(LayoutError::Unavailable),
            };
            self.check_alias(&current, name, &before, depth)?;
            if FileType::from_raw_mode(before.st_mode) != FileType::Directory
                || before.st_dev != device
            {
                return Err(LayoutError::Unavailable);
            }
            check_local(&before)?;
            #[cfg(test)]
            race::point(&current, name);
            current = open_dir(&current, name)?;
            let after = fs::fstat(&current).map_err(|_| LayoutError::Unavailable)?;
            if before.st_dev != after.st_dev || before.st_ino != after.st_ino {
                return Err(LayoutError::Unavailable);
            }
        }
        Ok(Some(current))
    }

    fn entry_type(&self, name: &str) -> Result<Option<FileType>, LayoutError> {
        match fs::statat(&self.fd, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => {
                #[cfg(test)]
                race::point(&self.fd, name);
                Ok(Some(FileType::from_raw_mode(stat.st_mode)))
            }
            Err(Errno::NOENT) => Ok(None),
            Err(_) => Err(LayoutError::Unavailable),
        }
    }

    fn read_pointer(&self, name: &str) -> Result<Vec<u8>, LayoutError> {
        self.read_components(&[OsStr::new(name)], POINTER_LIMIT)?
            .ok_or(LayoutError::Unavailable)
    }

    fn read_components(
        &self,
        components: &[&OsStr],
        max_bytes: usize,
    ) -> Result<Option<Vec<u8>>, LayoutError> {
        self.open_components(components, Links::One)?
            .map(|file| file.read(max_bytes))
            .transpose()
    }

    fn open_components<'a>(
        &self,
        components: &[&'a OsStr],
        links: Links,
    ) -> Result<Option<CheckedFile<'a>>, LayoutError> {
        let (name, parents) = components.split_last().ok_or(LayoutError::InvalidPath)?;
        let Some(parent) = self.open_directories_optional(parents)? else {
            return Ok(None);
        };
        // Reject nonregular entries before opening; verify the opened descriptor
        // too. NONBLOCK avoids waiting on a FIFO if the entry changes meanwhile.
        let before = match fs::statat(&parent, *name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => stat,
            Err(Errno::NOENT) => return Ok(None),
            Err(_) => return Err(LayoutError::Unavailable),
        };
        self.check_alias(&parent, name, &before, parents.len())?;
        let device = fs::fstat(&parent)
            .map_err(|_| LayoutError::Unavailable)?
            .st_dev;
        if FileType::from_raw_mode(before.st_mode) != FileType::RegularFile
            || !links.allows(before.st_nlink.into())
            || before.st_dev != device
        {
            return Err(LayoutError::Unavailable);
        }
        check_local(&before)?;
        #[cfg(test)]
        race::point(&parent, name);
        let fd = fs::openat(
            &parent,
            *name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| LayoutError::Unavailable)?;
        let after = fs::fstat(&fd).map_err(|_| LayoutError::Unavailable)?;
        if FileType::from_raw_mode(after.st_mode) != FileType::RegularFile
            || !links.allows(after.st_nlink.into())
            || before.st_dev != after.st_dev
            || before.st_ino != after.st_ino
        {
            return Err(LayoutError::Unavailable);
        }
        Ok(Some(CheckedFile {
            parent,
            name,
            stamp: after,
            links,
            file: std::fs::File::from(fd),
        }))
    }
}

/// An opened regular file whose identity was verified. Consumers must finish
/// with `read` or `verify` before trusting anything taken from it, or keep it
/// as an `OpenedFile`.
pub(super) struct CheckedFile<'a> {
    parent: OwnedFd,
    name: &'a OsStr,
    stamp: fs::Stat,
    links: Links,
    file: std::fs::File,
}

impl CheckedFile<'_> {
    pub(super) fn size(&self) -> Result<usize, LayoutError> {
        usize::try_from(self.stamp.st_size).map_err(|_| LayoutError::LimitExceeded)
    }

    /// The state in which the file was opened.
    pub(super) fn stamp(&self) -> fs::Stat {
        self.stamp
    }

    /// Keep the file open for reads at chosen offsets.
    pub(super) fn keep_open(self) -> Result<OpenedFile, LayoutError> {
        Ok(OpenedFile {
            size: u64::try_from(self.stamp.st_size).map_err(|_| LayoutError::Unavailable)?,
            file: self.file,
            #[cfg(test)]
            place: (self.parent, self.name.to_owned()),
        })
    }

    /// Up to `limit` leading bytes. A later `read` still starts at the beginning.
    pub(super) fn prefix(&self, limit: usize) -> Result<Vec<u8>, LayoutError> {
        let mut result = vec![0; self.size()?.min(limit)];
        #[cfg(test)]
        race::point(&self.parent, self.name);
        self.file
            .read_exact_at(&mut result, 0)
            .map_err(|_| LayoutError::Unavailable)?;
        Ok(result)
    }

    /// The file and its name are unchanged since it was opened.
    pub(super) fn verify(&self) -> Result<(), LayoutError> {
        let current = fs::fstat(&self.file).map_err(|_| LayoutError::Unavailable)?;
        let named = fs::statat(&self.parent, self.name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|_| LayoutError::Unavailable)?;
        if !self.links.unchanged(&self.stamp, &current)
            || !self.links.unchanged(&self.stamp, &named)
        {
            return Err(LayoutError::Unavailable);
        }
        Ok(())
    }

    pub(super) fn read(mut self, max_bytes: usize) -> Result<Vec<u8>, LayoutError> {
        let size = self.size()?;
        if size > max_bytes {
            return Err(LayoutError::LimitExceeded);
        }
        let ceiling = u64::try_from(max_bytes)
            .ok()
            .and_then(|limit| limit.checked_add(1))
            .ok_or(LayoutError::LimitExceeded)?;
        // Allocate the checked size once. Growing by doubling could hold twice the limit.
        let mut result = Vec::new();
        result
            .try_reserve_exact(size)
            .map_err(|_| LayoutError::LimitExceeded)?;
        #[cfg(test)]
        race::point(&self.parent, self.name);
        (&mut self.file)
            .take(ceiling)
            .read_to_end(&mut result)
            .map_err(|_| LayoutError::Unavailable)?;
        if result.len() > max_bytes {
            return Err(LayoutError::LimitExceeded);
        }
        if result.len() != size {
            return Err(LayoutError::Unavailable);
        }
        self.verify()?;
        Ok(result)
    }
}

/// A checked file that stays readable when its name is removed or replaced.
/// Later changes to its content are not detected here, so the consumer must
/// establish every byte it uses from the content itself.
pub(super) struct OpenedFile {
    file: std::fs::File,
    size: u64,
    #[cfg(test)]
    place: (OwnedFd, std::ffi::OsString),
}

impl OpenedFile {
    /// The size when the file was opened.
    pub(super) fn size(&self) -> u64 {
        self.size
    }

    /// Append exactly `length` bytes found at `offset`.
    pub(super) fn read_at(
        &self,
        offset: u64,
        length: usize,
        output: &mut Vec<u8>,
    ) -> Result<(), LayoutError> {
        let start = output.len();
        output
            .try_reserve_exact(length)
            .map_err(|_| LayoutError::LimitExceeded)?;
        output.resize(start + length, 0);
        #[cfg(test)]
        race::point(&self.place.0, &self.place.1);
        self.file
            .read_exact_at(&mut output[start..], offset)
            .map_err(|_| LayoutError::Unavailable)
    }
}

/// Whether both were taken from the same file or directory, whatever its state.
fn same_entry(a: &fs::Stat, b: &fs::Stat) -> bool {
    a.st_dev == b.st_dev && a.st_ino == b.st_ino
}

/// `same_stamp` for an entry that may be absent.
pub(super) fn same_entry_state(a: Option<&fs::Stat>, b: Option<&fs::Stat>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same_stamp(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// Compare identity and changes relevant to a captured file or directory, excluding access time.
pub(super) fn same_stamp(a: &fs::Stat, b: &fs::Stat) -> bool {
    same_data_stamp(a, b)
        && a.st_nlink == b.st_nlink
        && a.st_ctime == b.st_ctime
        && a.st_ctime_nsec == b.st_ctime_nsec
}

/// `same_stamp` without the fields that another name for the file changes.
fn same_data_stamp(a: &fs::Stat, b: &fs::Stat) -> bool {
    a.st_dev == b.st_dev
        && a.st_ino == b.st_ino
        && a.st_mode == b.st_mode
        && a.st_size == b.st_size
        && a.st_mtime == b.st_mtime
        && a.st_mtime_nsec == b.st_mtime_nsec
}

impl AuthorizedDirectory {
    pub(super) fn work_stamp(&self) -> Result<fs::Stat, LayoutError> {
        fs::fstat(&self.fd).map_err(|_| LayoutError::Unavailable)
    }

    pub(super) fn work_nested_marker(&self) -> Result<bool, LayoutError> {
        let present = |name| match fs::statat(&self.fd, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(_) => Ok(true),
            Err(Errno::NOENT) => Ok(false),
            Err(_) => Err(LayoutError::Unavailable),
        };
        Ok(present(".git")? || (present("HEAD")? && present("objects")?))
    }

    pub(super) fn work_stat(&self, name: &OsStr) -> Result<fs::Stat, LayoutError> {
        let raw = name.as_bytes();
        if raw.is_empty()
            || matches!(raw, b"." | b"..")
            || raw.contains(&b'/')
            || raw.contains(&0)
            || raw.eq_ignore_ascii_case(b".git")
        {
            return Err(LayoutError::InvalidPath);
        }
        let stat = fs::statat(&self.fd, name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|_| LayoutError::Unavailable)?;
        self.check_alias(&self.fd, name, &stat, 0)?;
        if stat.st_dev != self.work_stamp()?.st_dev {
            return Err(LayoutError::Unavailable);
        }
        #[cfg(test)]
        race::point(&self.fd, name);
        Ok(stat)
    }

    pub(super) fn work_verify(&self, name: &OsStr, expected: &fs::Stat) -> Result<(), LayoutError> {
        if !same_stamp(expected, &self.work_stat(name)?) {
            return Err(LayoutError::Unavailable);
        }
        Ok(())
    }

    pub(super) fn work_child(
        &self,
        name: &OsStr,
        expected: &fs::Stat,
    ) -> Result<Self, LayoutError> {
        self.work_verify(name, expected)?;
        if FileType::from_raw_mode(expected.st_mode) != FileType::Directory {
            return Err(LayoutError::Unavailable);
        }
        check_local(expected)?;
        let fd = open_dir(&self.fd, name)?;
        let actual = fs::fstat(&fd).map_err(|_| LayoutError::Unavailable)?;
        if !same_stamp(expected, &actual) {
            return Err(LayoutError::Unavailable);
        }
        Ok(Self {
            fd,
            display_path: self.display_path.join(name),
            kind: self.kind,
        })
    }

    fn open_work_file(
        &self,
        name: &OsStr,
        expected: &fs::Stat,
    ) -> Result<std::fs::File, LayoutError> {
        if expected.st_nlink != 1 {
            return Err(LayoutError::Unavailable);
        }
        check_local(expected)?;
        let fd = fs::openat(
            &self.fd,
            name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| LayoutError::Unavailable)?;
        let opened = fs::fstat(&fd).map_err(|_| LayoutError::Unavailable)?;
        if !same_stamp(expected, &opened) {
            return Err(LayoutError::Unavailable);
        }
        #[cfg(test)]
        race::point(&self.fd, name);
        Ok(std::fs::File::from(fd))
    }

    /// Pass a regular file to `consume` in chunks, under the checks of `work_file`.
    /// The chunks are trustworthy only once this returns successfully.
    pub(super) fn work_chunks<E: From<LayoutError>>(
        &self,
        name: &OsStr,
        expected: &fs::Stat,
        mut consume: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        self.work_verify(name, expected)?;
        if FileType::from_raw_mode(expected.st_mode) != FileType::RegularFile {
            return Err(LayoutError::Unavailable.into());
        }
        let mut file = self.open_work_file(name, expected)?;
        let mut remaining =
            u64::try_from(expected.st_size).map_err(|_| LayoutError::LimitExceeded)?;
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let read = match file.read(&mut buffer) {
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(LayoutError::Unavailable.into()),
            };
            if read == 0 {
                break;
            }
            remaining = remaining
                .checked_sub(read as u64)
                .ok_or(LayoutError::Unavailable)?;
            consume(&buffer[..read])?;
        }
        let after = fs::fstat(&file).map_err(|_| LayoutError::Unavailable)?;
        if remaining != 0 || !same_stamp(expected, &after) {
            return Err(LayoutError::Unavailable.into());
        }
        self.work_verify(name, expected)?;
        Ok(())
    }

    pub(super) fn work_file(
        &self,
        name: &OsStr,
        expected: &fs::Stat,
        limit: usize,
    ) -> Result<Vec<u8>, LayoutError> {
        self.work_verify(name, expected)?;
        let kind = FileType::from_raw_mode(expected.st_mode);
        let bytes = match kind {
            FileType::RegularFile => {
                let size =
                    usize::try_from(expected.st_size).map_err(|_| LayoutError::LimitExceeded)?;
                if size > limit {
                    return Err(LayoutError::LimitExceeded);
                }
                let mut file = self.open_work_file(name, expected)?;
                let mut data = Vec::new();
                (&mut file)
                    .take((limit + 1) as u64)
                    .read_to_end(&mut data)
                    .map_err(|_| LayoutError::Unavailable)?;
                if data.len() > limit {
                    return Err(LayoutError::LimitExceeded);
                }
                if data.len() != size
                    || !same_stamp(
                        expected,
                        &fs::fstat(&file).map_err(|_| LayoutError::Unavailable)?,
                    )
                {
                    return Err(LayoutError::Unavailable);
                }
                data
            }
            FileType::Symlink => {
                check_local(expected)?;
                let mut data = vec![0; limit + 1];
                let size = fs::readlinkat_raw(&self.fd, name, data.as_mut_slice())
                    .map_err(|_| LayoutError::Unavailable)?;
                if size > limit {
                    return Err(LayoutError::LimitExceeded);
                }
                data.truncate(size);
                data
            }
            _ => return Err(LayoutError::Unavailable),
        };
        self.work_verify(name, expected)?;
        Ok(bytes)
    }
}

/// Read the user's own ignore file, or the Git configuration that names it.
/// Return `None` if it does not exist.
///
/// This is the only read that follows links and accepts several names for one
/// file. The path comes from the launch code and never from a repository, and
/// many people link their configuration from another folder. Nothing else may
/// use this function: everything in a repository is read without following.
pub(super) fn read_personal_file(
    path: &Path,
    max_bytes: usize,
) -> Result<Option<Vec<u8>>, LayoutError> {
    if !path.is_absolute() {
        return Err(LayoutError::InvalidPath);
    }
    let before = match fs::stat(path) {
        Ok(stat) => stat,
        // What Git also takes for a missing file.
        Err(Errno::NOENT | Errno::NOTDIR) => return Ok(None),
        Err(_) => return Err(LayoutError::Unavailable),
    };
    if FileType::from_raw_mode(before.st_mode) != FileType::RegularFile {
        return Err(LayoutError::Unavailable);
    }
    check_local(&before)?;
    #[cfg(test)]
    race::point(fs::CWD, path);
    // NONBLOCK avoids waiting on a FIFO if the file changes meanwhile. An equal
    // stamp then shows that a regular file was opened.
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let fd = fs::open(path, flags, Mode::empty()).map_err(|_| LayoutError::Unavailable)?;
    let mut file = std::fs::File::from(fd);
    let unchanged = |now: rustix::io::Result<fs::Stat>| match now {
        Ok(now) if same_stamp(&before, &now) => Ok(()),
        _ => Err(LayoutError::Unavailable),
    };
    unchanged(fs::fstat(&file))?;
    #[cfg(test)]
    race::point(fs::CWD, path);
    let mut data = Vec::new();
    (&mut file)
        .take(max_bytes as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| LayoutError::Unavailable)?;
    if data.len() > max_bytes {
        return Err(LayoutError::LimitExceeded);
    }
    unchanged(fs::fstat(&file))?;
    unchanged(fs::stat(path))?;
    Ok(Some(data))
}

/// Opening an online-only entry makes the system download its content.
pub(super) fn check_local(entry: &fs::Stat) -> Result<(), LayoutError> {
    #[cfg(test)]
    let entry = &race::seen(entry);
    if is_online_only(entry) {
        return Err(LayoutError::OnlineOnly);
    }
    Ok(())
}

#[cfg(target_vendor = "apple")]
fn is_online_only(entry: &fs::Stat) -> bool {
    entry.st_flags & SF_DATALESS != 0
}

#[cfg(not(target_vendor = "apple"))]
fn is_online_only(_: &fs::Stat) -> bool {
    false
}

fn directory_flags() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

fn open_dir(parent: &OwnedFd, name: &OsStr) -> Result<OwnedFd, LayoutError> {
    fs::openat(parent, name, directory_flags(), Mode::empty()).map_err(|_| LayoutError::Unavailable)
}

fn relative_components(path: &Path) -> Result<Vec<&OsStr>, LayoutError> {
    let components: Vec<_> = path
        .components()
        .map(|component| match component {
            Component::Normal(name) => Ok(name),
            _ => Err(LayoutError::InvalidPath),
        })
        .collect::<Result<_, _>>()?;
    if components.is_empty() {
        return Err(LayoutError::InvalidPath);
    }
    Ok(components)
}

fn absolute_lexical(path: &Path, base: &Path) -> Result<PathBuf, LayoutError> {
    let joined = base.join(path);
    let mut result = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::RootDir | Component::Normal(_) => result.push(component.as_os_str()),
            Component::CurDir => (),
            Component::ParentDir if result.pop() => (),
            _ => return Err(LayoutError::InvalidPath),
        }
    }
    if !result.is_absolute() {
        return Err(LayoutError::InvalidPath);
    }
    Ok(result)
}

fn pointer_path(bytes: &[u8], prefix: &[u8], base: &Path) -> Result<PathBuf, LayoutError> {
    let bytes = bytes
        .strip_prefix(prefix)
        .ok_or(LayoutError::InvalidPointer)?;
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    let bytes = bytes.strip_suffix(b"\r").unwrap_or(bytes);
    if bytes.is_empty() || bytes.iter().any(|byte| matches!(byte, b'\n' | b'\r' | 0)) {
        return Err(LayoutError::InvalidPointer);
    }
    absolute_lexical(Path::new(OsStr::from_bytes(bytes)), base)
        .map_err(|_| LayoutError::InvalidPointer)
}

/// An authorized working directory and its distinct Git metadata roots.
pub struct RepositoryLayout {
    worktree: AuthorizedDirectory,
    git_dir: AuthorizedDirectory,
    common_dir: Option<AuthorizedDirectory>,
}

impl RepositoryLayout {
    pub fn authorize(grants: RepositoryGrants<'_>) -> Result<Self, LayoutError> {
        let worktree = AuthorizedDirectory::open_worktree(grants.worktree)?;
        match worktree.entry_type(".git")? {
            Some(FileType::Directory) => {
                if grants.git_dir.is_some() || grants.common_dir.is_some() {
                    return Err(LayoutError::GrantMismatch);
                }
                let git_dir = worktree.metadata_child(&[OsStr::new(".git")])?;
                if git_dir.entry_type("commondir")?.is_some() {
                    return Err(LayoutError::UnsupportedLayout);
                }
                Ok(Self {
                    worktree,
                    git_dir,
                    common_dir: None,
                })
            }
            Some(FileType::RegularFile) => Self::authorize_linked(worktree, grants),
            _ => Err(LayoutError::UnsupportedLayout),
        }
    }

    fn authorize_linked(
        worktree: AuthorizedDirectory,
        grants: RepositoryGrants<'_>,
    ) -> Result<Self, LayoutError> {
        let cwd = std::env::current_dir().map_err(|_| LayoutError::Unavailable)?;
        let pointed_git = pointer_path(
            &worktree.read_pointer(".git")?,
            b"gitdir: ",
            worktree.display_path(),
        )?;
        let grant = grants
            .git_dir
            .ok_or_else(|| LayoutError::MissingGitGrant(pointed_git.clone()))?;
        let grant = absolute_lexical(grant, &cwd)?;
        if grant != pointed_git {
            return Err(LayoutError::GrantMismatch);
        }
        let git_dir = AuthorizedDirectory::open_absolute(grant, DirectoryKind::Metadata)?;
        if git_dir.entry_type("commondir")? != Some(FileType::RegularFile) {
            return Err(LayoutError::UnsupportedLayout);
        }
        let pointed_common = pointer_path(&git_dir.read_pointer("commondir")?, b"", &pointed_git)?;
        let grant = grants
            .common_dir
            .ok_or_else(|| LayoutError::MissingCommonGrant(pointed_common.clone()))?;
        let grant = absolute_lexical(grant, &cwd)?;
        if grant != pointed_common {
            return Err(LayoutError::GrantMismatch);
        }

        let id = pointed_git
            .file_name()
            .ok_or(LayoutError::UnsupportedLayout)?;
        if pointed_common.join("worktrees").join(id) != pointed_git {
            return Err(LayoutError::UnsupportedLayout);
        }
        let backlink = pointer_path(&git_dir.read_pointer("gitdir")?, b"", &pointed_git)?;
        if backlink != worktree.display_path().join(".git") {
            return Err(LayoutError::GrantMismatch);
        }

        let common_dir = AuthorizedDirectory::open_absolute(grant, DirectoryKind::Metadata)?;
        let linked = common_dir.metadata_child(&[OsStr::new("worktrees"), id])?;
        let expected = fs::fstat(&linked.fd).map_err(|_| LayoutError::Unavailable)?;
        let actual = fs::fstat(&git_dir.fd).map_err(|_| LayoutError::Unavailable)?;
        if expected.st_dev != actual.st_dev || expected.st_ino != actual.st_ino {
            return Err(LayoutError::GrantMismatch);
        }
        Ok(Self {
            worktree,
            git_dir,
            common_dir: Some(common_dir),
        })
    }

    pub fn worktree(&self) -> &AuthorizedDirectory {
        &self.worktree
    }
    pub fn git_dir(&self) -> &AuthorizedDirectory {
        &self.git_dir
    }
    pub fn common_dir(&self) -> &AuthorizedDirectory {
        self.common_dir.as_ref().unwrap_or(&self.git_dir)
    }
    pub fn is_linked(&self) -> bool {
        self.common_dir.is_some()
    }
}

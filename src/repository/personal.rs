//! Find the ignore file of the person who starts Between, as Git finds it
//! (ADR 0040). Only the launch code uses this, and only for `WORK`.
//!
//! The configuration of a person can hold credentials. So nothing but the value of
//! `core.excludesFile` and the presence of includes leaves this module, and no
//! error has a part of a configuration.
use super::reader::unusual_spacing;
use super::unix::read_personal_file;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

/// The same limit as for the ignore file.
const CONFIG_LIMIT: usize = 64 * 1024;

/// The variables that decide where Git looks. A repository cannot set them.
#[derive(Default)]
pub(crate) struct UserEnvironment {
    pub(crate) home: Option<OsString>,
    pub(crate) config_home: Option<OsString>,
    /// Whether a variable gives Git another configuration, which is not read.
    pub(crate) overridden: bool,
}

impl UserEnvironment {
    pub(crate) fn of_this_process() -> Self {
        let overrides = [
            "GIT_CONFIG_GLOBAL",
            "GIT_CONFIG_COUNT",
            "GIT_CONFIG_PARAMETERS",
        ];
        Self {
            home: std::env::var_os("HOME"),
            config_home: std::env::var_os("XDG_CONFIG_HOME"),
            overridden: overrides
                .iter()
                .any(|name| std::env::var_os(name).is_some()),
        }
    }
}

/// The result of the search. The file does not have to exist.
#[cfg_attr(test, derive(Debug, PartialEq))]
pub(crate) struct PersonalIgnore {
    pub(crate) file: Option<PathBuf>,
    /// Whether Git may use another file, because of an include or a variable.
    pub(crate) uncertain: bool,
}

/// Why it is unknown which file Git uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PersonalIgnoreError {
    RelativeHome,
    Configuration,
    Value,
}

impl fmt::Display for PersonalIgnoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::RelativeHome => {
                "cannot find core.excludesFile of Git; HOME and XDG_CONFIG_HOME must be absolute \
                 paths"
            }
            Self::Configuration => {
                "cannot find core.excludesFile of Git; your .gitconfig and git/config must be \
                 readable files of at most 64 KiB that Git accepts"
            }
            Self::Value => {
                "cannot use core.excludesFile of your Git configuration; it must be an absolute \
                 path, start with ~/ or be empty"
            }
        })
    }
}

pub(crate) fn find(environment: &UserEnvironment) -> Result<PersonalIgnore, PersonalIgnoreError> {
    // Git would read a relative one from the current folder, which can be the
    // repository.
    let absolute = |folder: &OsString| {
        let folder = PathBuf::from(folder);
        let absolute = folder.is_absolute().then_some(folder);
        absolute.ok_or(PersonalIgnoreError::RelativeHome)
    };
    let home = environment.home.as_ref().map(absolute).transpose()?;
    let config_home = match &environment.config_home {
        Some(folder) if !folder.is_empty() => Some(absolute(folder)?),
        _ => home.as_ref().map(|home| home.join(".config")),
    };

    let mut found = Settings {
        ignore_file: None,
        includes: false,
    };
    // In the order of Git. A later value replaces an earlier one.
    let files = [
        config_home.as_ref().map(|folder| folder.join("git/config")),
        home.as_ref().map(|home| home.join(".gitconfig")),
    ];
    for file in files.iter().flatten() {
        let bytes = read_personal_file(file, CONFIG_LIMIT)
            .map_err(|_| PersonalIgnoreError::Configuration)?;
        if let Some(bytes) = bytes {
            found.read(&bytes)?;
        }
    }
    let file = match found.ignore_file {
        None => config_home.map(|folder| folder.join("git/ignore")),
        Some(value) => resolve(&value, home.as_deref())?,
    };
    Ok(PersonalIgnore {
        file,
        uncertain: environment.overridden || found.includes,
    })
}

struct Settings {
    ignore_file: Option<Vec<u8>>,
    includes: bool,
}

impl Settings {
    fn read(&mut self, bytes: &[u8]) -> Result<(), PersonalIgnoreError> {
        const MALFORMED: PersonalIgnoreError = PersonalIgnoreError::Configuration;
        if bytes.contains(&0) || unusual_spacing(bytes) {
            return Err(MALFORMED);
        }
        let config = gix_config::File::from_bytes_no_includes(
            bytes,
            gix_config::file::Metadata::api(),
            Default::default(),
        )
        .map_err(|_| MALFORMED)?;
        for section in config.sections() {
            let header = section.header();
            let named = |name: &[u8]| header.name().eq_ignore_ascii_case(name);
            self.includes |= named(b"include") || named(b"includeif");
            if !named(b"core") || header.subsection_name().is_some() {
                continue;
            }
            match section.body().value_implicit("excludesfile") {
                None => {}
                Some(Some(value)) => self.ignore_file = Some(value.into()),
                // Without `=`, which Git refuses for this setting.
                Some(None) => return Err(MALFORMED),
            }
        }
        Ok(())
    }
}

/// The path that Git makes of a value, or `None` for no file. Git would take a
/// relative path from the current folder, which can be the repository.
fn resolve(value: &[u8], home: Option<&Path>) -> Result<Option<PathBuf>, PersonalIgnoreError> {
    match value {
        [] => Ok(None),
        [b'/', ..] => Ok(Some(OsStr::from_bytes(value).into())),
        [b'~', rest @ ..] if rest.starts_with(b"/") => {
            // Not `join`, for which a second slash would start another path.
            let mut path = home
                .ok_or(PersonalIgnoreError::Value)?
                .as_os_str()
                .to_owned()
                .into_vec();
            path.extend_from_slice(rest);
            Ok(Some(OsString::from_vec(path).into()))
        }
        _ => Err(PersonalIgnoreError::Value),
    }
}

#[cfg(test)]
mod tests;

//! Find every object whose ID starts with given digits.
use super::*;
use crate::repository::unix::same_entry_state;
use gix_hash::Prefix;
use std::collections::BTreeSet;

/// Different objects examined for one short ID. A repository with millions of
/// objects has fewer that share four digits.
const MATCH_LIMIT: usize = 64;

/// The objects found so far. One that is stored several times counts once.
pub(super) struct Matches {
    pub(super) prefix: Prefix,
    ids: BTreeSet<ObjectId>,
}

impl Matches {
    /// More matches than the limit are ambiguous too. They are never cut to the
    /// first ones, because the rest could hold another commit.
    pub(super) fn add(&mut self, id: ObjectId) -> Result<(), ReaderError> {
        self.ids.insert(id);
        if self.ids.len() > MATCH_LIMIT {
            return Err(ReaderError::AmbiguousCommitId);
        }
        Ok(())
    }
}

impl RepositoryReader {
    /// Every match, or an error. Anything that could hide one is an error,
    /// because a single match is taken as the answer.
    pub(super) fn objects_with_prefix(
        &self,
        digits: &str,
        cancelled: &AtomicBool,
        budget: &mut ReadBudget,
    ) -> Result<BTreeSet<ObjectId>, ReaderError> {
        let mut found = Matches {
            prefix: Prefix::from_hex(digits).map_err(|_| ReaderError::InvalidRevision)?,
            ids: BTreeSet::new(),
        };
        // The first two digits name the only folder that can hold loose matches.
        let first = &found.prefix.as_oid().to_string()[..2];
        let folders = [first, "pack"];
        let [loose, packs] = folders.map(|name| self.objects.optional_directory(name));
        let opened = [loose?, packs?];
        let mut states = Vec::new();
        for folder in &opened {
            states.push(folder.as_ref().map(|open| open.work_stamp()).transpose()?);
        }
        let [loose, packs] = &opened;
        if let Some(loose) = loose {
            list_loose(loose, first, &mut found, cancelled, budget)?;
        }
        if let Some(packs) = packs {
            pack::find_prefix(packs, &mut found, cancelled, budget)?;
        }
        // Git may move objects between both folders meanwhile, and a listing can
        // miss an entry of a folder that changes. Then an object could be in
        // neither of them.
        for (name, before) in folders.iter().zip(&states) {
            let now = self.objects.entry_stamp(Path::new(name))?;
            if !same_entry_state(before.as_ref(), now.as_ref()) {
                return Err(LayoutError::Unavailable.into());
            }
        }
        Ok(found.ids)
    }
}

/// Entry names are untrusted. Those that are not object names are ignored, as
/// in Git. A match is opened and verified later, when it is read by its ID.
fn list_loose(
    folder: &AuthorizedDirectory,
    first: &str,
    found: &mut Matches,
    cancelled: &AtomicBool,
    budget: &ReadBudget,
) -> Result<(), ReaderError> {
    for (number, entry) in folder.entries()?.enumerate() {
        budget.check(cancelled)?;
        if number >= pack::DIRECTORY_LIMIT {
            return Err(ReaderError::LimitExceeded);
        }
        let entry = entry.map_err(|_| LayoutError::Unavailable)?;
        let name = [first.as_bytes(), entry.file_name().to_bytes()].concat();
        // This accepts either case, as Git does.
        let Ok(id) = ObjectId::from_hex(&name) else {
            continue;
        };
        if found.prefix.cmp_oid(&id).is_eq() {
            found.add(id)?;
        }
    }
    Ok(())
}

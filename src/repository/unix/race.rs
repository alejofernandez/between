//! Test-only access to the moment between a filesystem check and the use that
//! relies on it. State is per thread, so tests can run in parallel.
use rustix::{
    fd::{AsFd, BorrowedFd},
    fs::Stat,
};
use std::{
    cell::{Cell, RefCell},
    ffi::OsStr,
};

/// Receives the directory that was checked and the entry's name in it.
type Hook = Box<dyn FnMut(BorrowedFd<'_>, &OsStr)>;

thread_local! {
    static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
    static ONLINE_ONLY: Cell<Option<u64>> = const { Cell::new(None) };
}

pub(super) fn point(directory: impl AsFd, name: impl AsRef<OsStr>) {
    // The hook is absent while it runs, so it cannot call itself.
    if let Some(mut act) = HOOK.take() {
        act(directory.as_fd(), name.as_ref());
        HOOK.set(Some(act));
    }
}

/// Call `act` at every race point that `run` reaches on this thread.
pub(in crate::repository) fn with_race_points<T>(
    act: impl FnMut(BorrowedFd<'_>, &OsStr) + 'static,
    run: impl FnOnce() -> T,
) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            HOOK.set(None);
        }
    }
    assert!(HOOK.take().is_none());
    HOOK.set(Some(Box::new(act)));
    let _reset = Reset;
    run()
}

/// Present the entry with this inode as online-only while `run` executes. The
/// system does not let a program set the flag.
#[cfg(target_vendor = "apple")]
pub(in crate::repository) fn with_online_only<T>(inode: u64, run: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            ONLINE_ONLY.set(None);
        }
    }
    ONLINE_ONLY.set(Some(inode));
    let _reset = Reset;
    run()
}

/// The metadata that a check should see for this entry.
pub(super) fn seen(entry: &Stat) -> Stat {
    #[cfg_attr(not(target_vendor = "apple"), allow(unused_mut))]
    let mut entry = *entry;
    #[cfg(target_vendor = "apple")]
    if ONLINE_ONLY.get() == Some(entry.st_ino) {
        entry.st_flags |= super::SF_DATALESS;
    }
    entry
}

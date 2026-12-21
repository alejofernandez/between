# Git library spike reproduction

This research used only disposable synthetic repositories. It is not the application adapter. Do not point the probes at an existing repository. The tests deliberately observe how the libraries handle harmless configuration includes and alternate object stores within the synthetic fixture.

## Reproduce

Create a fresh temporary directory. Save each code block below under its named path, creating `src/bin` first. Copy [Cargo.lock](Cargo.lock) into the same directory. With Rust 1.85, Python 3 and Git installed, run the commands below from that directory. The pinned dependency installation is a separate development action. The fixture creation and library probes operate locally.

```sh
cargo fetch --locked
python3 fixture.py
python3 cli_probe.py
cargo build --release --locked --offline --features libgit,gitoxide-status
python3 run.py
```

The fixture is created once in that directory. For another clean run, use a fresh directory. The Git path in the scripts is `/usr/bin/git` as used on the measured macOS system. The library probes run with an explicit minimal environment and a 20-second timeout. File content and symlink targets in the synthetic fixture are compared before and after each library probe. This does not observe every filesystem call or prove race-resistant containment. The data and commands are synthetic; no existing repository or external service is contacted by the probes.

Use the following command separately for each of `libgit`, `gitoxide` and `gitoxide-status` to inspect the unique resolved package identities for the measured target (including the probe package):

```sh
cargo tree --locked --offline --features gitoxide-status --target aarch64-apple-darwin --edges normal,build --prefix none --format '{p}' | sed -E 's/ \(\*\)$//' | sort -u | wc -l
```

## Exact probe inputs

### `Cargo.toml`

```toml
[package]
name = "between-git-spike"
version = "0.1.0"
edition = "2024"
rust-version = "1.85"
[features]
libgit = ["dep:git2"]
gitoxide = ["dep:gix"]
gitoxide-status = ["gitoxide", "gix/status"]
[dependencies]
git2 = { version = "=0.20.4", optional = true, default-features = false, features = ["vendored-libgit2"] }
gix = { version = "=0.87.1", optional = true, default-features = false, features = ["revision", "sha1"] }
[[bin]]
name = "git2-probe"
path = "src/bin/git2.rs"
required-features = ["libgit"]
[[bin]]
name = "gix-probe"
path = "src/bin/gix.rs"
required-features = ["gitoxide-status"]
```

### `fixture.py`

```python
from pathlib import Path
import os, subprocess
root = Path.cwd() / 'fixture'
root.mkdir()
repo = root / 'repo'
repo.mkdir()
env = {k:v for k,v in os.environ.items() if not k.startswith('GIT_')}
env.update(GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL='/dev/null', GIT_OPTIONAL_LOCKS='0', GIT_TERMINAL_PROMPT='0', LC_ALL='C')
def git(*args, at=repo):
    return subprocess.check_output(['/usr/bin/git', '-C', str(at), '-c', 'core.hooksPath=/dev/null', '-c', 'core.autocrlf=false', '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', *args], env=env, stderr=subprocess.PIPE).decode().strip()
def put(name, data):
    (repo/name).write_bytes(data)
git('init','-b','main','--object-format=sha1')
put('tracked.txt',b'base\n'); put('.gitignore',b'ignored.txt\n'); git('add','.'); git('commit','-m','base'); base = git('rev-parse','HEAD')
put('main-only.txt',b'main\n'); git('add','.'); git('commit','-m','main diverges')
git('switch','-c','topic',base)
put('tracked.txt',b'topic\n'); put('binary.dat',b'\x00\x01\xff'); put('odd\tname.txt',b'odd\n'); os.symlink('missing-target', repo/'link')
git('add','.'); git('update-index','--add','--cacheinfo','160000,'+base+',module'); git('commit','-m','topic diverges')
head = git('rev-parse','HEAD'); git('worktree','add','-b','linked',str(root/'linked'),head)
put('tracked.txt',b'staged\n'); git('add','tracked.txt'); put('tracked.txt',b'working\n'); put('untracked.txt',b'untracked\n'); put('ignored.txt',b'ignored\n')
print('base',base,'head',head)
for name, args in [('merge-base',('merge-base','main','HEAD')),('direct',('diff','--no-ext-diff','--no-textconv','--no-renames','--ignore-submodules=all','--name-status','main','HEAD')),('merge',('diff','--no-ext-diff','--no-textconv','--no-renames','--ignore-submodules=all','--name-status',base,'HEAD')),('index',('diff','--cached','--no-ext-diff','--no-textconv','--name-status','HEAD')),('work',('diff','--no-ext-diff','--no-textconv','--name-status')),('untracked',('ls-files','--others','--exclude-standard')),('tree',('ls-tree','HEAD','link','module')),('link',('cat-file','blob','HEAD:link')),('linked metadata',('rev-parse','--absolute-git-dir','--path-format=absolute','--git-common-dir')),('missing',('cat-file','-t','0000000000000000000000000000000000000000'))]:
    try: print(name,git(*args,at=root/'linked' if name=='linked metadata' else repo))
    except subprocess.CalledProcessError as e: print(name,'error',e.returncode)
# Additional test-owned repositories and harmless synthetic pointer targets.
for name in ['config-probe','object-probe','corrupt-probe']:
    path=root/name; path.mkdir(); git('init','-b','main','--object-format=sha1',at=path)
(root/'included.conf').write_text('[between]\n\tmarker = synthetic\n')
with (root/'config-probe/.git/config').open('a') as f: f.write(f'\n[include]\n\tpath = {root / "included.conf"}\n')
(root/'object-probe/.git/objects/info/alternates').write_text(str(repo/'.git/objects')+'\n')
corrupt = root/'corrupt-probe/.git/objects/11'; corrupt.mkdir(); (corrupt/('1'*38)).write_bytes(b'not compressed')
large = root/'large-probe'; large.mkdir(); git('init','-b','main','--object-format=sha1',at=large)
large_id = subprocess.check_output(['/usr/bin/git','-C',str(large),'hash-object','-w','--stdin'],input=b'x'*(256*1024),env=env).decode().strip()
(root/'large-id').write_text(large_id)
(root/'empty-config').mkdir()
```

### `cli_probe.py`

```python
import os, subprocess
from pathlib import Path
r = Path.cwd() / 'fixture'
repo = r / 'repo'
env = {k:v for k,v in os.environ.items() if not k.startswith('GIT_')}
env.update(GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL='/dev/null', GIT_OPTIONAL_LOCKS='0', LC_ALL='C')
def git(at, *args):
    return subprocess.run(['/usr/bin/git', '-C', str(at), '--no-pager', '-c', 'core.hooksPath=/dev/null', *args], env=env, capture_output=True, timeout=10)
base = git(repo, 'merge-base', 'main', 'HEAD').stdout.decode().strip()
for mode, a in [('direct', 'main'), ('merge', base)]:
    p = git(repo, 'diff-tree', '--no-commit-id', '-r', '--name-only', '-z', '--no-renames', a, 'HEAD')
    assert p.returncode == 0
    paths = p.stdout.split(b'\x00')[:-1]
    assert b'module' in paths and (b'main-only.txt' in paths) == (mode == 'direct')
    assert b'odd\tname.txt' in paths
    print(mode, len(paths))
assert git(repo,'cat-file','blob','HEAD:link').stdout == b'missing-target'
assert git(repo,'cat-file','blob','HEAD:binary.dat').stdout == b'\x00\x01\xff'
assert git(repo,'show',':tracked.txt').stdout == b'staged\n'
assert git(repo,'ls-files','--others','--exclude-standard').stdout == b'untracked.txt\n'
for name, at, args in [('include',r/'config-probe',['config','--get','between.marker']), ('alternate',r/'object-probe',['cat-file','-t',base]), ('corrupt',r/'corrupt-probe',['cat-file','-t','1'*40]), ('missing',repo,['cat-file','-t','2'*40])]:
    p = git(at,*args)
    print(name, p.returncode, p.stdout.decode().strip())
    assert (p.returncode == 0) == (name in ['include','alternate'])
large_id = (r/'large-id').read_text()
p = git(r/'large-probe','cat-file','-s',large_id)
assert p.returncode == 0 and p.stdout.strip() == b'262144'
print('large-object header size:',p.stdout.decode().strip())
```

### `src/bin/git2.rs`

```rust
use git2::{ConfigLevel, DiffOptions, Oid, Repository, RepositoryOpenFlags, StatusOptions};
use std::{collections::BTreeSet, path::Path};
fn open(p: &Path) -> Repository {
    Repository::open_ext(
        p,
        RepositoryOpenFlags::NO_SEARCH,
        std::iter::empty::<&Path>(),
    )
    .unwrap()
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::current_dir()?.join("fixture");
    // Only this disposable, single-threaded process changes libgit2's global search paths.
    for level in [
        ConfigLevel::System,
        ConfigLevel::Global,
        ConfigLevel::XDG,
        ConfigLevel::ProgramData,
    ] {
        unsafe {
            git2::opts::set_search_path(level, root.join("empty-config"))?;
        }
    }
    let repo = open(&root.join("repo"));
    let main = repo.revparse_single("main")?.peel_to_commit()?;
    let head = repo.revparse_single("HEAD")?.peel_to_commit()?;
    let base = repo.find_commit(repo.merge_base(main.id(), head.id())?)?;
    assert_eq!(base.id(), head.parent_id(0)?);
    for (name, old) in [("direct", main.tree()?), ("merge", base.tree()?)] {
        let diff = repo.diff_tree_to_tree(Some(&old), Some(&head.tree()?), None)?;
        let paths: BTreeSet<_> = diff
            .deltas()
            .map(|d| d.new_file().path_bytes().unwrap().to_vec())
            .collect();
        assert_eq!(paths.contains(&b"main-only.txt".to_vec()), name == "direct");
        assert!(paths.contains(&b"module".to_vec()));
        assert_eq!(paths.len(), if name == "direct" { 6 } else { 5 });
        assert!(paths.contains(&b"odd\tname.txt".to_vec()));
        println!("{name} {}", paths.len());
    }
    let tree = head.tree()?;
    let link = tree.get_name("link").unwrap();
    let module = tree.get_name("module").unwrap();
    assert_eq!(link.filemode(), 0o120000);
    assert_eq!(module.filemode(), 0o160000);
    assert_eq!(repo.find_blob(link.id())?.content(), b"missing-target");
    assert_eq!(module.id(), base.id());
    assert_eq!(
        repo.find_blob(tree.get_name("tracked.txt").unwrap().id())?
            .content(),
        b"topic\n"
    );
    assert_eq!(
        repo.find_blob(tree.get_name("binary.dat").unwrap().id())?
            .content(),
        b"\x00\x01\xff"
    );
    let entry = repo.index()?.get_path(Path::new("tracked.txt"), 0).unwrap();
    assert_eq!(repo.find_blob(entry.id)?.content(), b"staged\n");
    let mut opts = StatusOptions::new();
    opts.include_untracked(true)
        .include_ignored(false)
        .exclude_submodules(true);
    let status = repo.statuses(Some(&mut opts))?;
    assert!(status.iter().any(|e| e.path_bytes() == b"tracked.txt"));
    assert!(status.iter().any(|e| e.path_bytes() == b"untracked.txt"));
    assert!(!status.iter().any(|e| e.path_bytes() == b"ignored.txt"));
    let mut count = 0;
    let diff = repo.diff_tree_to_tree(
        Some(&base.tree()?),
        Some(&tree),
        Some(&mut DiffOptions::new()),
    )?;
    let stopped = diff
        .foreach(
            &mut |_, _| {
                count += 1;
                false
            },
            None,
            None,
            None,
        )
        .is_err();
    assert!(stopped && count == 1);
    println!("callback cancellation after diff construction: {count}");
    let linked = open(&root.join("linked"));
    assert_eq!(linked.commondir(), repo.path());
    assert_ne!(linked.path(), repo.path());
    assert_ne!(linked.workdir(), repo.workdir());
    let cfg = open(&root.join("config-probe"));
    println!(
        "include followed: {}",
        cfg.config()?.get_string("between.marker").is_ok()
    );
    let alt = open(&root.join("object-probe"));
    println!("alternate followed: {}", alt.find_commit(base.id()).is_ok());
    let bad = open(&root.join("corrupt-probe"));
    assert!(
        bad.find_object(Oid::from_str(&"1".repeat(40))?, None)
            .is_err()
    );
    assert!(
        repo.find_object(Oid::from_str(&"2".repeat(40))?, None)
            .is_err()
    );
    let large = open(&root.join("large-probe"));
    let id = Oid::from_str(&std::fs::read_to_string(root.join("large-id"))?)?;
    let (size, _) = large.odb()?.read_header(id)?;
    assert_eq!(size, 256 * 1024);
    println!("large-object header size: {size}");
    println!(
        "git2 normal fixture, index, mode, link, status, linked metadata, missing/corrupt checks passed"
    );
    Ok(())
}
```

### `src/bin/gix.rs`

```rust
use std::{collections::BTreeSet, path::Path};
fn open(p: &Path) -> gix::Repository {
    gix::open_opts(p, gix::open::Options::isolated().strict_config(true)).unwrap()
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::current_dir()?.join("fixture");
    let repo = open(&root.join("repo"));
    let main = repo.rev_parse_single("main")?.object()?.try_into_commit()?;
    let head = repo.rev_parse_single("HEAD")?.object()?.try_into_commit()?;
    let base = repo
        .merge_base(main.id, head.id)?
        .object()?
        .try_into_commit()?;
    assert_eq!(base.id, head.parent_ids().next().unwrap().detach());
    let tree = head.tree()?;
    for (name, old) in [("direct", main.tree()?), ("merge", base.tree()?)] {
        let diff = repo.diff_tree_to_tree(
            &old,
            &tree,
            gix::diff::Options::default().with_rewrites(None),
        )?;
        let paths: BTreeSet<_> = diff.iter().map(|d| d.location().to_vec()).collect();
        assert_eq!(paths.contains(&b"main-only.txt".to_vec()), name == "direct");
        assert!(paths.contains(&b"module".to_vec()));
        assert_eq!(paths.len(), if name == "direct" { 6 } else { 5 });
        assert!(paths.contains(&b"odd\tname.txt".to_vec()));
        println!("{name} {}", paths.len());
    }
    let link = tree.lookup_entry(["link"])?.unwrap();
    let module = tree.lookup_entry(["module"])?.unwrap();
    assert!(link.mode().is_link());
    assert!(module.mode().is_commit());
    assert_eq!(link.id().object()?.data, b"missing-target");
    assert_eq!(module.id().detach(), base.id);
    assert_eq!(
        tree.lookup_entry(["tracked.txt"])?
            .unwrap()
            .id()
            .object()?
            .data,
        b"topic\n"
    );
    assert_eq!(
        tree.lookup_entry(["binary.dat"])?
            .unwrap()
            .id()
            .object()?
            .data,
        b"\x00\x01\xff"
    );
    let index = repo.index()?;
    let entry = index
        .entries()
        .iter()
        .find(|e| e.path(&index) == "tracked.txt")
        .unwrap();
    assert_eq!(repo.find_blob(entry.id)?.data, b"staged\n");
    let statuses = repo
        .status(gix::progress::Discard)?
        .index_worktree_submodules(None)
        .untracked_files(gix::status::UntrackedFiles::Files)
        .into_iter(Vec::<gix::bstr::BString>::new())?
        .collect::<Result<Vec<_>, _>>()?;
    assert!(statuses.iter().any(|e| e.location() == "tracked.txt"));
    assert!(statuses.iter().any(|e| e.location() == "untracked.txt"));
    assert!(!statuses.iter().any(|e| e.location() == "ignored.txt"));
    let mut n = 0;
    tree.changes()?
        .options(|o| {
            o.track_rewrites(None);
        })
        .for_each_to_obtain_tree(&base.tree()?, |_| {
            n += 1;
            Ok::<_, std::convert::Infallible>(std::ops::ControlFlow::Break(()))
        })
        .ok();
    println!("callback cancellation after {n} changes");
    assert_eq!(n, 1);
    let linked = open(&root.join("linked"));
    println!(
        "linked common path contains parent component: {}",
        linked
            .common_dir()
            .components()
            .any(|c| c == std::path::Component::ParentDir)
    );
    assert_eq!(
        linked.common_dir().canonicalize()?,
        repo.git_dir().canonicalize()?
    );
    assert_ne!(linked.git_dir(), repo.git_dir());
    assert_ne!(linked.workdir(), repo.workdir());
    let cfg = open(&root.join("config-probe"));
    println!(
        "include followed: {}",
        cfg.config_snapshot().string("between.marker").is_some()
    );
    let alt = open(&root.join("object-probe"));
    println!("alternate followed: {}", alt.find_commit(base.id).is_ok());
    let bad = open(&root.join("corrupt-probe"));
    assert!(
        bad.find_object(gix::ObjectId::from_hex("1".repeat(40).as_bytes())?)
            .is_err()
    );
    assert!(
        repo.find_object(gix::ObjectId::from_hex("2".repeat(40).as_bytes())?)
            .is_err()
    );
    let large = gix::open_opts(
        root.join("large-probe"),
        gix::open::Options::isolated().config_overrides(["gitoxide.objects.allocLimit=65536"]),
    )?;
    let id = gix::ObjectId::from_hex(std::fs::read_to_string(root.join("large-id"))?.as_bytes())?;
    let size = large.find_header(id)?.size();
    assert_eq!(size, 256 * 1024);
    println!(
        "large-object header size: {size}; configured 64KiB allocation limit denied loose blob: {}",
        large.find_blob(id).is_err()
    );
    println!(
        "gix normal fixture, index, mode, link, status, linked metadata, missing/corrupt checks passed"
    );
    Ok(())
}
```

### `run.py`

```python
import subprocess,os,hashlib,time
from pathlib import Path
r=Path('fixture')
def snapshot():
    return {str(p):os.readlink(p) if p.is_symlink() else hashlib.sha256(p.read_bytes()).hexdigest() for p in r.rglob('*') if p.is_symlink() or p.is_file()}
for probe in ['git2-probe','gix-probe']:
    binary=Path('target/release',probe).resolve(); before=snapshot(); start=time.monotonic(); result=subprocess.run([str(binary)],env={'PATH':'/usr/bin:/bin','LC_ALL':'C'},capture_output=True,timeout=20,text=True); print(probe,'exit',result.returncode,'size',binary.stat().st_size,'bytes',round((time.monotonic()-start)*1000,1),'ms'); print(result.stdout.strip()); print(result.stderr.strip()); after=snapshot(); print('fixture content changes',len([k for k in before.keys() | after.keys() if before.get(k)!=after.get(k)])); assert result.returncode==0 and before==after
```

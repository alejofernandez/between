//! US-046: short commit IDs and parent steps, compared with Git.
//! M1-03, M1-07, SR-25, SR-31, SR-40; T-14.
use super::*;
use between::repository::{
    ComparisonMode, ReaderError, RepositoryGrants, RepositoryLayout, RepositoryReader,
};
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

struct Random(u64);
impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % bound as u64) as usize
    }
    fn pick<'a>(&mut self, items: &'a [String]) -> &'a str {
        &items[self.below(items.len())]
    }
}

/// What Git answers, without its messages.
fn rev_parse(folder: &Path, expression: &str) -> Option<String> {
    let args = ["rev-parse", "--verify", "--quiet", expression];
    let output = output(&mut git_command(folder, &args));
    let text = String::from_utf8(output.stdout).unwrap();
    output.status.success().then(|| text.trim().to_owned())
}

/// The same commit as a comparison uses, or why there is none.
fn resolve(reader: &RepositoryReader, expression: &str) -> Result<String, ReaderError> {
    let name = expression.as_bytes();
    let mode = Some(ComparisonMode::Direct);
    reader
        .resolve_comparison(name, name, mode, &AtomicBool::new(false))
        .map(|comparison| comparison.target.commit.to_string())
}

fn open(worktree: &Path, git_dir: Option<&Path>, common_dir: Option<&Path>) -> RepositoryReader {
    let grants = RepositoryGrants {
        worktree,
        git_dir,
        common_dir,
    };
    RepositoryReader::new(RepositoryLayout::authorize(grants).unwrap()).unwrap()
}

/// Add commits through one import. Each has its own file. Few objects become
/// loose, and many become a pack.
fn import(folder: &Folder, random: &mut Random, commits: &mut Vec<String>, count: usize) {
    let known = commits.len();
    let mut stream = Vec::new();
    for n in known..known + count {
        let mut parents: Vec<String> = Vec::new();
        let wanted = match random.below(20) {
            _ if n == 0 => 0,
            0 => 0,
            1..=12 => 1,
            13..=17 => 2,
            _ => 3 + random.below(4),
        };
        for _ in 0..wanted {
            let near = random.below(n.min(6));
            let parent = if random.below(8) == 0 {
                random.below(n)
            } else {
                n - 1 - near
            };
            let parent = match commits.get(parent) {
                Some(id) => id.clone(),
                None => format!(":{}", parent + 1),
            };
            if !parents.contains(&parent) {
                parents.push(parent);
            }
        }
        let person = "Fixture <fixture@example.invalid> 981173106 +0000";
        // Without a parent, the branch has to start again.
        stream.push(format!(
            "reset refs/heads/import\n\ncommit refs/heads/import\nmark :{}\n",
            n + 1
        ));
        stream.push(format!("committer {person}\ndata <<END\n{n}\nEND\n"));
        for (position, parent) in parents.iter().enumerate() {
            let word = if position == 0 { "from" } else { "merge" };
            stream.push(format!("{word} {parent}\n"));
        }
        stream.push(format!(
            "deleteall\nM 100644 inline f\ndata <<END\n{n}\nEND\n\n"
        ));
    }
    let place = Folder::new();
    place.write("stream", stream.concat());
    let marks = place.0.join("marks");
    let option = format!("--export-marks={}", marks.display());
    let mut command = git_command(&folder.0, &["fast-import", "--quiet", "--force", &option]);
    command.stdin(fs::File::open(place.0.join("stream")).unwrap());
    assert!(spawn_child(&mut command).unwrap().wait().unwrap().success());
    let mut ids: Vec<(usize, String)> = fs::read_to_string(marks)
        .unwrap()
        .lines()
        .map(|line| {
            let (mark, id) = line[1..].split_once(' ').unwrap();
            (mark.parse().unwrap(), id.to_owned())
        })
        .collect();
    ids.sort();
    commits.extend(ids.into_iter().map(|(_, id)| id));
    assert_eq!(commits.len(), known + count);
}

fn random_steps(random: &mut Random) -> String {
    (0..random.below(4))
        .map(|_| {
            let kind = ["~", "^"][random.below(2)];
            match random.below(8) {
                0..=2 => kind.to_owned(),
                3 => format!("{kind}0"),
                4 => format!("{kind}1"),
                5 => "^2".to_owned(),
                6 => format!("^{}", 1 + random.below(7)),
                _ => format!("~{}", random.below(60)),
            }
        })
        .collect()
}

/// Ask Git for every expression in a few processes at a time.
fn answers(folder: &Path, expressions: &[String]) -> Vec<Option<String>> {
    let size = expressions.len().div_ceil(6);
    std::thread::scope(|scope| {
        let parts: Vec<_> = expressions
            .chunks(size)
            .map(|part| {
                scope.spawn(move || {
                    let ask = |name: &String| rev_parse(folder, &format!("{name}^{{commit}}"));
                    part.iter().map(ask).collect::<Vec<_>>()
                })
            })
            .collect();
        parts
            .into_iter()
            .flat_map(|part| part.join().unwrap())
            .collect()
    })
}

// Git's `NAME^{commit}` asks for a commit, as a comparison does. Both give the
// same one, or both refuse.
#[test]
fn generated_names_choose_the_same_commit_as_git() {
    let folder = Folder::new();
    let path = &folder.0;
    git(path, &["init", "--quiet", "-b", "main", "--template="]);
    let mut random = Random(46);
    let mut commits = Vec::new();
    import(&folder, &mut random, &mut commits, 1300);
    import(&folder, &mut random, &mut commits, 400);
    import(&folder, &mut random, &mut commits, 30);
    let stored = |folder: &str| fs::read_dir(path.join(".git/objects").join(folder)).unwrap();
    let packs = stored("pack").filter(|entry| {
        let name = entry.as_ref().unwrap().file_name();
        name.to_str().unwrap().ends_with(".idx")
    });
    assert_eq!(packs.count(), 2);
    assert!(stored("").count() > 20, "no loose objects");

    let mut names: Vec<String> = [
        "HEAD",
        "@",
        "main",
        "refs/heads/main",
        "absent",
        "refs/heads/no",
    ]
    .map(str::to_owned)
    .to_vec();
    let last = commits.len() - 1;
    git(path, &["update-ref", "refs/heads/main", &commits[last]]);
    for n in 0..12 {
        let target = random.pick(&commits).to_owned();
        let (branch, light) = (format!("topic/{n}"), format!("light-{n}"));
        let (tag, outer) = (format!("v{n}.0"), format!("outer-{n}"));
        let remote = format!("refs/remotes/origin/r{n}");
        git(
            path,
            &["update-ref", &format!("refs/heads/{branch}"), &target],
        );
        git(path, &["update-ref", &remote, &target]);
        git(path, &["tag", &light, &target]);
        git(path, &["tag", "-a", "-m", "tag", &tag, &target]);
        git(path, &["tag", "-a", "-m", "tag", &outer, &tag]);
        names.extend([branch, light, tag, outer, remote]);
        names.push(format!("origin/r{n}"));
        // Some of the references are packed.
        if n == 6 {
            git(path, &["pack-refs", "--all"]);
        }
    }
    git(path, &["tag", "-a", "-m", "tag", "tree", "main^{tree}"]);
    names.push("tree".to_owned());
    // References that are also the ID or a short ID of another commit.
    for digits in [4, 7, 12, 39, 40] {
        let name = random.pick(&commits)[..digits].to_owned();
        let target = random.pick(&commits).to_owned();
        git(
            path,
            &["update-ref", &format!("refs/heads/{name}"), &target],
        );
        names.push(name);
    }

    let objects = git(path, &["cat-file", "--batch-all-objects", "--batch-check"]);
    let mut groups = HashMap::<&str, Vec<(&str, &str)>>::new();
    for line in objects.lines() {
        let (id, rest) = line.split_once(' ').unwrap();
        let kind = rest.split_once(' ').unwrap().0;
        groups.entry(&id[..4]).or_default().push((id, kind));
    }
    let mut shared: Vec<_> = groups
        .into_values()
        .filter(|group| group.len() > 1)
        .collect();
    shared.sort();
    let commits_in =
        |group: &[(&str, &str)]| group.iter().filter(|(_, kind)| *kind == "commit").count();
    for wanted in 0..3 {
        let count = shared
            .iter()
            .filter(|group| commits_in(group) == wanted)
            .count();
        assert!(count > 0, "no collision with {wanted} commits");
    }

    let mut expressions = Vec::new();
    for wanted in 0..3 {
        let groups: Vec<_> = shared
            .iter()
            .filter(|group| commits_in(group) == wanted)
            .collect();
        for group in groups.iter().take(12) {
            for (id, _) in group.iter() {
                expressions.push(id[..4].to_owned());
                expressions.push(id[..5].to_owned());
                expressions.push(format!("{}~1", &id[..4]));
            }
        }
    }
    for _ in 0..130 {
        let id = random.pick(&commits).to_owned();
        let digits = [4, 5, 6, 7, 8, 11, 38, 39, 40][random.below(9)];
        let mut name = id[..digits].to_owned();
        if random.below(4) == 0 {
            name = name.to_uppercase();
        }
        expressions.push(name + &random_steps(&mut random));
    }
    for _ in 0..200 {
        let name = random.pick(&names).to_owned();
        expressions.push(name + &random_steps(&mut random));
    }
    expressions
        .extend(["abc", "0000", "ffffffff", "HEAD~007", "HEAD~000", "HEAD^00"].map(str::to_owned));
    expressions.push(format!("HEAD~{}", "9".repeat(30)));
    expressions.push(format!("HEAD^{}", "9".repeat(30)));
    expressions.push(format!("HEAD~{}2", "0".repeat(29)));

    let place = Folder::new();
    let linked = place.0.join("linked");
    let target = &commits[last - 5];
    let args = ["worktree", "add", "--quiet", "--no-checkout", "--detach"];
    git(
        path,
        &[&args[..], &[linked.to_str().unwrap(), target]].concat(),
    );
    let common = path.join(".git");
    let git_dir = common.join("worktrees/linked");

    let half = expressions.len() / 2;
    let (mut same, mut refused) = (0, 0);
    for (part, expressions) in [&expressions[..half], &expressions[half..]]
        .into_iter()
        .enumerate()
    {
        if part == 1 {
            // Now most objects are in two packs, or in a pack and loose.
            git(path, &["repack", "--quiet", "-a"]);
        }
        let expected = answers(path, expressions);
        let reader = open(path, None, None);
        for (expression, expected) in expressions.iter().zip(expected) {
            let actual = resolve(&reader, expression);
            assert_eq!(
                actual.as_ref().ok(),
                expected.as_ref(),
                "{expression}: {actual:?}"
            );
            match actual {
                Ok(_) => same += 1,
                Err(_) => refused += 1,
            }
        }
        let some: Vec<_> = expressions.iter().step_by(5).cloned().collect();
        let expected = answers(&linked, &some);
        let reader = open(&linked, Some(&git_dir), Some(&common));
        for (expression, expected) in some.iter().zip(expected) {
            let actual = resolve(&reader, expression);
            assert_eq!(actual.ok(), expected, "linked: {expression}");
        }
    }
    eprintln!("oracle: {same} equal commits, {refused} refused by both");
    assert!(same > 200 && refused > 100, "{same} {refused}");
}

// Every known difference. Between refuses, except for the first one.
#[test]
fn intended_differences_from_git() {
    let folder = Folder::new();
    let path = &folder.0;
    git(path, &["init", "--quiet", "-b", "main", "--template="]);
    let mut commits = Vec::new();
    import(&folder, &mut Random(3), &mut commits, 600);
    git(path, &["update-ref", "refs/heads/main", &commits[599]]);
    let reader = open(path, None, None);

    // Alone, Git compares all objects. As a comparison needs a commit, a blob or
    // tree does not make a short ID ambiguous. `git diff` does the same.
    let short = commits
        .iter()
        .map(|id| &id[..4])
        .find(|short| {
            rev_parse(path, short).is_none()
                && rev_parse(path, &format!("{short}^{{commit}}")).is_some()
        })
        .expect("a collision between a commit and another object");
    let expected = rev_parse(path, &format!("{short}^{{commit}}"));
    assert_eq!(resolve(&reader, short).ok(), expected);

    git(path, &["tag", "both", "main~1"]);
    git(path, &["branch", "both", "main"]);
    git(path, &["tag", "-a", "-m", "tag", "v1", "main"]);
    git(
        path,
        &["update-ref", "--create-reflog", "refs/heads/main", "main^0"],
    );
    git(
        path,
        &["update-ref", "--create-reflog", "refs/heads/logged", "main"],
    );
    let id = &commits[599];
    git(path, &["update-ref", "refs/remotes/abcd/HEAD", id]);
    let object = &commits[10][..9];
    git(path, &["update-ref", &format!("refs/{object}"), id]);
    for (expression, error) in [
        // More syntax.
        ("main^{commit}".to_owned(), ReaderError::InvalidRevision),
        ("v1^{}".to_owned(), ReaderError::InvalidRevision),
        ("logged@{0}".to_owned(), ReaderError::InvalidRevision),
        ("main^{/5}".to_owned(), ReaderError::InvalidRevision),
        (":/5".to_owned(), ReaderError::InvalidRevision),
        // The output of `git describe` ends with a short ID.
        (format!("v1-0-g{}", &id[..9]), ReaderError::MissingRevision),
        // Git takes the tag, and prints a warning.
        ("both".to_owned(), ReaderError::AmbiguousRevision),
        // Places where Between does not look for references.
        ("heads/main".to_owned(), ReaderError::MissingRevision),
        (object.to_owned(), ReaderError::AmbiguousRevision),
    ] {
        assert!(rev_parse(path, &expression).is_some(), "{expression}");
        assert_eq!(resolve(&reader, &expression), Err(error), "{expression}");
    }
    // Git takes the parents from these files.
    fs::write(path.join(".git/shallow"), format!("{}\n", commits[0])).unwrap();
    assert!(rev_parse(path, "main~1").is_some());
    let refused = Err(ReaderError::UnsupportedHistory);
    assert_eq!(resolve(&reader, "main~1"), refused);
    assert_eq!(resolve(&reader, "main~0").as_ref(), Ok(id));
}

/// Three commits on `main`, each with its own file.
fn history() -> (Folder, Vec<String>) {
    let folder = Folder::new();
    git(&folder.0, &["init", "--quiet", "-b", "main", "--template="]);
    let ids = ["one", "two", "three"].map(|name| {
        folder.write(name, format!("{name}\n"));
        folder.commit(name);
        git(&folder.0, &["rev-parse", "HEAD"]).trim().to_owned()
    });
    (folder, ids.into())
}

#[test]
fn the_title_tells_which_commits_were_chosen() {
    let (repo, ids) = history();
    let [one, two, three] = [&ids[0], &ids[1], &ids[2]];
    let step = format!("{}~1", &two[..7]);
    for (args, title, files) in [
        (
            vec!["HEAD~1"],
            format!("HEAD~1 ({}) → HEAD", &two[..7]),
            vec!["three"],
        ),
        (
            vec![step.as_str(), &two[..7]],
            format!("{step} ({}) → {}", &one[..7], &two[..7]),
            vec!["two"],
        ),
        (
            vec![one, three],
            format!("{} → {}", &one[..12], &three[..12]),
            vec!["two", "three"],
        ),
        (
            vec!["@^^", "@~0", "--mode", "direct"],
            format!("@^^ ({}) → @~0 ({})", &one[..7], &three[..7]),
            vec!["two", "three"],
        ),
        (
            vec!["HEAD~2", "INDEX"],
            format!("HEAD~2 ({}) → staged changes", &one[..7]),
            vec!["two", "three"],
        ),
    ] {
        let (text, changed) = Viewer::open(&mut between(&repo.0, &args)).everything();
        assert_eq!(text, format!("{}: {title}", name(&repo)));
        let files: Vec<_> = files.into_iter().map(|file| (file, "added")).collect();
        assert_eq!(changes(&changed), expected(&files));
    }
}

// SR-40: the commit is chosen once.
#[test]
fn a_refresh_keeps_the_commit_that_the_steps_chose() {
    let (repo, ids) = history();
    let title = format!("{}: HEAD~1 ({}) → working copy", name(&repo), &ids[1][..7]);
    let mut viewer = Viewer::open(&mut between(&repo.0, &["HEAD~1", "WORK"]));
    let (text, files) = viewer.everything();
    assert_eq!(
        (&text, changes(&files)),
        (&title, expected(&[("three", "added")]))
    );
    repo.write("four", "four\n");
    repo.commit("four");
    assert_eq!(viewer.refresh(), "refreshed");
    let (text, files) = viewer.everything();
    assert_eq!(text, title);
    let both = expected(&[("three", "added"), ("four", "added")]);
    assert_eq!(changes(&files), both);
}

#[test]
fn each_refusal_says_what_to_do() {
    let (repo, ids) = history();
    let steps = "invalid or unsupported revision; use a branch, a tag, a commit ID or HEAD, and after it only steps such as ~1 or ^2; or use INDEX or WORK alone";
    let end = "the history ends before that commit, or a commit has no such parent; use a smaller number after ~ or ^";
    let blob = git(&repo.0, &["rev-parse", "HEAD:one"]);
    for (revision, message) in [
        ("HEAD^{commit}", steps),
        ("HEAD~1..HEAD", steps),
        ("WORK~1", steps),
        ("HEAD~3", end),
        ("HEAD^2", end),
        ("HEAD~999999999999999999999999999999", end),
        (
            "00000000",
            "no branch, tag or commit ID matches this name; check it, or name another one",
        ),
        (
            &blob[..12],
            "revision does not resolve to a commit; name a commit, or a tag of one",
        ),
    ] {
        let text = refused(&mut between(&repo.0, &[revision]));
        assert_eq!(text, format!("Between: {message}\n"), "{revision}");
    }
    let id = &ids[0];
    let other = format!("{}{}", &id[..4], "0".repeat(36));
    let damaged = repo.0.join(".git/objects").join(&id[..2]).join(&other[2..]);
    fs::write(&damaged, b"damaged").unwrap();
    let text = refused(&mut between(&repo.0, &[&id[..4]]));
    assert_eq!(text, "Between: malformed or mismatched Git object\n");
    fs::remove_file(damaged).unwrap();
    git(&repo.0, &["branch", "both"]);
    git(&repo.0, &["tag", "both"]);
    assert_eq!(
        refused(&mut between(&repo.0, &["both"])),
        "Between: ambiguous short revision name; use the full name, such as refs/heads/NAME, or all 40 digits of a commit ID\n"
    );
    fs::write(repo.0.join(".git/shallow"), format!("{id}\n")).unwrap();
    assert_eq!(
        refused(&mut between(&repo.0, &["HEAD~1", "WORK"])),
        "Between: unsupported shallow or grafted history; use commit IDs without ~ or ^, and --mode direct between two commits\n"
    );
}

#[test]
fn a_shared_short_id_asks_for_more_digits() {
    let folder = Folder::new();
    git(&folder.0, &["init", "--quiet", "-b", "main", "--template="]);
    let mut commits = Vec::new();
    import(&folder, &mut Random(9), &mut commits, 900);
    commits.sort();
    let pair = commits
        .windows(2)
        .find(|pair| pair[0][..4] == pair[1][..4] && pair[0][..5] != pair[1][..5])
        .expect("two commits that share four digits");
    let text = refused(&mut between(&folder.0, &[&pair[0][..4], "WORK"]));
    assert_eq!(
        text,
        "Between: several objects match this short commit ID; use more digits\n"
    );
    let viewer = Viewer::open(&mut between(&folder.0, &[&pair[0][..5], "INDEX"]));
    assert!(viewer.everything().0.contains(&pair[0][..5]));
}

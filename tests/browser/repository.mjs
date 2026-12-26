// Synthetic Git repositories in new temporary folders. Only these tests run Git;
// Between never does. No configuration from outside the repository is read.
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";

export const hostile = {
  folder: "<img src=x onerror=alert(1)>\u202e",
  branch: "<b>topic</b>\u202e",
  file: "<script>alert(1)</script>\u001b[2J.txt",
  newFile: "<b>new</b>\u202e\u001b[2J.txt",
  line: "<img src=x onerror=alert(1)>\u202e",
};

const lines = count => Array.from({ length: count }, (_, index) => `line ${index + 1}\n`).join("");

/** `main` and a branch with a hostile name diverge after one shared commit. The branch is checked out. */
export function createRepository() {
  const root = mkdtempSync(join(tmpdir(), "between-us-031-"));
  const path = join(root, hostile.folder);
  mkdirSync(path);
  // Between reads the personal ignore file of this home folder, never the real one.
  const home = join(root, "home");
  mkdirSync(join(home, ".config/git"), { recursive: true });
  const personalIgnore = rules => writeFileSync(join(home, ".config/git/ignore"), rules);
  const environment = {
    PATH: process.env.PATH, GIT_CONFIG_GLOBAL: "/dev/null", GIT_CONFIG_NOSYSTEM: "1",
    GIT_AUTHOR_NAME: "Fixture", GIT_AUTHOR_EMAIL: "fixture@example.invalid", GIT_AUTHOR_DATE: "2001-02-03T04:05:06Z",
    GIT_COMMITTER_NAME: "Fixture", GIT_COMMITTER_EMAIL: "fixture@example.invalid", GIT_COMMITTER_DATE: "2001-02-03T04:05:06Z",
  };
  const git = (...args) => execFileSync("git", ["-c", "core.hooksPath=/dev/null", "-c", "gc.auto=0", ...args], {
    cwd: path, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"], env: environment,
  }).trim();
  // Three versions of one new file, as an unresolved merge leaves them.
  const conflict = name => {
    const blob = git("rev-parse", "HEAD:edited.txt");
    execFileSync("git", ["update-index", "--index-info"], { cwd: path, stdio: ["pipe", "ignore", "ignore"], env: environment,
      input: [1, 2, 3].map(stage => `100644 ${blob} ${stage}\t${name}\n`).join("") });
  };
  const blob = content => execFileSync("git", ["hash-object", "-w", "--stdin"], { cwd: path, encoding: "utf8", env: environment, input: content }).trim();
  // Entries of the index by the bytes of their names, so that the filesystem and
  // Git do not compose them. Each entry is a mode, an object and a name.
  const stage = entries => execFileSync("git", ["update-index", "-z", "--index-info"], { cwd: path, stdio: ["pipe", "ignore", "ignore"], env: environment,
    input: Buffer.concat(entries.flatMap(([mode, id, name]) => [Buffer.from(`${mode} ${id}\t`), Buffer.from(name), Buffer.from("\0")])) });
  const write = (name, content) => { mkdirSync(dirname(join(path, name)), { recursive: true }); writeFileSync(join(path, name), content); };
  const commit = message => { git("add", "--all"); git("commit", "--quiet", "-m", message); };
  try {
    git("init", "--quiet", "-b", "main", "--template=");
    write("edited.txt", "one\ntwo\nthree\n");
    write("old name.txt", lines(40));
    write("removed.txt", "removed\n");
    write("image.bin", Buffer.from("\0old"));
    write("Cargo.lock", "version = 1\n");
    commit("shared");
    git("checkout", "--quiet", "-b", hostile.branch);
    write("edited.txt", `one\n${hostile.line}\nthree\n`);
    git("mv", "old name.txt", "new name.txt");
    rmSync(join(path, "removed.txt"));
    write("image.bin", Buffer.from("\0new!"));
    write("Cargo.lock", "version = 2\n");
    write("long.txt", lines(5000));
    write(hostile.file, "text\n");
    commit("topic");
    git("checkout", "--quiet", "main");
    write("main-only.txt", "main\n");
    commit("main");
    git("checkout", "--quiet", hostile.branch);
  } catch (error) {
    rmSync(root, { recursive: true, force: true });
    throw error;
  }
  return { path, home, personalIgnore, git, write, conflict, blob, stage, remove: name => rmSync(join(path, name)), discard: () => rmSync(root, { recursive: true, force: true }) };
}

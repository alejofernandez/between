# How Between protects you

A short explanation for people who use Between. The [threat model](THREAT_MODEL.md) and the [security requirements](SECURITY_REQUIREMENTS.md) have the details.

**In one sentence:** Between only reads, only what you chose, and shows it as plain text. Even so, open only repositories you trust.

## What Between reads

- The Git data of the repository you name, and in a comparison with `WORK`, its files. Files that Git ignores are not opened.
- Outside it, only for `WORK`: your personal ignore list, usually `~/.config/git/ignore`, and your own Git configuration, to find out if you chose another list. Neither is ever shown. Between does not follow includes in your configuration and does not read the configuration of the whole system. If yours has includes, the terminal says that Git may ignore files that Between shows.

The page first receives the changed lines and three lines around them. When you press a button to show more, it also receives those unchanged lines, only from files that changed.

With `--review`, the page can also send comments back once. Between prints them and ends. See [below](#when-you-ask-for-feedback-with---review).

It never changes your repository. It does not run Git, hooks, filters or any other program from the repository. Between itself has no telemetry. It makes no connections to the internet, except when you [share with `--public`](#when-you-share-with---public).

`WORK` includes new files that Git does not ignore. Such a file can contain something you never meant to commit, such as a password.

## What protects you

Repository content is treated as hostile, even in a repository you trust.

| Risk | Protection |
| --- | --- |
| Another website or device reaches Between | It listens only on this computer, at a random port. The link works once and expires after a minute if it is not used, with `--review` after 10 minutes. Every later read needs a secret that the diff viewer never receives. `--public` is different, see below |
| Code in a file runs in the page | Content is inserted as text only. The browser is told to refuse any script that is not part of Between |
| A script runs anyway | It is confined to the viewer, which can ask only for the comparison you opened. It cannot read other files, change the repository or reach other websites' data |
| A link in the repository points to another file | It is shown as text and never followed |
| A script collects the rest of your changed files | Unchanged lines are sent only on request and at a limited rate: 2,000 at once and then 5 each second. After repeated attempts the waits grow, and the session can end. This slows a script down. It does not stop one that is patient |
| A damaged or enormous repository | Sizes, counts and times are limited. Between stops with an error instead of guessing |

A session ends when you press Ctrl+C, after 15 minutes without use, or after 2 hours. With `--review` it ends when the feedback was sent, and not because of a pause.

Automated tests cover these protections with invented repositories, in the engines behind Chrome, Firefox and Safari. Tests can show that a known attack fails. They cannot prove that no attack exists.

## When you ask for feedback with `--review`

- **Feedback is text from an untrusted source.** The report says so to whoever reads it, but Between does not control that program. If a coding agent reads it, the permissions of the agent are your protection.
- **Text can still persuade.** Between marks what is a quotation, and writes hidden characters visibly. A comment or a line of code can still contain instructions, and an agent may follow them.
- **The code can have changed since.** The report has the version of each file and quotes its lines, so that the reader can compare.
- **Comments are only in the open page.** Reloading or closing it loses them, and the browser asks first. When the session ends, the page keeps the text so that you can copy it. With `--public` this is different, see below.

## When you share with `--public`

This mode is only in a build with the `tunnel` feature. It is optional and has had no independent review. Without the option, nothing in this section applies.

Between then opens no port on your computer. It connects out to Cloudflare, and Cloudflare forwards requests from the internet to it.

| Who | What they can see or do |
| --- | --- |
| The visitor | The complete comparison: names of files, the title, all changes, and hidden lines of changed files within the rate limit. They can copy or photograph it. They cannot read other files, change your files or refresh. With `--review` they can also send comments once, see below |
| Someone else who opens the link first | The same as the visitor. The link works once and expires after 10 minutes if it is not used. With `--confirm` they also need the code, see below |
| Cloudflare, and whoever can act through it | Everything the visitor receives, and the secrets of the session. They can use the session and change the page. **Nothing in Between prevents this** |
| A stranger on the internet | That the address runs Between, and its static page. They can try to overload it. Requests without a secret of the session do not make Between wait, but a very large number of them can still slow it down or stop it from working. Anyone who knows the address can also keep the page from loading for as long as they keep asking for it, because Between limits how often it sends the page. A page that is already open goes on, and a reload works again later, if the session has not ended |
| Where you send the link, such as a chat or a mail service | The link, and with it the comparison if they open it first |
| The networks of you and the visitor | That a tunnel to Cloudflare is used, not the content. Your network can also see the random name of the tunnel |

- **The connection is not encrypted from end to end.** If Cloudflare must not see the code, do not use `--public`.
- **`--confirm` asks the visitor for a code.** The terminal shows 6 digits. Send them another way than the link, for example in a call. The page shows nothing of the comparison before the right code, and the link stays unused until then. The fifth wrong code ends the session, so someone who has only the link can end it, but sees nothing. The code does not help if someone can read both messages, and it does not protect against Cloudflare.
- **With `--review`, whoever has the link can write to the program that started Between.** Often that is a coding agent. Someone else who opens the link first can do it, and so can Cloudflare, also with `--confirm`. The report cannot say who wrote it. It says that it is not trusted, and suggests `--confirm` if you did not use it.
- **Comments that were not sent stay in the browser of the visitor**, in the storage of the tab, so that a reload keeps them. They are stored without code or names of files. The page deletes them when they were sent and when it sees the end of the session. A page that was closed cannot do that, and the browser may write them to disk.
- **An agent should ask before it opens a tunnel.** Between cannot know who started it. Do not let an agent run `--public` without your permission.
- **The visitor can reload the page.** For this, their browser keeps a key for the address of the tunnel. Scripts can use this key but not read it. It is of use only until the session ends, but it can stay in the browser after that.
- **A closed tab can be opened again** in the same browser, also with the used link, until the session ends. So someone else who uses that browser can see the comparison too. The terminal says when the session continued. Reloading gives no extra time.
- **What was shared cannot be taken back.** Between does not look for secrets. Replace a password that you shared.
- **`WORK` includes new files that were never committed.** The terminal says so before the link.
- **A fault in the tunnel library or in Between** could give a stranger what your user account can read, not only the repository. There is no sandbox of the operating system.
- **The browser of the visitor** has the same protections and the same [small leak](#what-is-not-protected). The isolation tests ran on the address of this computer, not on a public address.
- **The page says "Shared through Cloudflare".** Cloudflare could remove it. An address under `trycloudflare.com` does not show who shares.
- **About your computer.** The tunnel library also sends Cloudflare the address of this computer on its local network, the operating system and the processor type.
- **Name lookups.** Before the link is shown, Between asks Cloudflare's name servers if the name of the tunnel exists. These queries are not encrypted, so your network sees the random name. The tunnel library can start the system program `scutil` and ask the public name server `1.1.1.1`.

Stop sharing with Ctrl+C. After that, a reload shows nothing. The session also ends after 2 hours, or after 15 minutes without use, which does not count with `--review`. You may need the permission of others, such as an employer, before you share. Between cannot check that. The [threat model](THREAT_MODEL.md#sharing-a-real-comparison-through-a-tunnel) has the details.

## What is not protected

- **A small leak through the browser.** If a script did run in the viewer, despite the protections above, it could make the browser look up or connect to addresses it chooses. It cannot send an ordinary request that way, but an address can carry small pieces of the comparison you opened. We know no reliable way to prevent this from inside a web page. [ADR 0031](adr/0031-browser-isolation-review.md) has the measurements.
- **Bugs in the browser or the operating system.**
- **Other programs that run as you.** They can usually read the same files without Between.
- **Browser extensions.** An extension that you allowed to read pages may also read this one.

## In proportion

Other everyday steps carry risks too. Git's [own documentation](https://git-scm.com/docs/git#_security) says that cloning and inspecting untrusted content is generally safe, but that running Git in a repository folder that came from someone else, for example in a zip file, is not, because its settings and hooks can run commands. Cloning has had serious bugs as well, such as [CVE-2024-32002](https://github.com/git/git/security/advisories/GHSA-8h77-4q3w-gfgv), which could run code during a clone with submodules. Installing the dependencies of a project, or building it, runs its code by design.

Between does none of those things. That makes it one of the smaller risks when you look at unknown code, but not a safe way to examine a hostile repository. For that, use a separate machine or a virtual machine.

## Current limits

Between is accepted only for its maintainer's own repositories, on macOS. It has had no independent security audit and no public release. `--public` is an optional build for trying out before an independent review.

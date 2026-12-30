# Application browser checks

Run from the repository root after installing the pinned Playwright dependency and browser engines:

```sh
cargo build --locked --offline
npm --prefix tests/browser ci --ignore-scripts
npm --prefix tests/browser run unit
npm --prefix tests/browser test
npm --prefix tests/browser run review
npm --prefix tests/browser run shared
npm --prefix tests/browser run isolation
```

The unit suite exercises the embedded host script with test-owned DOM, event and fetch stand-ins. It checks state transitions, request validation, and response cancellation. The browser suite launches only the compiled Between, with its synthetic demo or a synthetic repository, in headless Chromium, Firefox, and WebKit, using new isolated contexts. It reports engine versions and named check outcomes without printing launch credentials, URLs, traces, or raw browser errors. Browser executables must be installed separately, for example using the pinned Playwright CLI.

The browser checks cover normal launch and repeated authorized reads, generation-bound manifest and on-demand file detail, keyboard and pointer selection, closed files that load only on request, a long diff in two pages (rows, focus and scroll position while it loads, an unavailable page and a malformed page), typed diff detail and text display, fragment removal, parent DOM isolation, absence of credentials from current documents, URLs and tested browser storage, host-mediated RPC, ordinary iframe reload revocation, host reload and replay denial, malformed launch, and session expiry or backend loss on the next viewer read. See [the M0 acceptance record](../M0_ACCEPTANCE.md) for results, evidence limits and the remaining navigation and transferable-port risks.

The demo has few files, so some checks answer `/api/rpc` with generated responses for the real host and viewer: a paged list of 2,000 files (keyboard, pointer, focus and scroll position, with timings reported for Chromium) and the unlisted state. The long diff uses the real backend for its complete path, and generated replies only for its unavailable and malformed pages. The backend paging is covered by the Rust HTTP tests.

`repository.mjs` creates Git repositories in new temporary folders, with hostile folder, branch and file names and contents. It runs `git` without global or system configuration, and gives Between a temporary home folder, so that the real personal ignore file is never read. The suite never opens another repository. It compares the committed changes in both modes and the staged changes. For the staged comparison, it then moves a branch, changes the index and files, and deletes objects: the display must stay the same, except that the closed file becomes unavailable, and a refresh fails without changing it. A separate check refreshes a staged comparison: new, changed and unstaged files, the focus and the earlier comparison while it runs, an index with conflicts and the next page after that failure, and an empty and an unlisted result. Another check compares the working copy: unstaged and new files, files ignored by the repository and by the user, files that change on disk before and after a refresh, a closed file that no longer matches, and a refresh that fails because the personal ignore file is unusable. Another check shows shortened lines: a changed line, a context line, normal lines and a line that imitates the label. The last check shows marks inside edited lines: the marked text of each row, the contrast, the underline in forced colors, and a block that lies across two pages. It compares line positions and widths with the same page after the mark elements are replaced by their text. Character positions may differ by less than one pixel, because text in several elements is rounded in another way.

Two checks start the viewer at 1,099 and 1,100 pixels and resize it afterwards. Another shows the side by side view: every kind of block, an added and a deleted file, blocks across two pages, row heights, no sideways scrolling at 1,100 and 1,280 pixels, the copied text of one side after a drag with the mouse, and the change of view with keyboard and pointer. A last one shows shortened lines side by side. Checks written for the unified view choose it first.

One check shows unchanged lines in both views: every button, the first and the last gap, both complete sides once all gaps are closed, the first visible row, the focus, copied text, a function name, the next page, a refresh and a narrow window. Only its unavailable reply is generated. Another one uses up the real rate limit and waits for its end, about 12 seconds in each engine. It checks that nothing is sent meanwhile, also after another file and a refresh.

Two checks show names from many scripts and names with hidden characters. Their names are put into the index by their bytes, so that the filesystem and Git do not compose them. They measure where each part of a path is drawn, and how wide repeated spaces are. A copy is checked without the clipboard of the computer: a `copy` event with its own receiver, or else the selected text.

The application suite runs one engine after another. `npm --prefix tests/browser test -- --engine=firefox` runs only one, so three terminals can run the three engines at the same time.

Use `npm --prefix tests/browser test -- --visual` to capture synthetic application states in fixed-size Chromium and compare immediate repeat captures. These ignored local images are review evidence. A stable versioned baseline harness remains future work. See the [frontend guide](../../frontend/README.md).

## Review suite

`review` tests `--review` with a synthetic repository: from a press on a line number to the report on standard output, in both views and with lines shown on request. It checks the exit codes, that standard output has nothing but the report, and that the version is that of `git hash-object --no-filters`. More checks: the keyboard, the question before a reload or a closed tab, an interruption, a session that ends while someone writes, a lost answer, the limits, 640 and 390 pixels of width, and a session without `--review`.

One check puts another script in the place of the viewer. It names lines that it never received, sends a comment text, tries to send feedback and repeats a choice 4,000 times.

It takes less than a minute for each engine. It accepts `--engine=`, `--only=` with the name of a check, and `--visual`, which keeps Chromium images in `test-results/us-073/`.

## Shared page suite

`shared` tests the page of `--public` without a tunnel: reloads, a second tab, the used link opened again, the back button, a request that still runs, the end of the session, a lost connection, a viewer that breaks a rule or looks for the key, and a browser without storage. With `--confirm`, it tests the question for the code: wrong and malformed codes, the last attempt, reloads, other tabs and browsers, a lost answer, a phone size and the keyboard. With `--review`, it tests that comments survive a reload, also one that is being written; a wrong, blocked or full storage; a denial after sending began; answers that are not from Between; an earlier token; a low window; and that the report is printed once and nothing stays in the browser. It takes about two minutes for each engine. It accepts `--engine=`, `--only=` with a part of the name of a check, and `--visual`, which keeps Chromium images in `test-results/us-074/`.

The suite first builds the tests of the crate with the `tunnel` feature. Three ignored tests, `serves_a_shared_page_to_a_browser`, `serves_a_page_that_asks_for_a_code` and `serves_a_review_to_a_browser`, serve the real session on `127.0.0.1`. The browser sends everything to a proxy in `shared.mjs`. It ends TLS for one synthetic address under `trycloudflare.com` and forwards the requests to the test that runs. So the page has a secure context, a public origin and real headers. The certificate is made with `openssl` for each run, and the browsers do not check it. The proxy refuses every other address, and the suite fails if there was one. Nothing goes to the internet.

Playwright turns off the memory that some browsers have for complete pages, so the events of such a page are made by the test. Chromium and Firefox also run one reload in a private window. Safari on a phone is not tested.

## Isolation suite

`isolation` runs script inside the real demo viewer and tries to send something out, reach the host or the backend, and keep using the message port. The engines run in parallel and take about 15 seconds. Every destination is a listener on `127.0.0.1`. Host names end in `.invalid`, and the browser is configured to map them to this machine.

A second page, without a policy or sandbox, makes the same attempts. It shows that the listener or log can see them in that engine.

| Result | Meaning |
| --- | --- |
| `PASS` | The control arrived and the viewer did not |
| `NOT OBSERVABLE` | The control did not arrive either, so nothing is known. Only the cases listed at the top of `isolation.mjs` may have this result. Any other silent control fails |
| `KNOWN OPEN` | The viewer still looks up a host name or opens a connection, without sending a request. The suite fails if this changes, so that the documents get updated |
| `FAIL` | Something arrived, a control stopped working, or a known result changed |

The suite uses regular browser profiles, and the full Chromium instead of its reduced headless version. Playwright's defaults hide `preconnect` and `dns-prefetch` in Chromium, and `preconnect` in Firefox. `npx playwright install` installs both versions of Chromium.

WebRTC looks for local network interfaces. On macOS, this can open a window that asks to allow network access. The suite does not need that permission. Leave the window alone or deny it.

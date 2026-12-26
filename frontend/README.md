# Viewer developer guide

The viewer uses Preact 11.3.0, TypeScript 5.9.3 and esbuild 0.27.2. The Preact dependency is bundled in the viewer only. The host and viewer share the runtime comparison validator without sharing authority or UI state. The embedded JavaScript includes the Preact MIT license. Rust embeds the generated `src/web/host.js`, `src/web/viewer.js` and `src/web/style.css`; Cargo builds require neither Node nor network access.

## Build and verification

Run from the repository root with Node and npm installed:

```sh
npm --prefix frontend ci --ignore-scripts --no-audit --no-fund
npm --prefix frontend run typecheck
npm --prefix frontend run build
npm --prefix frontend run check
npm --prefix frontend test
./scripts/verify.sh
npm --prefix tests/browser ci --ignore-scripts --no-audit --no-fund
npm --prefix tests/browser run unit
npm --prefix tests/browser test
```

The `check` script independently rebuilds assets in memory and compares exact bytes with the embedded files. Commit generated assets alongside their sources. The browser suite requires the pinned Playwright browsers to be installed separately. To generate initial local visual evidence, run `npm --prefix tests/browser test -- --visual`. It uses headless Chromium at 1280 × 720, device scale 1, light color scheme, and reduced motion. It saves text diff, binary detail, symlink detail and unavailable-backend captures in `test-results/us-017/`, and 2,000 file list and unlisted captures in `test-results/us-022/`, closed and opened file captures in `test-results/us-024/`, long diff captures in `test-results/us-029/`, a repository capture in `test-results/us-031/`, and captures of the `Refresh` button and of a failed refresh in `test-results/us-033/`, captures of unchanged lines in `test-results/us-041/`, a working copy capture in `test-results/us-034/`, a capture of shortened lines in `test-results/us-036/`, captures of marks inside lines, also in forced colors and across two pages, in `test-results/us-037/`, captures of the side by side view, long lines, a selection, and the unified view in `test-results/us-038/`, captures of tabs, backslashes, a hidden character, copied lines and the bar, also at 600 pixels, in `test-results/us-042/`, and captures of the headers, the facts of files, `Details` and the longest failure, each also at 600 pixels, in `test-results/us-043/`, and captures of the tree of files, a closed folder, the filter, the hidden list, hostile and deep names and forced colors, each also at 600 pixels, in `test-results/us-044/`, and captures of names in many scripts, right-to-left paths, hidden characters and the facts about names, each also at 600 pixels, in `test-results/us-045/`, after two identical immediate captures. These local images are review evidence; a versioned visual baseline and cross-machine repeatability require a separate stable environment and Lead approval.

## Contract and implementation notes

[docs/API.md](../docs/API.md) is the reference for the routes, RPC version 9, the limits and the message channel. These notes cover only how the backend and viewer implement it.

**Demo data.** `--demo` builds fixed captured entries before it issues a ticket, without reading a repository or any file. Demo A has 14 changed files, including an empty file, a shortened line and three closed files: a lockfile, a large table, whose diff has two pages, and a table above 4 MiB. Demo B is an empty comparison. Object IDs are synthetic. `frontend/test-fixture.json` is used only by the frontend unit tests.

**Repository data.** `src/transport/repository.rs` authorizes the layout and captures the comparison on a worker thread, before the listener and the ticket exist. An interruption cancels it. The session grants `session:read`, `diff:read` and `context:read`, and `diff:refresh` when one side is the staged changes or the working copy. The demo and repositories share the transport, the wire format and the viewer.

**Backend.** A file list and a detail are computed separately, by the same `DiffManifest` algorithms. A single permit limits active work, which runs outside the HTTP runtime. The session is checked again after the work and immediately before the response is returned, although bytes already in flight cannot be recalled. A capped writer counts the exact JSON size, so a reply is complete or an error, never cut. Page boundaries are computed with the longest request ID, so they do not depend on the current one. Every page of a diff computes the complete diff again, and for a closed file also reads and verifies its content again. The backend keeps nothing between two pages. Lockfile names are listed in `src/diff.rs`. A repository setting cannot change which files are closed.

**Shortened lines.** `cut_starts` compares the pairs of the complete hunk before a page is cut from it, and only pairs with a long line. The rest of a long line never leaves the backend.

**Marks inside a line.** `src/marks.ts` computes them in the viewer from the loaded rows. Within a complete block of deleted and added rows, it pairs similar lines in order and marks the tokens outside their longest common subsequence. A block is compared once, when a context row, the next hunk or the last page shows that it is complete. Only then do the pages with its rows get another marks object and render again. A token never ends inside a character as displayed: combining marks, emoji modifiers and flag pairs stay whole, so a mark element does not move text. Shortened rows, blocks above 4,096 deleted × added rows and lines below a similarity of 0.5 are not marked. The similarity is twice the length of the shared tokens over the length of all tokens of both lines, in UTF-16 code units and without white space, so shared punctuation counts for little. A changed middle above 65,536 token pairs is marked completely.

**Side by side.** `src/split.ts` places the loaded rows, with the pairs and marks of one `createMarker`. A block with both kinds puts each pair in one row and fills the other lines from the top. A block of one kind stays on its side, with empty cells on the other. Only the lines of an added or deleted file use the full width. Until a block is complete it fills both sides without pairs. The layout is kept in units: the context rows or whole-file rows of one page, and one block, so a new page renders only the formerly incomplete block again.

Both views share the row text. The first view is side by side from a width of 1,100 pixels when the viewer loads. The choice lasts as long as the page. Changing it keeps the first visible line and scrolls only the file detail. A drag that starts on one side sets `data-selecting` on the diff at pointerdown, and the style then keeps the other side out of the selection. An empty line of either view holds a `br` after any label, so that selected text keeps it.

**Line text.** `linePieces` in `src/contract.ts` splits a text at tabs and at the characters that are not shown as they are: controls, formatting marks including bidi overrides, and line and paragraph separators. A backslash is ordinary text. A tab stays a real tab, four columns wide, in a `.tab` element whose pseudo-element paints an arrow. Each other character of that set is written as `\u{…}` in a `.hidden-char` element with a dashed outline and the title `Hidden character U+…`, so the raw character never reaches the page, and the same characters typed in the code have no such look. Ordinary characters get no element, so a long line stays cheap. Marks are computed on the raw text and split the same way. Names of functions and the title use `displayText`, which doubles backslashes and writes out the set of characters of names, below.

## Names

`displayBytes` in `src/contract.ts` shows the bytes of a path or link target. Valid UTF-8 is shown as written, and nothing is normalized. Only what is shown changes: a file is identified by its bytes everywhere.

- A byte that is not part of valid UTF-8, including overlong forms, surrogates and values above U+10FFFF, is written as `\xNN`. Valid characters beside it stay.
- A backslash is doubled. A tab is `\t`.
- These are written as `\u{…}`: controls, formatting marks, line and paragraph separators, `Default_Ignorable_Code_Point`, every space other than U+0020, U+2800, and private and unassigned characters.
- In a path, a combining mark is also written out when it has no character to join: at the start of a part, after something written out, and after four other marks.
- `displayText`, for the title and the names of functions, writes out the same characters and has no rule for combining marks.

The classes come from the Unicode tables of the browser. An older engine writes a newer character out as unassigned, and engines can differ in which characters are marks or ignorable.

`src/path-text.tsx` puts each part of a shown path in an element with `unicode-bidi: isolate` and `direction: ltr`, in the heading, the tree, the facts and the link targets. Right-to-left names then keep the order of the parts and have their extension at the right. `title` and `aria-label` are single strings, so their order is that of the browser. A shortened right-to-left name loses the beginning of its reading order together with its extension.

Spaces keep their room wherever a name is shown: `white-space: pre` in the single lines of the tree and the heading, `break-spaces` in the facts and link targets, which wrap.

A copy of the whole heading gives the shown path, with written-out characters. A `copy` handler on the heading writes it as plain text, only when the selection is inside the heading and covers all of its text. Without it, the two boxes of folder and name would add a line break, or leave out a folder that has no room. Every other copy, also of a part of the heading, is the browser's own.

`src/facts.ts` adds two sentences: for a rename whose shown names are equal as NFC, and for a path where one run of letters and marks has Latin letters and also Cyrillic or Greek ones. This is not a complete detection of look-alikes.

**Copying.** Line numbers, signs, gap rows, function rows, ` CRLF`, ` No newline` and the label of a shortened line have `user-select: none`. The ellipses of a shortened line are selected, so that missing text is not hidden. A hidden character is copied as the visible `\u{…}`, on purpose.

**Headers.** The host bar is 32 pixels high. The header of the comparison is one row of 48 pixels with the title, the status, `Details` and the button. The title gives way and is shortened with an ellipsis, and complete in its `title`. The status is never cut and can use two lines. Up to a width of 900 pixels it has its own row, which keeps room for two lines, so that a longer message does not move the code. `Details` is a native `details` element, placed by the header, above the content and the bar (`z-index`). It holds the ID of the comparison, each scope with a few words, and the generation. It is not controlled by the view state, so it stays open or closed while the content changes.

**Facts of a file.** `src/facts.ts` states only what is notable: the old path of a rename, both modes of a changed mode or type, and the mode of an added or deleted file that is not a regular file. Without one there is no row. The complete new path is in the `title` of the file in the list and of the heading. The facts scroll away with the content. `metadataNote` says what is true of a change without a diff. The backend sends `metadata` for a changed type, without comparing content, and otherwise only when the object of the file is the same.

**The bar.** `.detail-bar` holds the kind of change, the path and, for a text diff, the view buttons. It is sticky at the top of the file detail, with the height `--bar-height`. The folder of a long path is shortened before its last part. `keepLine` and `showFunction` measure the lower edge of the bar. Below it, the content and its focusable elements have a `scroll-margin-top` of the same height. `scroll-padding-top` is not used, because Chromium and WebKit then move the file when a button of the bar is focused. A new focusable element below the bar must be matched by that rule. The labels of functions and rows of lines are focused only by the viewer, without scrolling.

**The list of files.** `src/file-tree.ts` builds the tree from the bytes of the paths and returns it as a flat array of rows. A path is split at the bytes `2f` that begin at an even position, and each part is shown with `displayBytes`. The complete path is shown with the same function, which treats each part alone, so both show the same text for a part. The tree only has a node for a row that is shown: a folder that holds only one folder never gets its own, so there are at most twice as many folders as files. Nothing is recursive, and the work grows with the total length of the paths. The order is the order received, and a folder is where its first file is. A renamed file is at its new path. `src/file-list.tsx` renders one `li` for each row, without nested lists, and indents up to 8 levels with classes. The paths are shown once for each list, and the tree is built again only for another list or filter.

The closed folders, the filter and the hidden list live in `src/viewer.tsx`, above the workspace that each new comparison creates again. They last as long as the page and are not stored. A folder is recognized by the bytes of its complete path, which for joined folders is the path of the deepest one. So when a refresh splits a closed row, such as `a/b`, into `a` and `b`, `b` stays closed and `a` is open. When a closed folder is joined into a longer row after a refresh, that row is open, and the folder is closed again if it comes back.

**Unchanged lines.** `src/diff/context.rs` computes the diff of the captured file again and gives lines only when the complete range is inside one gap. `src/session/allowance.rs` is the rate limit of a session. It is charged once, when the request has the worker and its generation is current, and before the diff is computed. A request that is denied before that costs nothing. A range that turns out not to be hidden has been charged, because the work was done.

The host accepts a request only for a gap of the detail that was read last, and both sides check that a reply has whole rows from the requested edge without a hole. The viewer keeps shown lines in `ShownDetail.context`, apart from the diff. `findGaps` in `src/context.ts` joins both for the display, so pages, counts, marks and the outline never see them. After a `wait`, the channel sends no `context:read` until the time is over, with a margin of 100 ms. This belongs to the session, so another file or a refresh does not end it.

**Refreshing.** The worker captures the same endpoints again, and replaces the comparison only when that is complete. Every reader error becomes one of four outcomes in `refresh_failure`, an exhaustive match in `repository_session/rpc.rs`, so a new error does not compile without a decision. A cancelled capture, a stale generation and every session error are denied. The connection limit is extended from 5 to 35 seconds only after the refresh is authorized and has the worker. When a lifetime ends or the process is interrupted, the cancellation flag stops the capture at its next check. A failed refresh does not renew the idle time.

**Loading a closed file.** The missing sides are read again within three seconds and discarded with the response. A Git object is read by its recorded ID. A working file is opened again under the checks of the capture, and its bytes must have the recorded ID. The size of a Git object is what its header declares until it is loaded.

**Host and viewer.** Both check the sequence of pages, of the list and of a diff, with the same code in `contract.ts`, but keep separate state. For a diff the host keeps only counters. The viewer keeps the rows. The host caps a response at 256 KiB before decoding it and rejects invalid UTF-8. Copying and parsing messages in the browser can allocate memory before these checks run.

**WebRTC.** `src/webrtc.ts` removes the WebRTC constructors and must stay the first import of `src/viewer.tsx`. The build fails if its code is not first in the bundle. If a constructor cannot be removed, the script stops before it creates a channel, and the host reports that the viewer did not start.

**Viewer behavior**

- The list groups the files by folder. Each row is 28 pixels high, and a name that does not fit is shortened with an ellipsis. A file shows its name, the label `Lockfile`, `Large file` or `Not loaded`, and the letter of its kind of change. Its `title` has the complete path, and its accessible name has the path, the kind of change and the label.
- A folder is a button with `aria-expanded`. All folders are open at first. A closed folder with the selected file has a dot, and its accessible name says so.
- `Filter files` keeps the files whose shown path contains the text, ignoring case and whether letters are composed or decomposed (both sides are compared as NFC, with Korean syllables then taken apart into their letters, so that an unfinished syllable finds the complete one), and the count says `N of M`. Folders are open during a filter and cannot be closed. `Escape` clears the field. The text is not sent anywhere, and the browser is asked not to complete or spell check it.
- The button `File list` at the start of the header hides and shows the list, and only is there when there is a list with files. The first visible line of the diff stays below the bar, also up to 640 pixels, where the list is above the code.
- The list has 22% of the width, at least 220 and at most 320 pixels. Up to 640 pixels it is above the code, and the count and the filter share one row of 40 pixels. The selected file, or its closed folder, is brought into view when the list appears: at the start, after a refresh and when it is shown again.
- It shows `Reading changed files… N of M` and displays the list only when complete. For an unlisted comparison it shows the total and the limits, and `Read again` stays available.
- It selects the first file that is not closed, if there is one. `Read again` returns an opened file to its closed description. A new generation resets the selection.
- With the scope `diff:refresh`, a `Refresh` button replaces `Read again`. The earlier comparison stays visible, and the button keeps the focus, until the new list is complete. The same path is then selected again: the new path first, then the old one. Otherwise the first file is selected by the rule above. An opened file returns to its closed description.
- After a failed refresh, the status says why. The files, the selection and the loaded rows stay, and `Show more` continues.
- While a detail loads, other selections are ignored. The buttons use `aria-disabled`, so the list keeps its focus and scroll position.
- A long diff shows its first page at once, and `Show more` adds one page for each click. The rows already shown, the focus and the scroll position stay. The focus moves to the file content when the button disappears. If a later page is unavailable, that state replaces the rows.
- Each gap has a row with the number of hidden lines and, with the scope `context:read`, its buttons. Up to 500 lines can be shown at once. The first visible row stays where it is, and a row of a gap counts as one: lines shown below it push the code down, and lines shown above it do not. When a button disappears, the focus moves to another one of its gap, or to the first new line. Another file or a refresh drops the shown lines.
- During a wait, every button to show lines uses `aria-disabled`, and each gap says how long the wait can last.
- A shortened line starts with a label in its own element, and an ellipsis in its own element marks each side with missing bytes. The label is part of the cell for screen readers. Repository text never creates these elements, so text that looks like a label stays text of the line. There is no button to load the rest.
- Paths and symlink targets are described under [Names](#names). Line text shows backslashes and tabs as they are, and writes out controls, bidi formatting marks and line separators. JSX text expressions render all of it, never HTML.

The title is the `text` of the comparison, which contains folder and revision names, so it is escaped with `displayText`, with doubled backslashes and `\t`.

Working copy changes, the open M0 and M1 acceptance conditions, and Windows and Linux verification remain pending.

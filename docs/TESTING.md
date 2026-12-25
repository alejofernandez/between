# Testing and verification

Between uses test-driven development for behavior and security-sensitive changes. Tests are evidence for the agreed requirements. They also help independent reviewers distinguish an implementation defect from a missing or incorrect requirement.

## Test-first workflow

Use the red, green, refactor cycle for observable behavior:

1. Write a focused test from the acceptance criteria. For a defect, reproduce the failure with a regression test before applying the fix.
2. Run the test and confirm it fails for the expected reason. A compilation error, unavailable server, or unrelated assertion failure does not demonstrate the missing behavior.
3. Implement the smallest complete change that satisfies the requirement. Run the test again and confirm that it passes.
4. Refactor if useful, then run the relevant broader verification suite.

For investigation tasks, define the question, expected outcome, and reproducible experiment before selecting an implementation. Initial setup, exploratory prototypes, and documentation-only changes may require other verification methods. Record why a test could not be written first when that occurs.

Where a regression test is added after a fix, demonstrate that the test fails against the original defect or with the relevant fix temporarily removed in an isolated worktree. Restore the correct implementation and confirm the test passes. Use this same technique when reviewing security-sensitive guards.

### Guard removal checks

Removing a guard and confirming that a test fails shows that the test covers it. Each removal needs a rebuild, so a long serial run is slow and can look stuck. US-026 removed about 60 guards one after another, at about 20 seconds each.

- Work in scratch copies, never in the worktree under review.
- Estimate the total before starting: the number of removals multiplied by the time of one. Run only the tests that can cover each guard, and the complete suite once at the end.
- Run up to three removals at the same time, each with its own source copy and `CARGO_TARGET_DIR`. Keep tests that measure time out of parallel runs.
- Write each result to a log as it completes, with a count such as `12/60`, so that progress is visible.
- Wait for the process to finish. Do not wait with a fixed `sleep`, or by searching for a process name.
- After a change, repeat only the removals that it affects.
- When no test fails, name the other guard that covers the case, or report the gap. Check that a failing test failed because of unsafe behavior, not because of an incidental assertion such as a call count.

## Verification layers

| Layer | What it verifies | Examples for Between |
| --- | --- | --- |
| Unit | Deterministic behavior of core components | Session state, timeout checks, capability decisions, validation, parsing |
| Integration | Real interfaces and component interaction | CLI launch and shutdown, HTTP authentication, concurrent ticket redemption, rejected requests |
| Browser behavior and security | Actual browser behavior, including the trust boundary | CSP enforcement, iframe opacity, credential isolation, forged messages, keyboard and focus behavior |
| Visual regression | Stability of a defined rendered state | Diff rows, file navigation, session status, empty and error states |
| Manual verification | Behavior requiring real platform interaction or human judgment | Default browser launch, native interactions, visual correctness and usability |

Use synthetic repositories and credentials. Map security tests to `SR-*` requirements and relevant threat IDs. Test denial and boundary cases alongside successful operations. Use a controllable clock for deterministic expiry tests and exercise shutdown through the real CLI process as well.

Run browser tests against the actual application build and its security headers. A response header assertion checks the policy text. Browser tests must also demonstrate its effects. When testing a denied network request, use a controlled local destination and verify that it receives no request. A mock proves only the behavior on the mocked side of a boundary, so exercise real components where possible.

M0 starts with unit, integration, and real-browser security tests. Run the agreed Chromium, Firefox, and WebKit matrix. Each browser run must use the exact application instance or build under test, with a unique loopback port and isolated browser context. Verify the expected instance before running tests and avoid reusing unrelated development servers.

## Visual regression testing

Establish a small visual regression harness with the first stable viewer UI. Preact is selected. Establish the initial visual harness as the synthetic viewer stabilizes. Authprint's approach informs this design, without making its framework or component environment a requirement for Between.

The harness should:

- render actual application components or surfaces with fixed synthetic fixtures, including failure states, and capture the relevant region;
- include supported visual modes and interactive states such as focus, selection, and hover where they affect the design;
- pin the browser, operating system, fonts, viewport, scale, and rendering settings;
- wait until rendering and fonts are ready, and control animation and other time-dependent details;
- measure repeatability across repeated captures and clean builds before choosing the comparison tolerance. Prefer exact pixel comparisons in a reproducible environment;
- keep approved reference images versioned and produce expected, actual, and difference images for failures;
- provide separate verification and explicit baseline-update commands. A missing reference must require review before it becomes an approved baseline.

An initial reference image requires visual inspection. A matching image demonstrates that the captured state has remained consistent, while visual correctness also requires an approved reference and meaningful fixtures.

Before updating baselines, predict which images should change. Inspect every actual change, including the difference image. Unexpected changes or an unexpected absence of changes require investigation. Report the expected and actual changed-baseline count in the handback. Baseline updates belong in the same reviewed change as the intentional visual change.

Use browser behavior assertions for gestures, keyboard interactions, accessibility state, and geometry. Visual comparisons complement these checks. If the visual harness uses isolated fixtures, also validate the equivalent state in the real application to catch differences in layout, styling, or browser isolation.

## Verification commands and evidence

As implementation begins, provide documented commands to validate the local worktree and integrated revision. Reuse these check implementations in CI where appropriate. The verification output should name each stage, report its result, and identify how to reproduce a failure. Clearly identify any separate browser or visual suites.

The implementation handback in the story commit message records the base commit, commands, results, red-to-green evidence, browser and build identity for browser checks, and any unverified acceptance criteria. A check that was not run must be marked explicitly. Independent local validation confirms the meaningful behavior in the committed worktree, and repeat verification on the integrated revision checks for integration regressions.

`./scripts/verify.sh` runs the Rust checks, including the replacement tests for repository files. `./scripts/containment.sh` runs separately, on macOS only. It captures each comparison type under a sandbox profile that denies network access, program execution, file writes and file reads outside the repository, apart from system libraries and the test program. Listing the directories above the repository stays allowed, because opening it needs them. The test first checks that the profile is active. It cannot run inside another sandbox, so `verify.sh` does not include it.

CI is a separate release or deployment gate. A successful local handback allows integration after lead review. Any release requires successful required CI checks for the exact revision being released. Keep local-only visual evidence distinct from the CI result until its environment is reproducible.

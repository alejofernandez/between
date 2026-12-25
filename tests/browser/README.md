# Synthetic application browser checks

Run from the repository root after installing the pinned Playwright dependency and browser engines:

```sh
cargo build --locked --offline
npm --prefix tests/browser ci --ignore-scripts
npm --prefix tests/browser run unit
npm --prefix tests/browser test
```

The unit suite exercises the embedded host script with test-owned DOM, event and fetch stand-ins. It checks state transitions, request validation, and response cancellation. The browser suite launches only the compiled Between synthetic demo in headless Chromium, Firefox, and WebKit, using new isolated contexts. It reports engine versions and named check outcomes without printing launch credentials, URLs, traces, or raw browser errors. Browser executables must be installed separately, for example using the pinned Playwright CLI.

The browser checks cover normal launch and repeated authorized reads, generation-bound manifest and on-demand file detail, keyboard and pointer selection, closed files that load only on request, a long diff in two pages (rows, focus and scroll position while it loads, an unavailable page and a malformed page), typed diff detail and text display, fragment removal, parent DOM isolation, absence of credentials from current documents, URLs and tested browser storage, host-mediated RPC, ordinary iframe reload revocation, host reload and replay denial, malformed launch, and session expiry or backend loss on the next viewer read. See [the M0 acceptance record](../M0_ACCEPTANCE.md) for results, evidence limits and the remaining navigation and transferable-port risks.

The demo has few files, so some checks answer `/api/rpc` with generated responses for the real host and viewer: a paged list of 2,000 files (keyboard, pointer, focus and scroll position, with timings reported for Chromium) and the unlisted state. The long diff uses the real backend for its complete path, and generated replies only for its unavailable and malformed pages. The backend paging is covered by the Rust HTTP tests.

Use `npm --prefix tests/browser test -- --visual` to capture 13 synthetic application states in fixed-size Chromium and compare immediate repeat captures. These ignored local images are review evidence. A stable versioned baseline harness remains future work. See the [frontend guide](../../frontend/README.md).

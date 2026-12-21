# Synthetic application browser checks

Run from the repository root after installing the pinned Playwright dependency and browser engines:

```sh
cargo build --locked --offline
npm --prefix tests/browser ci --ignore-scripts
npm --prefix tests/browser run unit
npm --prefix tests/browser test
```

The unit suite exercises the embedded host script with test-owned DOM, event and fetch stand-ins. It checks state transitions, request validation, and response cancellation. The browser suite launches only the compiled Between synthetic demo in headless Chromium, Firefox, and WebKit, using new isolated contexts. It reports engine versions and named check outcomes without printing launch credentials, URLs, traces, or raw browser errors. Browser executables must be installed separately, for example using the pinned Playwright CLI.

The browser checks cover normal launch, display, fragment removal, iframe sandbox and origin, host-mediated RPC, reload, malformed launch, and backend loss on the next viewer read. They do not measure every possible navigation-based disclosure or transfer of a message port. See ADR 0003 for the investigation limitations.

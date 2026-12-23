# Minimal frontend experiment

[SPIKE-003](../../docs/stories/SPIKE-003.md) compares vanilla TypeScript, Preact 11.3.0 and Lit 3.3.3 for the standalone Between viewer. The fixture is independent of the Rust application and contains only synthetic data. See [ADR 0016](../../docs/adr/0016-frontend-framework-investigation.md) for the decision and rationale.

## Reproduce

From this directory, with Node and npm installed:

```sh
npm ci --ignore-scripts --no-audit --no-fund
npm run typecheck
npm run build
npm run measure
```

Install the matching Playwright Chromium, Firefox and WebKit browsers separately if they are missing (`npx playwright install chromium firefox webkit`). Package and browser downloads are development setup steps. The measurement requires a local loopback listener. It closes the server and browser contexts after the checks.

The lockfile pins the dependencies. The recorded run used macOS arm64, Playwright 1.62.1, TypeScript 5.9.3 and esbuild 0.27.2. The browser measurement records the Node version and browser versions. [evidence.json](evidence.json) preserves the measured build results and all browser samples. Local reruns write results under the ignored `dist/` directory.

## Method

- One typed model supplies 96 changed files, a 32-row diff, a 4,096-row diff and a binary file. The large diff has 2,048 changed rows. All candidates share CSS and offer file selection and context visibility.
- Build each candidate as one minified ES2022 classic script with the same esbuild settings, including license comments. Count output bytes, gzip level 9, Brotli defaults and packages contributing bytes to the bundle. Count nonblank lines in each candidate's source, excluding the shared model and stylesheet. [esbuild API](https://esbuild.github.io/api/).
- Serve fixed fixture assets from a disposable loopback HTTP server. The viewer runs in an `allow-scripts` iframe with an opaque origin, deny-by-default CSP and exact local paths for its script and static stylesheet. The stylesheet allowance is a proposal for the application.
- Check the opaque origin, applied CSS, literal markup-like strings including CRLF, initial selection, binary view, keyboard selection and context toggling. Require the expected DOM and no observed page errors or CSP diagnostics in all three engines.
- For each engine and candidate, discard a warmup cycle and record five cycles. Each cycle selects the large file, hides context, shows context and selects the small file. Record elapsed time from a programmatic click to the expected DOM state and to the second animation frame. Keep the samples and medians.

## Limits

The fixture renders all visible rows without windowing. The times include DOM queries, event delivery and browser scheduling. Two animation frames provide a rough display-update proxy. Fixed test order, shared hardware, engine scheduling and small sample counts limit the comparison. Larger files, a real diff corpus, long sessions, accessibility and memory use need separate measurement.

The source uses typed synthetic data directly. Production input validation, authorizations, transport, generation changes, invalid encodings, cancellation and rendering budgets remain to be implemented or verified. The experiment covers ordinary browser behavior; M0 navigation and transferable-port risks remain open. No real repository contents or session credentials are used.

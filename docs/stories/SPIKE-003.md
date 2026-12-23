# SPIKE-003 — Minimal frontend comparison

Milestone: M2

Type: investigation

## Question

Which small frontend approach best supports Between's self-contained diff viewer under an opaque-origin iframe and strict CSP?

## Requirements and references

[M2 requirements](../M2_REQUIREMENTS.md) M2-03–M2-06. SR-15–SR-24, SR-31–SR-35, SR-37; T-04, T-05, T-09–T-11, T-13. [Architecture](../ARCHITECTURE.md), [M1 acceptance](../../tests/M1_ACCEPTANCE.md), [browser isolation evidence](../adr/0003-browser-isolation-spike.md).

## Experiment

Compare pinned Preact, vanilla TypeScript and Lit using equivalent synthetic diff data, file selection, context visibility, raw text display and a large file update. Use the same bundler settings, static CSS, viewport and browser test sequence. Measure minified JavaScript and compressed bytes, included packages, source complexity, and representative update latency. Verify ordinary rendering and interactions in isolated opaque iframe contexts with the existing deny-by-default CSP and a proposed exact-path allowance for a static stylesheet. Confirm that markup-like fixture strings remain text. Review source for runtime code generation, dynamic markup, external dependencies and a host-independent data boundary. Record toolchain, versions, fixture, commands, results, uncertainties and any failed or unavailable checks.

Use only a disposable synthetic experimental fixture. Development dependency installation is separate from application runtime. No real repository comparison, actual credentials, new production route or viewer modification. The ordinary rendering experiment does not repeat the previously blocked browser navigation or port-transfer checks or seek to establish general exfiltration resistance. MCP hosting remains future work; review the data boundary conceptually without weakening the standalone design. The Lead performs the investigation directly at the maintainer's request.

## Outcome

The Lead completed the [isolated experiment](../../experiments/frontend/README.md) directly at the maintainer’s request. Type checking and two builds passed. All 162 existing Rust tests and the four local Rust verification stages passed with loopback access enabled. The first restricted run could not initialize a loopback listener. All nine normal candidate/engine check groups passed on Chromium, Firefox and WebKit. [ADR 0016](../adr/0016-frontend-framework-investigation.md) records bundle sizes, performance observations, rendering behavior and limitations. The initial vanilla TypeScript recommendation was reconsidered with the maintainer, who selected Preact with TypeScript and esbuild to support future interactive UI state. Production code and runtime dependencies are untouched. Full browser isolation, real-data acceptance and rendering budgets remain open.

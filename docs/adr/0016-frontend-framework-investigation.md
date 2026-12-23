# 0016 — Minimal frontend investigation

Status: agreed. The maintainer selected Preact with TypeScript and esbuild for M2.

## Context

Between needs a small self-contained viewer with inert text rendering, navigation and explicit state. It runs in an opaque-origin iframe under a deny-by-default CSP. The host owns authentication and transport. See [M2 requirements](../M2_REQUIREMENTS.md) and [ADR 0003](0003-browser-isolation-spike.md).

## Evidence

The Lead compared the same [synthetic fixture](../../experiments/frontend/README.md) with three candidates on macOS arm64. Each build produced one minified classic JavaScript bundle, with no external module imports. The shared static CSS was 1,822 bytes (780 gzip, 631 Brotli).

| Candidate | JS bytes | Gzip | Brotli | Emitted runtime packages | Candidate source lines |
| --- | ---: | ---: | ---: | ---: | ---: |
| Vanilla TypeScript | 2,205 | 1,106 | 990 | 0 | 66 |
| Preact 11.3.0 | 15,208 | 6,426 | 5,847 | 1 | 49 |
| Lit 3.3.3 | 20,097 | 7,679 | 6,999 | 3 | 49 |

All nine candidate/engine combinations passed ordinary rendering and interaction checks in Chromium 151, Firefox 153 and WebKit 26.5. The viewer had an opaque origin, used the proposed exact-path static CSS allowance, and displayed the markup-like path and CRLF line as text. No page errors or CSP diagnostics were observed. Type checking and two builds passed with identical reported sizes.

Median time in milliseconds to observe the expected DOM after selecting the 4,096-row file / hiding context:

| Engine | Vanilla | Preact | Lit |
| --- | ---: | ---: | ---: |
| Chromium | 6.5 / 8.4 | 17.5 / 13.2 | 14.6 / 9.7 |
| Firefox | 13 / 13 | 21 / 32 | 24 / 24 |
| WebKit | 11 / 17 | 18 / 20 | 20 / 18 |

Vanilla had the shortest observed DOM update in these actions. Preact and Lit often reached two animation frames sooner when toggling context, particularly in WebKit. Lit also showed a 239 ms median DOM update when returning to the small file in WebKit. The timings are synthetic observations from five trials per action. [Full measurements and samples](../../experiments/frontend/evidence.json).

## Decision

Use Preact with TypeScript and esbuild for M2. After reviewing the initial vanilla TypeScript recommendation, the maintainer highlighted the future cost of implementing interactive features such as line comments. Preact provides component composition, hooks, and keyed rendering for stateful interactions, including file navigation, expanded sections and future inline discussion. The additional 5,320 gzip bytes in the fixture are acceptable for this benefit. Inline comments remain a future feature.

Vanilla TypeScript had zero runtime packages and the smallest bundle. Its prototype rebuilt detail rows on each selection or context change. Maintaining selection, focus and UI state as interactions grow would require more application-owned DOM update logic. Lit also supports reactive components, with a larger measured bundle and three emitted runtime packages.

Preact (MIT) has one emitted runtime package. Lit (BSD-3-Clause) uses static template markup internally, and Preact contains support for `dangerouslySetInnerHTML`. Use only text expressions for untrusted values and fixed styles and attributes. The bundle review found no direct `eval` or `new Function` calls. This limited review is insufficient for a general dependency security assessment. [Preact documentation](https://preactjs.com/guide/), [Lit template expressions](https://lit.dev/docs/templates/expressions/).

Keep the typed diff model, validation and host-mediated protocol independent of Preact. Measure rendering costs as the viewer grows, and keep the runtime dependency footprint small.

## Production adoption conditions

- Embed the built local script and static CSS in the Rust executable. Review the exact stylesheet route and CSP allowance before adoption. Keep the default policy restrictive and exclude inline styles, remote assets and dynamic code.
- Keep the data model and rendering independent of the standalone host. Obtain validated, bounded, generation-scoped data through the existing host-mediated contract. Keep session credentials and HTTP outside the viewer. MCP host integration is future work.
- Validate text representation, binary and metadata states, response limits, context size, rendering budgets, cancellation and incomplete results using synthetic application fixtures. Measure larger diffs and long-lived interaction before real-data release.
- The ordinary fixture checks demonstrate compatibility with the tested browser configuration. Full browser isolation acceptance, including navigation and transferable-port limitations, remains open. See [M0 acceptance](../../tests/M0_ACCEPTANCE.md) and [M1 acceptance](../../tests/M1_ACCEPTANCE.md). Real repository data remains gated on those acceptance conditions.

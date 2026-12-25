# 0031 — Browser isolation before real data

Status: protections implemented and tested with synthetic data on macOS. The maintainer accepted the remaining risk on 2026-12-25 (SR-37), only within the scope below.

## Question

Repository content is untrusted. Can it leave the machine, or gain more access, through the browser?

Every risk below first needs an attacker's script to run inside the viewer. Repository text alone is not enough: it is inserted as text only.

## Method

The Lead first reviewed the source and the evidence of [ADR 0003](0003-browser-isolation-spike.md), whose rerun had been blocked and omitted. The maintainer then allowed the checks. The Lead reran the experiment, and all 47 observations matched in each engine. No check was blocked. [US-030](../stories/US-030.md) added the protections and a repeatable suite against the real demo: `npm --prefix tests/browser run isolation`.

## Decision

- Both pages require Trusted Types and allow no policy, so the browser rejects a string used as markup or script.
- The viewer removes the WebRTC constructors before any other code runs. If one stays, it stops before creating a channel. The CSP `webrtc` directive is not used, because Chromium and WebKit do not recognize it.
- The viewer's own policy has `sandbox allow-scripts`, so it is also isolated when opened directly.
- Every response that Between builds has `X-DNS-Prefetch-Control: off`.

## Results

Chromium 151, Firefox 153 and WebKit 26.5, run by Playwright.

| Attempt from the viewer | Chromium | Firefox | WebKit |
| --- | --- | --- | --- |
| WebRTC over UDP | closed | closed | closed |
| WebRTC over TCP | closed | closed | not observable |
| `fetch`, image, script, `preload`, form, popup, top page | blocked | blocked | blocked |
| `prefetch` | blocked | blocked | not observable |
| Navigation to an outside address | **opens a connection**, no request | blocked | blocked |
| `dns-prefetch` | **looks up the name** | closed | not observable |
| `preconnect` | **opens a connection** | **opens a connection** | **opens a connection** |
| Backend, host DOM, storage | denied | denied | denied |
| Message port after the viewer navigates | no reply | no reply | no reply |

Before the change, WebRTC reached a local listener in all three engines.

## Remaining risk

A script inside the viewer can still make the browser look up a host name or open a connection. It cannot send a request that way, but the name itself can carry data to whoever controls that domain. Repeated names could carry more. We know no reliable way to stop this from the page. Replacing DOM functions is easy to get around.

An attacker would need all of these:

1. A bug in the browser, in Preact or in our renderer that turns repository text into running script, despite the text-only rendering, the script policy and Trusted Types.
2. A repository prepared for that bug, opened in Between.

The attacker could then read only the comparison that was opened, until the session ends.

## Acceptance

The maintainer accepted this risk for showing their own repositories in the viewer, limited to committed and staged changes on macOS. Later the same day they extended it to working copy changes, including new files that are not ignored. They were told that such files can hold content never meant to be committed. The acceptance does not cover other platforms, repositories from people they do not trust, or a public release. Each of those needs a new decision. Do not present Between as safe for hostile repositories.

## Limits

- Safari, Google Chrome, Linux and Windows were not tested.
- Playwright's defaults hide early connections and lookups. The suite uses regular profiles and full Chromium for that reason. The first measurements in US-030 did not, and missed three open paths.
- Whether the viewer and the host run in separate browser processes was not confirmed. Browser vulnerabilities are outside the [threat model](../THREAT_MODEL.md).
- `431` responses come from the HTTP library, without these headers.

## Sources

- [CSP `connect-src`](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Content-Security-Policy/connect-src), and the `webrtc` directive in [Firefox](https://bugzilla.mozilla.org/show_bug.cgi?id=1783489) and [WebKit](https://bugs.webkit.org/show_bug.cgi?id=255651)
- [Data Exfiltration in the Face of CSP](https://research.chalmers.se/en/publication/237715) and [X-DNS-Prefetch-Control](https://developer.mozilla.org/docs/Web/HTTP/Headers/X-DNS-Prefetch-Control)
- [Trusted Types support](https://caniuse.com/mdn-http_headers_content-security-policy_require-trusted-types-for)

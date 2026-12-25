# 0031 — Browser isolation review before real data

Status: proposed. The maintainer has not accepted the remaining risk. Real data stays out of the browser.

## Method and limits

The Lead reviewed the current host, viewer, response headers and renderer as source, the recorded results in [ADR 0003](0003-browser-isolation-spike.md), and public browser documentation. No isolation check was run. The maintainer had agreed to omit the blocked checks of SPIKE-001, and that agreement still holds. Statements about the current application marked "by design" come from reading the code, not from a test.

## Update: checks allowed and first measurements

The maintainer then lifted the omission for the experiment and the demo. The Lead reran the SPIKE-001 experiment: 47 of 47 observations matched in each of the three engines. No check was blocked. Measurements on the demo confirmed risk 6 in all three engines and risk 7 in Firefox, and found one more path, `preconnect` in WebKit. [US-030](../stories/US-030.md) has the results and changes the proposal below: it removes WebRTC in the viewer instead of using the `webrtc` directive.

## Question

Repository content is untrusted. Can it leave the machine, or gain more access, through the browser?

Every risk below first needs an attacker's script to run inside the viewer. Repository text alone is not enough.

## Findings

| # | Risk | Finding | Assessment |
| --- | --- | --- | --- |
| 1 | Repository text runs as script | By design, all values are inserted as text. Our code does not use `innerHTML`. Preact contains the code for it, but nothing calls it with data. The viewer policy allows one script file and no inline script or `eval`. Control and bidirectional characters are shown as escapes. | Well covered. It needs a bug in the browser, Preact or our renderer. |
| 2 | The viewer navigates to an outside address | The host policy permits only `/viewer` in the frame. In the experiment, no outside navigation reached the test destination, in three engines. | Covered in the experiment. Not tested in the application. |
| 3 | The viewer sends requests to Between itself | Still possible. By design the server rejects any address with a query and does not log requests. | No disclosure outside the machine. Acceptable. |
| 4 | The message port is handed to another page | The experiment added a second frame to receive it. By design the application has one frame, no popups, and closes ports sent to the host. | No useful recipient was found. Acceptable. |
| 5 | Requests in the moment before a navigation is detected | The port allows only the same reads of the same comparison. | No additional access. Acceptable. |
| 6 | WebRTC sends data out | **New.** `connect-src` does not cover WebRTC. The `webrtc` directive is specified, but support is missing or unconfirmed in the main browsers. Neither the experiment nor the application tests cover it. | Open. |
| 7 | DNS prefetch sends data out in host names | **New.** Published research describes this under a strict policy. The sources are from 2016 to 2018, so current behavior is unknown. It is not tested here. | Open. |
| 8 | The viewer and host share a browser process | A browser vulnerability could then reach the session token. Process separation of sandboxed frames was not confirmed for any engine. | Outside the threat model, which excludes browser vulnerabilities. |

A compromised viewer can read only the comparison that was authorized, until the session ends. It cannot read other files or change the repository through its operations.

## Proposal

1. Add small protections, each with a test:
   - `require-trusted-types-for 'script'` on both pages, so the browser itself rejects text used as markup. Documented for Chrome 83, Safari 26 and Firefox 148 and later. Confirm that Preact works with it.
   - `sandbox allow-scripts` in the viewer's own policy, so it is also isolated when opened directly.
   - `webrtc 'block'` and `X-DNS-Prefetch-Control: off`. Browsers that do not support them ignore them, so they reduce risks 6 and 7 without closing them.
2. If the maintainer lifts the omission, test risks 2 to 7 against `--demo` in the three engines, with synthetic data and destinations on this machine only.
3. Record what remains, and ask the maintainer to accept or reject it under SR-37.

The Lead's recommendation is to do steps 1 and 2 before deciding. If they show nothing worse, the remaining risk is reasonable for comparisons of the maintainer's own committed and staged changes on macOS. For repositories from strangers, risks 6 and 7 matter more.

## Sources

- [CSP `connect-src`](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Content-Security-Policy/connect-src), and the `webrtc` directive in [Firefox](https://bugzilla.mozilla.org/show_bug.cgi?id=1783489) and [WebKit](https://bugs.webkit.org/show_bug.cgi?id=255651)
- [Data Exfiltration in the Face of CSP](https://research.chalmers.se/en/publication/237715) and [X-DNS-Prefetch-Control](https://developer.mozilla.org/docs/Web/HTTP/Headers/X-DNS-Prefetch-Control)
- [Trusted Types support](https://caniuse.com/mdn-http_headers_content-security-policy_require-trusted-types-for)

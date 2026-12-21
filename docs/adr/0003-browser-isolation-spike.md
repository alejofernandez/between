# 0003 — Browser isolation and message channel

Status: investigation complete with limitations. Recommended M0 implementation direction. Production security verification remains pending.

## Context

The standalone design requires a single loopback HTTP listener, a trusted host holding credentials, and a viewer in an opaque-origin sandbox. SPIKE-001 investigated whether a dedicated browser message channel and strict CSP support that boundary.

## Evidence

The isolated [experimental fixture](../../experiments/browser-isolation/) was authored by the assigned Implementer agent and saved in commit `eb4f4c7`. The agent completed its browser run before an automated safety check stopped the handback. The Lead recovered and inspected the recorded results and reviewed the fixture as source text. The independent browser rerun was rejected by the automated approval review and was not performed. The maintainer agreed to omit blocked checks rather than repeat them.

The versioned [recorded evidence](../../experiments/browser-isolation/evidence.json) contains 47 checks and observations per engine. The run used Playwright 1.62.1 and Node 26.4.0 on macOS arm64.

| Browser engine | Version | Recorded passed observations |
| --- | --- | --- |
| Chromium | 151.0.7922.34 | 47/47 |
| Firefox | 153.0 | 47/47 |
| WebKit | 26.5 | 47/47 |

All three engines recorded the same named checks and statuses. Several checks intentionally observe limitations; a passing result does not mean every security property was achieved.

## Findings

- The tested opaque-origin viewers could not read the host's DOM or storage. The valid synthetic read succeeded and invalid operations, resources, and bootstrap attempts were denied in the tested scenarios.
- The tested strict viewer policy blocked ordinary connection and subresource requests to the controlled destinations. A deliberately weakened connection policy reached the test sink, demonstrating that the test could observe an allowed request.
- The tested navigation policies prevented navigation to the separate controlled external origin, but some navigation and allowlisted resource requests still reached the application's own loopback listener. CSP is insufficient to guarantee that a compromised viewer cannot make any request.
- A message port can be transferred to another context. The fixture denied further operations after explicit revocation, but revocation detected on iframe load did not eliminate the preceding navigation interval. Port possession does not prove that the original document still holds the port.

The fixture uses synthetic data and a simplified authentication mechanism. It is not the production ticket, session, authorization, or rate-limiting implementation. Its local network observer and browser request routing constrain the experiment. No claim is made about every possible browser exfiltration mechanism or every platform. WebKit automation results do not establish specific Safari compatibility.

## Recommended M0 direction

Continue with an opaque-origin sandbox, a restrictive route-specific CSP, and a dedicated `MessageChannel` as the implementation candidate. Keep the port's authority narrowly limited to the session's allowed operations and resources. Validate channel bootstrap and message state, revoke channels on detected lifecycle changes, and enforce the complete authorization policy at the backend for every operation. Do not rely on port identity or immediate navigation detection as a security guarantee.

Keep the host and server restricted to necessary local routes, avoid credential-bearing diagnostics, reject unexpected inputs and requests, and prohibit implicit external network access. Evaluate a build-approved self-contained script policy to reduce allowed resource request surfaces.

The remaining navigation and channel limitations must be considered in the real M0 application. The spike does not authorize exposing repository data or weakening the standalone security requirements. M0 completion still requires reviewed evidence against the production-like browser, session, and authorization boundaries, with any accepted residual limitation explicitly recorded.

## M0 application evidence

US-004 implemented the candidate with the viewer-created channel, versioned bootstrap, exact host origin and route-specific CSP. The Lead independently ran the five application smoke checks on Chromium, Firefox and WebKit in the reviewed worktree and integrated `main`. All checks passed in both runs. Nine host protocol unit tests also passed. See [US-004](../stories/US-004.md) for exact versions and results.

The smoke tests exercise the normal application, opaque iframe origin, reload and replay denial, and reporting backend loss. They leave the previous navigation and port-transfer limitations unresolved. Actual browser channel revocation and wider isolation evidence remain US-005 work.

US-005 extended the application tests to confirm that the opaque viewer cannot read the host DOM, credentials are absent from observed documents, URLs and persistent browser state, repeated reads remain host-mediated, and an ordinary iframe reload causes the host to remove the viewer. Session expiry is reported on the next viewer read. All nine application groups per engine passed on Chromium, Firefox and WebKit in the Implementer run and in both independent Lead runs. See the [M0 acceptance record](../../tests/M0_ACCEPTANCE.md).

The new results demonstrate revocation on detected ordinary reload. Port transfer and the interval before navigation detection remain limitations. The broader application navigation and request effects were not verified, and the prior blocked spike checks were not repeated. The Lead leaves full M0 security acceptance open until these limitations are reviewed with the maintainer. Synthetic repository investigations can proceed without exposing real data to the viewer.

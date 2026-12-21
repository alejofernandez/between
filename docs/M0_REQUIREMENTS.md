# M0 — Secure local foundation

Status: agreed functional baseline. Synthetic implementation and local verification delivered through US-005. Full milestone security acceptance remains open. See [the acceptance record](../tests/M0_ACCEPTANCE.md) and [STATUS.md](STATUS.md).

## Objective

Demonstrate the full local session and authorization flow using synthetic data. M0 provides an experimental foundation for the standalone viewer. Git access, real diff rendering, external services, and MCP integration belong to later milestones.

## Expected user journey

1. The user launches Between from the CLI with a predefined synthetic comparison.
2. Between establishes the resource scope, creates a single-use ticket, and starts one dynamic loopback listener. It prints a launch URL by default or opens the browser if `--open` is supplied.
3. The trusted host redeems the ticket and initializes the sandboxed viewer.
4. The viewer requests synthetic comparison data through the host. The backend checks the session, operation scope, and resource constraint.
5. The viewer displays the allowed data or a clear error. Termination or expiration revokes access.

## Functional requirements

| ID | Behavior | Acceptance criterion |
| --- | --- | --- |
| M0-01 | Launch and terminate the application from the CLI. | A single local process serves the UI on one dynamic loopback port and closes the listener on shutdown. |
| M0-02 | Establish one session per invocation. | A valid ticket creates exactly one active session. Replay and concurrent redemption cannot create a second session. |
| M0-03 | Configure ticket lifetime, session lifetime, and idle timeout via CLI options. | The backend applies each configured limit and rejects invalid values before issuing a ticket. |
| M0-04 | Define an immutable operation and resource policy before ticket issuance. | The permitted synthetic comparison can be read. An unauthorized comparison or operation is denied without access to its data. |
| M0-05 | Host the viewer in an opaque-origin sandbox. | The viewer can request allowed data through the host but cannot read host credentials or DOM. |
| M0-06 | Revoke access on expiration or termination. | Expired or revoked credentials fail. New protected data requests are denied. |
| M0-07 | Report failures and shutdown reasons to the user. | Expiry, denied operations, initialization failures, and controlled shutdown produce clear, credential-free messages. |
| M0-08 | Deliver a single-use launch URL. | The default invocation prints the URL once; `--open` launches the browser instead. Both paths establish the same authorized session and enforce ticket expiry and single use. |
| M0-09 | Display synthetic comparison data, session information, and permissions. | The minimal viewer displays the authorized synthetic comparison and a credential-free summary of the active session and its granted scopes. |

## Initial interface

Use a small static fixture containing two distinct synthetic comparisons. Authorize one comparison per session. A second fixture provides an explicit denial case.

The protocol needs only enough operations to verify the authorization model: reading the current session's permissions and reading the selected synthetic comparison. Requests for an unknown operation, an unauthorized comparison, or a manipulated resource identifier must fail. Exact method names and wire format remain technical choices.

The host and viewer can use plain HTML, CSS, and JavaScript for the security experiment. Frontend and Git library selection remain separate investigations.

## Agreed session lifecycle

| Setting | Default behavior |
| --- | --- |
| Ticket lifetime | 60 seconds |
| Unredeemed ticket expiration | Revoke the ticket and terminate the CLI process |
| Absolute session lifetime | 2 hours |
| Idle timeout | 15 minutes |
| Session activity | Successful authenticated and authorized viewer operations reset the idle timer. Background heartbeats, rejected requests and unauthenticated traffic do not. |
| Session recovery after refresh | Launch a new instance |
| Session expiration | Revoke the session and terminate the CLI process |
| CLI termination | Revoke the session and close the listener immediately. Report the shutdown cause on standard error. |

Ticket lifetime, absolute session lifetime, and idle timeout must be configurable through the CLI. The proposed option syntax and remaining validation details are in [CLI_REQUIREMENTS.md](CLI_REQUIREMENTS.md). The [capability model](CAPABILITY_MODEL.md) defines the proposed operation scopes and resource policy.

If the browser closes, allow the session to expire through inactivity or the absolute limit. Controlled termination must report the specific cause, such as `idle timeout` or `maximum session duration reached`, without exposing credentials.

## Security acceptance

| Test group | Threats | Related security requirements |
| --- | --- | --- |
| Loopback binding, host validation, cross-origin and DNS rebinding attempts | T-01, T-12 | SR-01, SR-10, SR-36 |
| Ticket expiry, replay, concurrent redemption, credential leakage | T-02, T-03 | SR-02–SR-09 |
| Authentication, operation allowlist, immutable scopes and resource boundaries | T-06 | SR-10–SR-14 |
| Unrelated windows, forged messages, iframe navigation or replacement, and channel revocation | T-04, T-05 | SR-15–SR-19 |
| CSP, injection, network requests and navigation-based disclosure | T-09, T-10 | SR-20–SR-24, SR-37 |
| Oversized and malformed requests, cancellation | T-11 | SR-31–SR-32 |

Use [the threat model](THREAT_MODEL.md) and [security requirements](SECURITY_REQUIREMENTS.md) as the full security baseline. Repository-specific tests belong to M1 and M2. Each M0 test must record its result and any limitation. A failed isolation experiment must be resolved or reviewed before calling M0 complete.

Follow the [test-first workflow](TESTING.md), including real-browser verification of security boundaries. Capture visual baselines when the viewer design becomes stable.

## Browser compatibility and open investigations

Run the M0 browser security tests against Chromium, Firefox, and WebKit. Record the browser engine, version, platform, results, and limitations. Verify launch URL delivery, including credential exposure through output capture, terminal history, agent transcripts, and browser launch behavior.

US-003 defines the timeout ranges and minimal HTTP contract. SPIKE-001 used Playwright for browser automation. US-004 defines the first application host and viewer policies. US-005 completes the integrated verification and records remaining limitations.

The browser isolation spike and application tests provide complementary evidence. [ADR 0003](adr/0003-browser-isolation-spike.md) records the remaining navigation and transferable-port limitations. The application matrix confirms ordinary reload detection and tested DOM and credential isolation, while broader browser effects still need review before exposing real repository data. The actual default-browser opener also remains a manual check.

# SPIKE-001 — Investigate browser isolation and message channel

Milestone: M0

Type: investigation

## Goal

Determine whether a trusted browser host and opaque-origin viewer can communicate safely through a dedicated `MessageChannel` while sharing one loopback HTTP listener and enforcing strict CSP. Establish a reproducible security test approach before building the production application.

## Requirements and references

- [M0 requirements](../M0_REQUIREMENTS.md), M0-05 and browser compatibility.
- [Security requirements](../SECURITY_REQUIREMENTS.md), SR-15–SR-24, SR-36, SR-37.
- [Threat model](../THREAT_MODEL.md), T-04, T-05, T-09, T-10, T-12.
- [Architecture](../ARCHITECTURE.md), UI isolation proposal.
- [Testing and verification](../TESTING.md).

## Dependencies

Committed documentation baseline and explicit assignment by the Lead.

## Acceptance criteria

- A minimal reproducible fixture serves the trusted host and sandboxed viewer on one loopback listener. The viewer communicates through the proposed channel and receives only synthetic response data.
- Verify access to host DOM, credentials, and storage is isolated. Document actual browser behavior for opaque origins and any limitation.
- Test channel bootstrap, forged messages, unrelated windows, iframe navigation or replacement, transferred ports, repeated initialization, and channel revocation. Include a positive operation request alongside denial cases.
- Exercise actual CSP and sandbox effects, including attempts to fetch loopback and controlled local destinations, load subresources, submit forms, navigate, open windows, or create workers and child frames. Record which paths are blocked, allowed, or unverified. Locate any navigation-based exfiltration path rather than assuming CSP prevents it.
- Run the browser experiments in Chromium, Firefox, and WebKit. Record the engine version, platform, configuration, commands, results, and reproducibility limits.
- Recommend a channel and security-header configuration or explain why the current proposal is insufficient. Supply evidence for an ADR and identify any changes needed in the M0 requirements or threat model.

## Scope and implementation context

Use a small disposable fixture and synthetic credentials only. Keep the investigative code isolated from the future production application. Test against controlled local destinations. Select the smallest appropriate browser automation tooling for the experiment and document why. The experiment may use a minimal local HTTP fixture to exercise production-like headers without selecting the final Rust HTTP stack.

Git integration, real source data, remote access, a production frontend framework, and MCP integration are outside this investigation. Compatibility with a future host-mediated protocol is a design constraint; third-party host security is a separate investigation.

## Verification

- Define the expected behavior and denial cases before implementation. Demonstrate that meaningful guards detect a deliberately weakened fixture where practical.
- Provide a reproducible command or short set of commands and an evidence matrix for all three agreed browser engines. Use isolated browser contexts and a known local server instance.
- Inspect browser behavior, console and network observations as appropriate, including receipt at a controlled local destination for attempted exfiltration. A header or exception alone is insufficient evidence of absence of network requests.
- Report every acceptance item as passed, failed, or not run. A negative result can be a valid investigation outcome if supported by evidence and limitations.

## Outcome

Investigation recovered and integrated at `eb4f4c7`. The complete recorded browser evidence was recovered after the agent's safety stop. Chromium, Firefox, and WebKit each recorded 47 passing observations, including checks whose purpose was to identify limitations. The Lead inspected the fixture and recorded results. The independent browser rerun was rejected by automated approval review and was intentionally not repeated. The maintainer accepted omission of blocked checks. See [ADR 0003](../adr/0003-browser-isolation-spike.md) for results, review limitations, and the recommended M0 direction. No production security guarantee is established by this investigation.

# 0002 — Local session lifecycle

Status: agreed. Transport-independent implementation and local core tests are complete in US-002. US-014 reuses the lifecycle for internal repository sessions. Full browser security acceptance and repository wire integration remain pending.

## Decision

A local CLI invocation issues one opaque, single-use ticket. Redemption creates a separate memory-only opaque session credential. Session authorization stays server-side and immutable. The default CLI launch prints a single-use URL. `--open` opens the browser instead.

The configurable defaults are a 60-second ticket lifetime, a two-hour absolute session lifetime, and a 15-minute idle timeout. Successful authorized viewer operations reset the idle timer. Unredeemed ticket expiry, session expiry, or user termination shuts down the instance. Controlled shutdown reports its specific cause.

## Security and verification

The initial launch URL is a bearer credential and may be exposed by terminal or agent output capture. Deliver it once through the chosen mechanism and never include it in diagnostics. Test expiry, replay, concurrent redemption, credential isolation, authorization, shutdown, and browser behavior as defined in the [M0 requirements](../M0_REQUIREMENTS.md).

## Core implementation

US-002 uses a synchronized in-memory state machine, fixed-size opaque credentials generated with `getrandom` 0.3.4, and fixed-size credential comparison through `subtle` 2.6.1. The dispatcher checks the immutable policy and renews inactivity only after a successful operation. Local tests verify core lifecycle, concurrency, denial, and invocation isolation. The dependency versions are locked and tested using Rust 1.85 on macOS. This evidence does not establish transport security, memory erasure, or whole-process side-channel guarantees. See [US-002](../stories/US-002.md) for the handback and verification outcome.

US-014 extracts the shared private lifecycle and uses a separate owner lock for repository work. Expiration and revocation set a terminal cancellation flag, and the repository dispatcher rechecks session validity before delivering an outcome. See [ADR 0014](0014-repository-session-authorization.md) for verification and remaining transport work.

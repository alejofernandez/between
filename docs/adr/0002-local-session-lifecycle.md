# 0002 — Local session lifecycle

Status: agreed. Implementation and verification are pending M0.

## Decision

A local CLI invocation issues one opaque, single-use ticket. Redemption creates a separate memory-only opaque session credential. Session authorization stays server-side and immutable. The default CLI launch prints a single-use URL. `--open` opens the browser instead.

The configurable defaults are a 60-second ticket lifetime, a two-hour absolute session lifetime, and a 15-minute idle timeout. Successful authorized viewer operations reset the idle timer. Unredeemed ticket expiry, session expiry, or user termination shuts down the instance. Controlled shutdown reports its specific cause.

## Security and verification

The initial launch URL is a bearer credential and may be exposed by terminal or agent output capture. Deliver it once through the chosen mechanism and never include it in diagnostics. Test expiry, replay, concurrent redemption, credential isolation, authorization, shutdown, and browser behavior as defined in the [M0 requirements](../M0_REQUIREMENTS.md).

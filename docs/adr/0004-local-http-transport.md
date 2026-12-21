# 0004 — Local HTTP transport

Status: implemented for M0. Browser integration is locally tested. Release verification remains pending.

## Decision

Use Hyper HTTP/1 with Tokio for the single dynamic IPv4 loopback listener. Use Serde for typed JSON requests and responses. The HTTP transport validates requests and delegates authorization to the existing session core. This avoids implementing an HTTP parser and keeps transport concerns outside the authorization model.

Use a small versioned internal RPC envelope as defined in [US-003](../stories/US-003.md). JSON-RPC and MCP compatibility remain future design work.

## Initial limits and dependencies

- 32 active connections and 32 request headers per connection.
- 16 KiB request header and body budgets, with a five-second connection deadline.
- HTTP/1.1 only, without persistent connections or upgrades.
- Locked Hyper 1.13.1, Tokio 1.55.0, hyper-util 0.1.22, http-body-util 0.1.5, Serde 1.0.230 and serde_json 1.0.157. Dependency features are limited to the required server, runtime, body and JSON functions. The implementation uses Rust 1.85.

These are prototype limits. Revisit them when real comparison data is introduced.

## Security considerations

Every application response carries no-store, no-referrer and nosniff headers. The host and viewer documents use deny-by-default, route-specific CSP introduced in US-004. Hyper may generate generic protocol errors and interim responses before application routing, so application headers are not guaranteed on those responses. Protected responses pass through the application response builder.

Local synthetic process tests exercise the transport, input limits and shutdown. Refer to the story outcome for the reviewed evidence. US-004 adds application smoke and host protocol verification. Actual default browser launch and wider viewer isolation still require separate verification.

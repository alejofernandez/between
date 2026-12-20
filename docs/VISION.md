# Vision

## Purpose

Between helps a developer understand how a code change was implemented before acting on it.

The first use case is reviewing work produced by a coding agent. The developer already knows the requested behavior, but wants to understand the technical approach before merging or requesting changes. A second use case is inspecting the changes between a working and a failing release during an investigation.

The initial product is a local diff viewer with an explicit security model. Better change comprehension, headless use, and integrations may follow after the security foundation works.

## Agreed direction

- The project name is **Between**.
- The implementation will be written in **Rust** and released under the **MIT license**.
- The first distribution will be a self-contained local CLI executable.
- The CLI provides a single-use URL for a selected comparison and can open the browser on request.
- Security is a product requirement, not a later hardening task.
- Repository content is untrusted input, even when it comes from the user's machine.
- Authorization belongs in the core, so future interfaces can share the same policy.
- AI integrations are optional and use a user's existing agent or chosen provider.

## Product principles

1. **Understand before acting.** Show evidence that helps a person decide whether to accept, change, or investigate an implementation.
2. **Local by default.** The initial product requires no hosted service and sends no repository data to an external network.
3. **Deny by default.** Each session receives only its explicit operations and resource boundaries.
4. **Read without running.** Never execute repository code, hooks, filters, helpers, or commands as part of inspection.
5. **Treat rendering as hostile-input handling.** File names, source text, diffs, metadata, and binary data may be malicious.
6. **Prefer small, inspectable components.** Minimize dependencies and the trusted code that handles credentials or repository access.
7. **Make claims testable.** Describe limitations and keep proposed controls separate from verified behavior.

## Initial non-goals

The first version is not:

- a Git client for editing, committing, merging, or pushing;
- a code execution environment;
- an AI review or correctness engine;
- a public or remotely accessible web service;
- a replacement for operating-system isolation; or
- a guarantee that a change is safe, correct, or free of malicious content.

## Future possibilities

These are not initial commitments:

- a headless interface for agents and automation;
- an MCP App using the same viewer and authorization core;
- access through an authenticated tunnel;
- structured change-comprehension features; and
- optional capabilities defined through the requirements process.

MCP and tunneled access add different hosts, identities, networks, and data exposure. Each needs a separate threat-model extension before implementation.

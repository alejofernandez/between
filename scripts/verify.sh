#!/bin/sh
set -eu

cd "$(CDPATH='' cd "$(dirname "$0")/.." && pwd)"

run_stage() {
    stage=$1
    shift

    printf '\n[verify] %s: %s\n' "$stage" "$*"
    if "$@"; then
        printf '[verify] PASS: %s\n' "$stage"
    else
        status=$?
        printf '[verify] FAIL: %s (exit %s)\n' "$stage" "$status" >&2
        printf 'From the repository root, fix the diagnostic and retry: %s\n' "$*" >&2
        exit "$status"
    fi
}

run_stage 'Format' cargo fmt --check
run_stage 'Clippy' cargo clippy --locked --offline --all-targets -- -D warnings
run_stage 'Test' cargo test --locked --offline
# The optional `--public`. No test creates a tunnel.
run_stage 'Clippy with tunnel' cargo clippy --locked --offline --all-targets --features tunnel -- -D warnings
run_stage 'Test with tunnel' cargo test --locked --offline --features tunnel
run_stage 'Build' cargo build --locked --offline

printf '\n[verify] All Rust checks passed. Browser experiments are separate and have not been run.\n'

#!/bin/sh
# Capture synthetic repositories while macOS denies everything outside them. Only
# comparisons with the working copy may also read the personal ignore file.
set -eu

cd "$(CDPATH='' cd "$(dirname "$0")/.." && pwd)"

if [ "$(uname -s)" != Darwin ] || [ ! -x /usr/bin/sandbox-exec ]; then
    printf '[containment] NOT RUN: this check needs macOS and /usr/bin/sandbox-exec\n' >&2
    exit 1
fi

test=repository::reader::tests::containment::sandbox::captures_need_nothing_outside_the_repository
if output=$(cargo test --locked --offline --lib -- --ignored --exact "$test" --nocapture 2>&1); then
    status=0
else
    status=$?
fi
printf '%s\n' "$output"

# A renamed test would match nothing, which cargo reports as success.
case $output in
    *'test result: ok. 1 passed'*) ;;
    *) [ "$status" -ne 0 ] || status=1 ;;
esac
if [ "$status" -ne 0 ]; then
    printf '[containment] FAIL (exit %s). If this shell is already in a sandbox, run it outside.\n' "$status" >&2
    exit "$status"
fi
printf '[containment] PASS\n'

#!/usr/bin/env bash
# Checks the server: rustfmt, clippy with warnings as errors, and the tests
# on the engines given as arguments (default: sqlite mysql postgres). MySQL
# and Postgres need the test containers from README.md.
set -euo pipefail
cd "$(dirname "$0")/.."
[ $# -gt 0 ] || set -- sqlite mysql postgres

cargo fmt --check
cargo clippy --all-targets -- -D warnings
for engine in "$@"; do
    echo "== cargo test on $engine"
    MONICA_TEST_DB=$engine cargo test --quiet
done

#!/usr/bin/env bash
# Builds the OpenZeppelin RWA fixtures and copies the wasm to fixtures/wasm,
# where the contract tests load them with `contractimport!`.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
STELLAR="${STELLAR_BIN:-stellar}"
cd "$ROOT/fixtures/oz-rwa"
"$STELLAR" contract build
cp target/wasm32v1-none/release/clawmark_fixture_rwa_*.wasm "$ROOT/fixtures/wasm/"
ls -l "$ROOT/fixtures/wasm"

#!/usr/bin/env bash
# Checks that the contracts on testnet still match deployments/testnet.json.
# Read-only: it simulates view calls and needs no secret keys.
#
#   scripts/verify-deployment.sh [deployments/testnet.json]
#
# Needs the Stellar CLI and jq. Exits 1 if anything differs.
set -uo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
FILE="${1:-$ROOT/deployments/testnet.json}"
STELLAR="${STELLAR_BIN:-stellar}"
NETWORK="$(jq -r .network "$FILE")"

QUEUE="$(jq -r .contracts.redemption_queue "$FILE")"
REGISTRY="$(jq -r .contracts.control_registry "$FILE")"
# Any funded account can be the simulation source. The operator's address is public.
SOURCE="$(jq -r .accounts.operator "$FILE")"

failures=0
ok()   { printf '  ok    %s\n' "$1"; }
fail() { printf '  FAIL  %s\n' "$1"; failures=$((failures + 1)); }

view() { # view <contract> <function> [args...]
  local id="$1"; shift
  "$STELLAR" contract invoke --id "$id" --source-account "$SOURCE" --network "$NETWORK" --send=no -- "$@" 2>/dev/null
}

expect() { # expect <label> <expected> <actual>
  if [ "$2" = "$3" ]; then ok "$1"; else fail "$1: expected $2, got ${3:-nothing}"; fi
}

echo "Redemption queue $QUEUE"
expect "admin is the recorded queue admin" "\"$(jq -r .accounts.queue_admin "$FILE")\"" "$(view "$QUEUE" admin)"
expect "operator is enabled" "true" "$(view "$QUEUE" is_operator --who "$(jq -r .accounts.operator "$FILE")")"

registered="$(view "$QUEUE" assets | jq -c 'sort' 2>/dev/null)"
want="$(jq -c '[.assets[] | (.sac // .token)] | sort' "$FILE")"
expect "registered assets are the recorded assets" "$want" "$registered"

for name in $(jq -r '.assets | keys[]' "$FILE"); do
  asset="$(jq -r ".assets[\"$name\"] | (.sac // .token)" "$FILE")"
  config="$(view "$QUEUE" asset_config --asset "$asset")"
  expect "$name: policy hash matches the deployment file" \
    "$(jq -r ".assets[\"$name\"].policy_hash" "$FILE")" "$(echo "$config" | jq -r .policy.policy_hash 2>/dev/null)"
  expect "$name: policy file hashes to the same value" \
    "$(jq -r ".assets[\"$name\"].policy_hash" "$FILE")" \
    "$(shasum -a 256 "$ROOT/$(jq -r ".assets[\"$name\"].policy_file" "$FILE")" | cut -d' ' -f1)"
  expect "$name: accepting requests" "true" "$(echo "$config" | jq -r .enabled 2>/dev/null)"
done

echo "Control registry $REGISTRY"
next="$(view "$REGISTRY" next_id)"
if [[ "$next" =~ ^\"?[0-9]+\"?$ ]]; then ok "reachable, next run id $next"; else fail "next_id did not answer: ${next:-nothing}"; fi

echo
if [ "$failures" -eq 0 ]; then echo "Deployment matches $FILE"; else echo "$failures check(s) failed"; exit 1; fi

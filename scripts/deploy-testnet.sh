#!/usr/bin/env bash
# Deploys Clawmark to the Stellar testnet and writes deployments/testnet.json.
#
# What it sets up:
#   1. Funded testnet identities, all prefixed `clawmark-`.
#   2. CMUSD, a classic test asset whose issuer has AUTH_REQUIRED,
#      AUTH_REVOCABLE and AUTH_CLAWBACK_ENABLED set, and its Stellar Asset
#      Contract (SAC).
#   3. CMFUND, an OpenZeppelin RWA test token, with its compliance contract
#      and allowlist identity verifier (fixtures/oz-rwa).
#   4. The redemption queue (both assets registered) and the control registry.
#
# Needs Stellar CLI 30+ on PATH (or in STELLAR_BIN) and `jq`.
# Safe to re-run identity creation; contract deploys always create new ones.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
STELLAR="${STELLAR_BIN:-stellar}"
NET="--network testnet"
OUT="$ROOT/deployments/testnet.json"

say() { printf '\n==> %s\n' "$*"; }
addr() { "$STELLAR" keys address "$1"; }

# ---------------------------------------------------------------- identities
IDS=(deployer issuer admin operator attester holder-1 holder-2 test-holder)
say "Identities"
for id in "${IDS[@]}"; do
  name="clawmark-$id"
  if ! "$STELLAR" keys address "$name" >/dev/null 2>&1; then
    "$STELLAR" keys generate "$name" $NET --fund
  else
    # Fund again if the account does not exist yet (friendbot is idempotent
    # per account: it refuses accounts that already exist).
    "$STELLAR" keys fund "$name" $NET >/dev/null 2>&1 || true
  fi
  printf '  %-22s %s\n' "$name" "$(addr "$name")"
done

# Every Clawmark key must belong to Clawmark alone. Refuse to deploy if any
# clawmark-* address is also used by another identity in the keystore, or if
# two clawmark-* identities share an address.
say "Checking that Clawmark keys are not shared"
mine=$(for id in "${IDS[@]}"; do addr "clawmark-$id"; done | sort)
others=$("$STELLAR" keys ls | grep -v '^clawmark-' | while read -r n; do
  "$STELLAR" keys address "$n" 2>/dev/null || true; done | sort -u)
shared=$(comm -12 <(echo "$mine" | sort -u) <(echo "$others"))
dupes=$(echo "$mine" | uniq -d)
if [ -n "$shared" ] || [ -n "$dupes" ]; then
  echo "Refusing to deploy: shared or duplicate keys:" >&2
  echo "$shared $dupes" >&2
  exit 1
fi
echo "  ok: ${#IDS[@]} keys, none shared with other identities"

ISSUER=$(addr clawmark-issuer)
ADMIN=$(addr clawmark-admin)
OPERATOR=$(addr clawmark-operator)
ATTESTER=$(addr clawmark-attester)
H1=$(addr clawmark-holder-1)
H2=$(addr clawmark-holder-2)
TH=$(addr clawmark-test-holder)

# ------------------------------------------------------- CMUSD classic asset
say "CMUSD issuer flags: AUTH_REQUIRED, AUTH_REVOCABLE, AUTH_CLAWBACK_ENABLED"
"$STELLAR" tx new set-options --source clawmark-issuer $NET \
  --set-required --set-revocable --set-clawback-enabled

CMUSD="CMUSD:$ISSUER"
say "Stellar Asset Contract for $CMUSD"
CMUSD_SAC=$("$STELLAR" contract asset deploy --asset "$CMUSD" --source clawmark-deployer $NET 2>/dev/null \
  || "$STELLAR" contract id asset --asset "$CMUSD" $NET)
echo "  $CMUSD_SAC"

say "Trustlines for holders (created after the clawback flag, so they are clawback-enabled)"
for h in holder-1 holder-2 test-holder; do
  "$STELLAR" tx new change-trust --source "clawmark-$h" $NET --line "$CMUSD"
  "$STELLAR" tx new set-trustline-flags --source clawmark-issuer $NET \
    --trustor "$(addr clawmark-$h)" --asset "$CMUSD" --set-authorize
done

# ------------------------------------------------------- build and upload wasm
say "Building contracts"
(cd "$ROOT" && "$STELLAR" contract build >/dev/null)
(cd "$ROOT/fixtures/oz-rwa" && "$STELLAR" contract build >/dev/null)
WASM="$ROOT/target/wasm32v1-none/release"
FWASM="$ROOT/fixtures/oz-rwa/target/wasm32v1-none/release"

deploy() { # deploy <wasm> [-- constructor args...]
  local wasm="$1"; shift
  "$STELLAR" contract deploy --wasm "$wasm" --source clawmark-deployer $NET "$@"
}

# ------------------------------------------------------- OpenZeppelin RWA stack
say "CMFUND: compliance, identity verifier, token"
COMPLIANCE=$(deploy "$FWASM/clawmark_fixture_rwa_compliance.wasm" -- --admin "$ADMIN")
VERIFIER=$(deploy "$FWASM/clawmark_fixture_rwa_verifier.wasm" -- --admin "$ADMIN")
CMFUND=$(deploy "$FWASM/clawmark_fixture_rwa_token.wasm" -- \
  --name "Clawmark Test Fund" --symbol CMFUND --decimals 7 \
  --admin "$ADMIN" --manager "$OPERATOR" \
  --compliance "$COMPLIANCE" --identity_verifier "$VERIFIER")
echo "  compliance $COMPLIANCE"
echo "  verifier   $VERIFIER"
echo "  token      $CMFUND"
"$STELLAR" contract invoke --id "$COMPLIANCE" --source clawmark-admin $NET -- \
  bind_token --token "$CMFUND" --operator "$ADMIN" >/dev/null

# ------------------------------------------------------- Clawmark contracts
say "Redemption queue and control registry"
QUEUE=$(deploy "$WASM/clawmark_redemption_queue.wasm" -- --admin "$ADMIN")
REGISTRY=$(deploy "$WASM/clawmark_control_registry.wasm")
echo "  queue    $QUEUE"
echo "  registry $REGISTRY"

invoke_admin() { "$STELLAR" contract invoke --id "$QUEUE" --source clawmark-admin $NET -- "$@" >/dev/null; }
invoke_admin set_operator --operator "$OPERATOR" --enabled true

CMUSD_HASH=$(shasum -a 256 "$ROOT/deployments/policies/CMUSD.md" | cut -d' ' -f1)
CMFUND_HASH=$(shasum -a 256 "$ROOT/deployments/policies/CMFUND.md" | cut -d' ' -f1)

# Policy numbers match deployments/policies/*.md.
invoke_admin register_asset --asset "$CMUSD_SAC" --kind '"StellarAsset"' --policy "{
  \"ack_window_secs\": 14400, \"settle_window_secs\": 86400, \"fee_bps\": 10,
  \"min_amount\": \"100000000\", \"policy_hash\": \"$CMUSD_HASH\" }"
invoke_admin register_asset --asset "$CMFUND" --kind '"OzRwa"' --policy "{
  \"ack_window_secs\": 86400, \"settle_window_secs\": 259200, \"fee_bps\": 25,
  \"min_amount\": \"10000000\", \"policy_hash\": \"$CMFUND_HASH\" }"

# ------------------------------------------------------- let the queue hold escrow
say "Authorize the queue to hold CMUSD (AUTH_REQUIRED applies to contracts too)"
"$STELLAR" contract invoke --id "$CMUSD_SAC" --source clawmark-issuer $NET -- \
  set_authorized --id "$QUEUE" --authorize true >/dev/null

say "Allowlist holders and the queue on CMFUND; give the queue the burner role"
for a in "$H1" "$H2" "$TH" "$QUEUE"; do
  "$STELLAR" contract invoke --id "$VERIFIER" --source clawmark-admin $NET -- \
    set_allowed --account "$a" --allowed true >/dev/null
done
"$STELLAR" contract invoke --id "$CMFUND" --source clawmark-admin $NET -- \
  grant_role --account "$QUEUE" --role burner --caller "$ADMIN" >/dev/null

# ------------------------------------------------------- record
say "Writing $OUT"
jq -n \
  --arg network "testnet" \
  --arg passphrase "Test SDF Network ; September 2015" \
  --arg rpc "https://soroban-testnet.stellar.org" \
  --arg queue "$QUEUE" --arg registry "$REGISTRY" \
  --arg cmusd_code "CMUSD" --arg cmusd_issuer "$ISSUER" --arg cmusd_sac "$CMUSD_SAC" \
  --arg cmusd_hash "$CMUSD_HASH" \
  --arg cmfund "$CMFUND" --arg compliance "$COMPLIANCE" --arg verifier "$VERIFIER" \
  --arg cmfund_hash "$CMFUND_HASH" \
  --arg admin "$ADMIN" --arg operator "$OPERATOR" --arg attester "$ATTESTER" \
  --arg h1 "$H1" --arg h2 "$H2" --arg th "$TH" \
  --arg deployed_at "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
  '{
    network: $network, network_passphrase: $passphrase, rpc_url: $rpc, deployed_at: $deployed_at,
    contracts: { redemption_queue: $queue, control_registry: $registry },
    assets: {
      CMUSD: { kind: "StellarAsset", code: $cmusd_code, issuer: $cmusd_issuer, sac: $cmusd_sac,
               policy_file: "deployments/policies/CMUSD.md", policy_hash: $cmusd_hash },
      CMFUND: { kind: "OzRwa", token: $cmfund, compliance: $compliance, identity_verifier: $verifier,
                policy_file: "deployments/policies/CMFUND.md", policy_hash: $cmfund_hash }
    },
    accounts: { queue_admin: $admin, operator: $operator, attester: $attester,
                holders: [$h1, $h2], control_test_holder: $th }
  }' > "$OUT"
cat "$OUT"

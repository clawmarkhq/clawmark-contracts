# Calling the contracts with the Stellar CLI

Worked examples for every public call, against the testnet deployment in [deployments/testnet.json](../deployments/testnet.json). Replace the identities (`--source-account`) with your own: the holder, operator, admin and attester are different accounts with different powers.

```bash
export NET="--network testnet"
export QUEUE=CBE6LJIYLTZMVPOKQW2EXFLEKOYHXE3NMPWPCSH6QWYT7YP2MZV6EYTR
export REGISTRY=CAVG2HPDRPMEVT2VN7U3OAA75SIZWNG3RP723RPR5PWL567XRR6UAXY3
export CMUSD=CAI2L5F4CTKGRNBUNIKIUOU4YESGRRR7RILVIE4YXVKLR3AQAQ3ZJZOI   # classic asset, via its SAC
export CMFUND=CACWZ5PLTGCSUHUZTSZ6MC3LUZAF6ZUGX3TP7APKK3XKWFAGZBIUBFSU  # OpenZeppelin RWA token
```

Amounts are base units with 7 decimals: `10000000` is 1 token. Hashes are 64 hex characters. `rail` and `reason` are short symbols (`a-z`, `0-9`, `_`, up to 32 characters).

Add `--send=no` to any call to simulate it without submitting. The read-only views below need no signature, so they simulate by default.

## Reading the queue

```bash
stellar contract invoke --id $QUEUE --source-account <any-identity> $NET -- assets
stellar contract invoke --id $QUEUE --source-account <any-identity> $NET -- asset_config --asset $CMUSD
stellar contract invoke --id $QUEUE --source-account <any-identity> $NET -- stats --asset $CMUSD
stellar contract invoke --id $QUEUE --source-account <any-identity> $NET -- get_request --id 6
```

`stats` returns the counters the public redemption-times page is built from: requested, settled, rejected, cancelled, reclaimed, seized, breached, escrowed, settled_amount, total_settle_secs and max_settle_secs.

## As a holder

```bash
# Ask to redeem 100 CMUSD. Tokens move into escrow. payout_ref is the SHA-256
# of your payout details; keep the originals and give them to the issuer off chain.
stellar contract invoke --id $QUEUE --source-account <holder> $NET -- request \
  --holder <holder G... address> --asset $CMUSD --amount 1000000000 \
  --payout_ref $(printf 'my bank details' | shasum -a 256 | cut -d' ' -f1)

# Change your mind before the issuer accepts.
stellar contract invoke --id $QUEUE --source-account <holder> $NET -- cancel \
  --holder <holder G... address> --id 7

# The issuer did not answer by the acknowledgement deadline: take the tokens back.
stellar contract invoke --id $QUEUE --source-account <holder> $NET -- reclaim \
  --holder <holder G... address> --id 7
```

The request id is in the `redemption_requested` event and the call's return value. Errors come back as `Error(Contract, #N)`; see [events.md](events.md#errors) for the codes.

## As an operator

```bash
stellar contract invoke --id $QUEUE --source-account <operator> $NET -- accept --operator <operator G...> --id 7

stellar contract invoke --id $QUEUE --source-account <operator> $NET -- reject \
  --operator <operator G...> --id 7 --reason kyc_failed

# After paying the holder off chain. Burns the escrow and records the hash of your payment reference.
stellar contract invoke --id $QUEUE --source-account <operator> $NET -- settle \
  --operator <operator G...> --id 7 --rail wire \
  --cash_ref_hash $(printf 'bank ref 12345' | shasum -a 256 | cut -d' ' -f1)
```

For CMUSD the queue's own balance must be authorized by the issuer (AUTH_REQUIRED). For CMFUND the queue must hold the token's `burner` role. The deploy script sets both up.

## As anyone

```bash
# After the settle deadline, make a missed deadline a public record. Moves no tokens.
stellar contract invoke --id $QUEUE --source-account <any-identity> $NET -- flag_overdue --id 7
```

## As the queue admin

```bash
stellar contract invoke --id $QUEUE --source-account <admin> $NET -- set_operator --operator <G...> --enabled true
stellar contract invoke --id $QUEUE --source-account <admin> $NET -- set_asset_enabled --asset $CMUSD --enabled false

# Close an open request under a lawful order. Burns the escrow; order_hash is the SHA-256 of the order.
stellar contract invoke --id $QUEUE --source-account <admin> $NET -- seize --id 7 --order_hash <64 hex>
```

`register_asset`, `update_policy` and `transfer_admin` take structured arguments; run `... -- update_policy --help` to see the shape the CLI expects. `transfer_admin` needs both the old and the new admin to sign.

## Control registry

```bash
# Classic asset: freeze, unfreeze and seize against a test holder. Needs the
# attester and the asset issuer to authorize, so the issuer's key must be able to sign.
stellar contract invoke --id $REGISTRY --source-account <attester> $NET -- run_sac_test \
  --attester <attester G...> --asset $CMUSD --holder <test holder G...> --amount 10000000

# OpenZeppelin RWA token: the operator needs the token's manager and burner roles.
stellar contract invoke --id $REGISTRY --source-account <attester> $NET -- run_rwa_test \
  --attester <attester G...> --asset $CMFUND --holder <test holder G...> --operator <operator G...> --amount 10000000

# Anchor the hash of a signed evidence pack (once per run, attester only).
stellar contract invoke --id $REGISTRY --source-account <attester> $NET -- attach_evidence \
  --id 2 --evidence_hash <64 hex> --evidence_uri https://example.com/evidence/<hash>.json

stellar contract invoke --id $REGISTRY --source-account <any-identity> $NET -- latest_run --asset $CMUSD
stellar contract invoke --id $REGISTRY --source-account <any-identity> $NET -- run_count --asset $CMUSD
stellar contract invoke --id $REGISTRY --source-account <any-identity> $NET -- get_run --id 2
```

A control that does not work (for example clawback on an asset without AUTH_CLAWBACK_ENABLED) does not revert the run: it is recorded as a failed step, which is the point of the test.

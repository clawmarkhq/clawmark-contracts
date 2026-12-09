# clawmark-contracts

Soroban contracts for **Clawmark**, an open-source issuer control and redemption desk for regulated assets on Stellar.

Stablecoin and tokenized-fund issuers have to answer two questions:

1. **Can you freeze and claw back tokens when a lawful order requires it?** The US GENIUS Act requires the technical ability to seize, freeze or burn payment stablecoins, and MiCA and other regimes have similar rules. At Meridian 2026, U.S. Bank put it as: *"Can we prove freeze and clawback on this network to our own compliance staff?"*
2. **How long does redemption take, and who carries the wait?** GENIUS and MiCA both require a published redemption policy with timing and fees. RedStone asked at Meridian: *"How long does redemption take when the cash leg is offchain, and who carries the wait?"* About 10,000 accounts redeemed over $2B on Stellar in 2025, and the median redemption took more than a day ([source](https://stellar.org/blog/foundation-news/meridian-2026-institutional-briefing)).

This repo holds two contracts that answer those questions on chain:

| Contract | What it does |
| --- | --- |
| [`redemption-queue`](contracts/redemption-queue) | The holder escrows tokens with a redemption request. Deadlines for the issuer's response and settlement are fixed from a published policy. The issuer burns the escrow and posts a hash of the off-chain cash payment reference. Late requests are flagged in public. |
| [`control-registry`](contracts/control-registry) | Runs freeze, unfreeze and seize against a test holder in **one transaction**. After each step it reads the token's state back, then records the checked result on chain. |

Both contracts work with **classic Stellar assets** (through their Stellar Asset Contract) and with **OpenZeppelin [stellar-contracts](https://github.com/OpenZeppelin/stellar-contracts) RWA tokens**.

The rest of Clawmark lives in [clawmark-backend](https://github.com/clawmarkhq/clawmark-backend) (control-test runner, evidence packs, issuer monitor, approvals, REST API) and [clawmark-frontend](https://github.com/clawmarkhq/clawmark-frontend) (issuer console and public redemption-times page).

Reserve attestation and proof of reserves are out of scope.

## Testnet deployment

Deployed on the Stellar **testnet** (Protocol 30) on 2026-12-05. The full record is in [`deployments/testnet.json`](deployments/testnet.json).

| What | Address |
| --- | --- |
| Redemption queue | [`CBE6LJIYLTZMVPOKQW2EXFLEKOYHXE3NMPWPCSH6QWYT7YP2MZV6EYTR`](https://stellar.expert/explorer/testnet/contract/CBE6LJIYLTZMVPOKQW2EXFLEKOYHXE3NMPWPCSH6QWYT7YP2MZV6EYTR) |
| Control registry | [`CAVG2HPDRPMEVT2VN7U3OAA75SIZWNG3RP723RPR5PWL567XRR6UAXY3`](https://stellar.expert/explorer/testnet/contract/CAVG2HPDRPMEVT2VN7U3OAA75SIZWNG3RP723RPR5PWL567XRR6UAXY3) |
| CMUSD (classic test asset) SAC | [`CAI2L5F4CTKGRNBUNIKIUOU4YESGRRR7RILVIE4YXVKLR3AQAQ3ZJZOI`](https://stellar.expert/explorer/testnet/contract/CAI2L5F4CTKGRNBUNIKIUOU4YESGRRR7RILVIE4YXVKLR3AQAQ3ZJZOI) |
| CMUSD issuer | `GDLTMYBU2VYL6XYYJOSXHYVQ43F4GJVEGUF7U6QRPFOIUZPRZAADKK63` |
| CMFUND (OpenZeppelin RWA test token) | [`CACWZ5PLTGCSUHUZTSZ6MC3LUZAF6ZUGX3TP7APKK3XKWFAGZBIUBFSU`](https://stellar.expert/explorer/testnet/contract/CACWZ5PLTGCSUHUZTSZ6MC3LUZAF6ZUGX3TP7APKK3XKWFAGZBIUBFSU) |
| CMFUND compliance (fixture) | `CAE3AKJNZZF467EXZ7IR56KAKP4PNLU7VH45WALN43JI3CZ4TEQKGTLB` |
| CMFUND identity verifier (fixture) | `CAWDGKZCSMO6GKWON6PPQWVXWGMJBOTZHT54NF3THFUD2AHY25CHT3OO` |

**CMUSD and CMFUND are test assets with no value.** They exist to exercise the contracts: the cash references recorded for them are test references, and no real money moves. Their redemption policies are in [`deployments/policies`](deployments/policies), and each file's SHA-256 is the `policy_hash` registered on chain.

The first control run on testnet, [`fa8b918a…54ae5`](https://stellar.expert/explorer/testnet/tx/fa8b918ad5772ba6bdfa79ef39cac94c86b45ade72950131fae23ee401354ae5), froze, unfroze and clawed back 1 CMUSD from the test holder. That one transaction emitted the SAC's CAP-67 `set_authorized` and `clawback` events, and the registry recorded `passed: true`.

## Redemption queue

```text
 request ──► Requested ──accept──► Accepted ──settle──► Settled   (escrow burned)
               │  │                  │
               │  ├─cancel (holder)  └─reject──────────► Rejected  (escrow refunded)
               │  └─reclaim (holder, after ack deadline) ► Reclaimed
               └─reject ─────────────────────────────────► Rejected
 seize (admin, lawful order) from Requested/Accepted ────► Seized   (escrow burned)
 flag_overdue (anyone, after settle deadline): marks the request breached
```

- **Policy on chain.** `register_asset` stores the policy for an asset: ack window, settle window, fee in basis points, minimum amount and the SHA-256 of the written policy. `update_policy` affects only new requests, because deadlines are fixed when a request is made.
- **Holder protections.** A holder can `cancel` until the issuer accepts. If the issuer misses the ack deadline, the holder can `reclaim` the escrow. Anyone can call `flag_overdue` once the settle deadline passes, which puts the breach on record. The tokens stay in escrow, since the cash may already be on its way.
- **Settlement.** `settle` burns the escrowed tokens and stores `cash_ref_hash`, the SHA-256 of the bank payment reference (UETR, IMAD, ACH trace), plus the rail (`wire`, `sepa`, …). The plain reference stays with the issuer, who can show it to an auditor; the auditor checks it against the hash. Bank details never go on chain: the holder's `payout_ref` is an opaque reference to records the issuer keeps.
- **Lawful orders.** `seize` (admin only) burns the escrow of an open request and records the hash of the order.
- **Stats.** `stats(asset)` returns running totals that update in the same transaction as each state change: counts per outcome, breaches, amount escrowed, amount settled, total and maximum settle time.
- **No upgrade function.** Nobody can change the deadline rules under an open request.

### Roles

- `admin`: registers assets, sets policies and operators, seizes. `transfer_admin` needs signatures from both the old and the new admin.
- `operator`: accepts, rejects and settles.
- `holder`: requests, cancels, reclaims.

### Events

The first topic of every event is the event name. Events about an asset carry the asset as the second topic and the holder as the third. To follow one asset, filter on `[*, <asset>]`.

`redemption_requested`, `redemption_accepted`, `redemption_settled`, `redemption_rejected`, `redemption_cancelled`, `redemption_reclaimed`, `redemption_seized`, `redemption_overdue`, `asset_registered`, `policy_updated`, `asset_enabled`, `operator_set`, `admin_transferred`.

## Control registry

`run_sac_test(attester, asset, holder, amount)` and `run_rwa_test(attester, asset, holder, operator, amount)` each run three steps:

1. **Freeze.** SAC: `set_authorized(holder, false)`. RWA: `set_address_frozen(holder, true, operator)`. Then check that the token reports the holder frozen.
2. **Unfreeze.** The reverse, then check again.
3. **Seize.** SAC: `clawback(holder, amount)`. RWA: `burn(holder, amount, operator)`. Then check that the balance fell by exactly `amount`.

Each token call uses a `try_` variant. If a control fails, for example because the issuer never set `AUTH_CLAWBACK_ENABLED`, the run is stored with that step marked failed and the token's error code. A failed control leaves a record instead of no trace.

**Who must sign:** the attester, plus the token's own authority. For a SAC that is the admin, which the registry reads from the SAC itself. For an RWA token it is the `operator`. The authority's signature fixes the holder and amount. The registry has no admin and no privileges of its own, so nobody can create records for an asset without its issuer.

`attach_evidence(id, hash, uri)` lets the run's attester attach the SHA-256 of the signed evidence pack produced by clawmark-backend, once.

## Compatibility notes

**Classic assets (SAC).** Every classic asset has a Stellar Asset Contract. Deploy it once with `stellar contract asset deploy`.

- If the issuer has `AUTH_REQUIRED` set, a contract can only hold the asset after the SAC admin calls `set_authorized(<queue>, true)` ([SAC source](https://github.com/stellar/rs-soroban-env/blob/main/soroban-env-host/src/builtin_contracts/stellar_asset_contract/balance.rs)).
- Freezing needs `AUTH_REVOCABLE`. Clawback needs `AUTH_CLAWBACK_ENABLED` on the issuer, and the holder's trustline must have been created after that flag was set.
- Since Protocol 23 ([CAP-67](https://github.com/stellar/stellar-protocol/blob/master/core/cap-0067.md)), classic `SetTrustLineFlags` and `Clawback` operations emit the same `set_authorized` / `clawback` events as the SAC, so one event stream covers both paths.

**OpenZeppelin RWA tokens** (`stellar-tokens` v0.8.0):

- RWA tokens only deliver to addresses that pass the token's identity check, so the issuer must register the queue with its identity verifier.
- RWA tokens replace SEP-41 `burn` with `burn(user, amount, operator)`. The issuer must grant the queue whichever role the token puts on `burn`. In the fixture that role is `burner`, kept separate from `manager` so the queue gets only the power it needs. The queue only ever burns its own escrow.
- For control runs, the operator needs the roles the token puts on `set_address_frozen` and `burn`.

## Docs

- [Redemption lifecycle](docs/redemption-lifecycle.md): statuses, deadlines and who can call what
- [Event and error reference](docs/events.md)
- [Calling the contracts with the Stellar CLI](docs/cli-examples.md)
- [Storage layout](docs/storage-layout.md): what is stored where and how long it lives
- [Threat model](docs/threat-model.md): what is guaranteed, what is trusted, what is only published

## Layout

```text
crates/token-iface/      AssetKind and the OpenZeppelin RWA client interface, shared by both contracts
contracts/redemption-queue/
contracts/control-registry/
fixtures/oz-rwa/         Test fixtures built on OpenZeppelin stellar-contracts v0.8.0 (soroban-sdk 28):
                         an RWA token, a compliance contract with no modules, and an allowlist
                         identity verifier (stands in for OpenZeppelin's claim-based KYC stack)
fixtures/wasm/           Built fixture wasm, loaded by the tests
deployments/             testnet.json and the test assets' redemption policies
scripts/                 build-fixtures.sh, deploy-testnet.sh
```

The fixtures are a separate Cargo workspace because OpenZeppelin v0.8.0 pins soroban-sdk 28. The Clawmark contracts use soroban-sdk 30 and call tokens only through their public interfaces, so the SDK a token was built with doesn't matter.

## Build and test

You need Rust with the `wasm32v1-none` target and [Stellar CLI](https://github.com/stellar/stellar-cli) 30.0.1 or later.

```bash
./scripts/build-fixtures.sh   # only needed after changing fixtures/oz-rwa
cargo test                    # 45 tests, against a real SAC and the OpenZeppelin RWA fixture
stellar contract build        # writes target/wasm32v1-none/release/*.wasm
```

## Check the deployment

```bash
scripts/verify-deployment.sh   # read-only; no secret keys needed
```

Compares the live testnet contracts with `deployments/testnet.json`: the queue admin, the operator, the registered assets, each policy hash (against the chain and against the policy file), and that the registry answers. Exits 1 if anything differs.

## Deploy

```bash
./scripts/deploy-testnet.sh
```

The script creates and funds `clawmark-*` CLI identities. It refuses to run if any of their addresses is shared with another identity in the keystore. It then issues CMUSD with the regulated issuer flags, deploys its SAC, the RWA fixture stack, the queue and the registry, wires up roles and authorizations, and writes `deployments/testnet.json`.

## Security status

These contracts have not been audited. Treat the testnet deployment as a demonstration.

## License

MIT

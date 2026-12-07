# Event reference

All events are published with `#[contractevent]`. The struct name in snake_case is the first topic. Fields marked topic are the next topics, in the order shown; every other field is in the event data, a map keyed by field name. Amounts are `i128` base units (7 decimals for CMUSD and CMFUND). Times are ledger timestamps in Unix seconds.

## Redemption queue

| Event | Topics after the name | Data | Emitted by |
| --- | --- | --- | --- |
| `redemption_requested` | asset, holder | id, amount, ack_deadline, settle_deadline | `request` |
| `redemption_accepted` | asset, holder | id, operator | `accept` |
| `redemption_settled` | asset, holder | id, amount, operator, cash_ref_hash, rail, settle_secs, breached | `settle` |
| `redemption_rejected` | asset, holder | id, amount, operator, reason | `reject` |
| `redemption_cancelled` | asset, holder | id, amount | `cancel` |
| `redemption_reclaimed` | asset, holder | id, amount | `reclaim` |
| `redemption_seized` | asset, holder | id, amount, order_hash | `seize` |
| `redemption_overdue` | asset, holder | id, settle_deadline, flagged_at | `flag_overdue` |
| `asset_registered` | asset | kind, policy | `register_asset` |
| `policy_updated` | asset | policy | `update_policy` |
| `asset_enabled` | asset | enabled | `set_asset_enabled` |
| `operator_set` | operator | enabled | `set_operator` |
| `admin_transferred` | none | previous, admin | `transfer_admin` |

`settle_secs` is the time from request to settlement. `breached` is true if settlement came after the settle deadline. `cash_ref_hash` is the SHA-256 of the off-chain payment reference; the reference itself is never on chain.

## Control registry

| Event | Topics after the name | Emitted by |
| --- | --- | --- |
| `control_run_recorded` | asset, holder (data: id, passed, authorizer, attester, steps) | `run_sac_test`, `run_rwa_test` |
| `evidence_attached` | asset (data: id, evidence_hash, evidence_uri) | `attach_evidence` |

## Errors

The queue panics with a `QueueError` code, which clients see as `Error(Contract, #N)`.

| Code | Name | Meaning |
| --- | --- | --- |
| 1 | NotOperator | Caller is not a queue operator |
| 2 | AssetNotRegistered | The asset has no policy in this queue |
| 3 | AssetAlreadyRegistered | `register_asset` called twice for one asset |
| 4 | AssetDisabled | New requests are paused for this asset |
| 5 | AmountBelowMinimum | Below the policy's `min_amount` |
| 6 | InvalidPolicy | Policy windows or fee out of range |
| 7 | RequestNotFound | No request with that id |
| 8 | InvalidStatus | The request is not in a status this call allows |
| 9 | NotHolder | Caller is not the request's holder |
| 10 | AckWindowOpen | `reclaim` before the acknowledgement deadline |
| 11 | NotOverdue | `flag_overdue` before the settle deadline |
| 12 | AlreadyFlagged | The request was already flagged overdue |

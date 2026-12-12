# Storage layout

What each contract keeps on chain, where, and how long it lives. Types are in `types.rs` of each contract; keys are in the `DataKey` enum of `storage.rs` (queue) and `lib.rs` (registry).

Soroban has three kinds of storage. Both contracts use **instance** (a few values tied to the contract, loaded on every call) and **persistent** (one ledger entry per key). Neither uses temporary storage. Every entry has a time-to-live (TTL) counted in ledgers, about 5 seconds each. Both contracts use the same numbers: when fewer than 29 days are left, extend to 30.

## Redemption queue

| Key | Kind | Value | TTL extended when |
| --- | --- | --- | --- |
| `Admin` | instance | admin address | constructor, `request` |
| `NextId` | instance | id the next request will get | constructor, `request` |
| `Assets` | instance | list of registered asset addresses | constructor, `request` |
| `Operator(address)` | persistent | `bool` | read or written |
| `Asset(address)` | persistent | `AssetConfig`: kind, policy, enabled | read or written |
| `Stats(address)` | persistent | `AssetStats` counters | read or written |
| `Request(id)` | persistent | `RedemptionRequest` | read or written |

Every persistent read goes through a helper that extends the TTL, so an entry that is used stays alive. All three instance values share one entry, and the contract extends it only in the constructor and in `request`.

There is one `Request` entry per request, and requests are never deleted. A closed request stays readable for as long as someone keeps it alive, which is what makes the public history possible. It also means storage grows with the number of requests.

### What is not stored

- **No per-holder index.** The contract cannot list a holder's requests. Clients find them from the `redemption_requested` events, which carry the holder as a topic (the backend indexer does this).
- **No payment details.** `payout_ref` is a 32-byte hash and `cash_ref_hash` is another; the references they stand for are off chain.

## Control registry

| Key | Kind | Value | TTL extended when |
| --- | --- | --- | --- |
| `NextId` | instance | id the next run will get | a run is recorded |
| `Run(id)` | persistent | `ControlRun`: steps, balances, attester, evidence hash and URI | saved (a run is recorded, or evidence is attached) |
| `Latest(asset)` | persistent | id of the asset's most recent run | a run is recorded |
| `Count(asset)` | persistent | number of runs for the asset | a run is recorded |

Unlike the queue, the registry does not extend a `Run` entry when it is only read. A run stays alive for about 30 days after it was last saved.

## Expiry

When a persistent entry's TTL runs out it is archived. It still exists, but calls that need it fail until someone restores it with a restore-footprint transaction (and extends it). If an instance entry runs out, the contract cannot be called until it is restored. Read-only simulations do not extend a TTL; only a submitted transaction does.

In practice, for the queue: a quiet queue, with no new requests for 30 days, lets the instance entry (admin, counter, asset list) lapse, even though per-request entries that are being used stay alive. Operators of a long-lived deployment should schedule a cheap extension, for example with `stellar contract extend`. See [threat-model.md](threat-model.md#known-limits).

## Changing the layout

The deployed queue has no upgrade function. A change to a stored type or key means a new deployment and a migration by hand. Mention it in the pull request.

## How this is tested

The TTL claims above are checked by reading the real TTL back from the test ledger, not by reading the code:

- `a_new_request_keeps_the_contract_and_the_request_alive_for_about_30_days` and `the_ttl_is_pushed_forward_again_when_the_queue_is_used_later` (queue): a request extends the instance entry, the request and the asset statistics, and a later request extends them again after 20 days have passed.
- `a_recorded_run_and_its_indexes_live_for_about_30_days` and `attaching_evidence_extends_the_run_again` (registry): a run, its latest-run index and its count are extended when recorded, and the run again when evidence is attached.

What is not tested: how an expired entry is restored. That needs a real network, and the steps are in the paragraph above.

# Threat model

Status: testnet MVP, not audited. This note says what the contracts do and do not protect against, so reviewers and contributors start from the same picture. It covers the redemption queue and the control registry.

## What the contracts guarantee

- **Escrow is real.** A request moves the holder's tokens into the queue contract in the same transaction. The only ways out are the holder (`cancel`, `reclaim`), an operator (`reject`, which returns them, or `settle`, which burns them) and the admin (`seize`, which burns them).
- **Only the holder starts or withdraws a request.** `request`, `cancel` and `reclaim` need the holder's signature, and `cancel`/`reclaim` check the caller is the request's holder.
- **A closed request stays closed.** Every close path checks the status first, so a request cannot be settled, cancelled or seized twice.
- **Deadlines are fixed at request time.** A policy change does not move the deadlines of requests already open.
- **The record is public.** Every step emits an event, and anyone can call `flag_overdue` to make a missed deadline permanent without the issuer's help.
- **The queue can only burn its own escrow.** The burn path always uses the queue's own address, so the privileged `burn` role on an RWA token cannot be pointed at someone else's balance through this contract.
- **Evidence cannot be rewritten.** `attach_evidence` is attester-only and write-once per run, and the URI is limited to 256 bytes.

## Trust assumptions (what the contracts cannot stop)

| Actor | Power | Why it cannot be removed on chain |
| --- | --- | --- |
| **Operator** | Can `settle` a request without paying the holder. The tokens are burned and a hash is recorded. | The contract cannot see off-chain cash. The hash, the timing and the public record let a holder dispute it; they do not prevent it. |
| **Admin** | Can add and remove operators, pause an asset, change policy, and `seize` any open request. | A regulated issuer needs this power (lawful orders). `seize` records the order's hash. Admin transfer needs both the old and new admin to sign. |
| **Asset issuer** (classic asset) | Can freeze the queue's trustline or claw back its balance, outside this contract. | These are properties of the asset, which is the reason to use a regulated asset. A frozen queue balance blocks new escrow; there is a test for it. |
| **Token admin** (RWA token) | Can pause the token or change roles, including the queue's burner role, after which `settle` fails. | The token is a separate contract. The backend monitor alerts on role changes. |

## Things that are published, not enforced

- **`fee_bps`** is validated (at most 10,000) and published in the policy, but the contract never deducts it. It is the fee the issuer says it will charge when it pays out off chain.
- **`policy_hash`** is stored and published; the contract does not check the policy document against it. Anyone can hash the document and compare.
- **`payout_ref`** is a hash the holder supplies. The contract does not know what it refers to.
- **`rail`** is a free symbol.

## Known limits

- **No upgrade path.** The queue has no upgrade function, so nobody can change its code, including the admin. A bug means deploying a new queue and migrating by hand.
- **Storage expiry.** Entries live about 30 days from their last read or write (TTL is extended on access). A request nobody touches for longer than that is archived on the network. It can be restored with a restore-footprint transaction, but until then calls on it fail. Read-only simulations do not extend a TTL; only a submitted transaction that touches the entry does. Issuers should keep open requests moving, and anyone can restore an archived one.
- **No cap on open requests.** `min_amount` is the only spam limit. Many tiny requests cost the sender fees and escrow, and add storage that the issuer must keep alive.
- **Operator rate and ordering.** Nothing forces an operator to work requests in order.
- **Registry runs are only as honest as the attester.** The registry records what the freeze, unfreeze and seize calls did, atomically, so the on-chain result is real. The signed evidence pack and its description are the attester's statement; the hash on chain proves the pack was not changed afterwards, not that its prose is true.
- **Test fixtures.** `fixtures/oz-rwa` has an allow-list verifier that is not a KYC system, and exists only for tests and testnet.

## Out of scope

Legal conformance with any regulation, the off-chain payment itself, key management for the admin and operator, and the backend and frontend (see their own security policies).

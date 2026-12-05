# Redemption policy: CMUSD (testnet test asset)

CMUSD is a test asset on the Stellar testnet. It is issued by the Clawmark
project to exercise the redemption queue and control tests. It has no value,
is not backed by anything and cannot be redeemed for real money. "Cash"
payments recorded for CMUSD are test references only.

The terms below are the ones registered on chain for CMUSD in the Clawmark
redemption queue. The SHA-256 of this file is the asset's `policy_hash`.

| Term | Value |
| --- | --- |
| Who may redeem | Any holder whose trustline the issuer has authorized |
| Minimum redemption | 10 CMUSD (100000000 base units, 7 decimals) |
| Fee | 10 basis points (0.10%) of the redeemed amount, taken from the cash payment |
| Response window | 4 hours from the request (ack window) |
| Settlement deadline | 24 hours from the request |
| Payment rails | wire, ach |

## How a redemption works

1. The holder calls `request` on the redemption queue. Their CMUSD moves into
   the queue's escrow. The response and settlement deadlines are fixed at
   that moment and do not change if this policy is later updated.
2. The issuer accepts or rejects the request within the response window.
   A rejection returns the CMUSD to the holder.
3. If the issuer has not responded when the response window closes, the
   holder may reclaim their CMUSD.
4. On settlement the issuer burns the escrowed CMUSD and records a SHA-256
   hash of the payment reference on chain.
5. A request still open after the settlement deadline can be flagged as
   breached by anyone. The breach stays on record.

## Lawful orders

The issuer can freeze, unfreeze and claw back CMUSD (the asset has
`AUTH_REQUIRED`, `AUTH_REVOCABLE` and `AUTH_CLAWBACK_ENABLED` set). Escrowed
CMUSD in an open request can be seized under a lawful order; the order's hash
is recorded on chain.

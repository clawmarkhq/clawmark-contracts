# Redemption policy: CMFUND (testnet test asset)

CMFUND is a test token on the Stellar testnet, built with OpenZeppelin's
stellar-contracts RWA module to stand in for a tokenized fund share. It is
issued by the Clawmark project to exercise the redemption queue and control
tests. It has no value, represents no fund and cannot be redeemed for real
money. "Cash" payments recorded for CMFUND are test references only.

The terms below are the ones registered on chain for CMFUND in the Clawmark
redemption queue. The SHA-256 of this file is the asset's `policy_hash`.

| Term | Value |
| --- | --- |
| Who may redeem | Holders on the token's identity allowlist |
| Minimum redemption | 1 CMFUND (10000000 base units, 7 decimals) |
| Fee | 25 basis points (0.25%) of the redeemed amount, taken from the cash payment |
| Response window | 24 hours from the request (ack window) |
| Settlement deadline | 72 hours from the request |
| Payment rails | wire, sepa |

## How a redemption works

1. The holder calls `request` on the redemption queue. Their CMFUND moves
   into the queue's escrow. The response and settlement deadlines are fixed
   at that moment and do not change if this policy is later updated.
2. The issuer accepts or rejects the request within the response window.
   A rejection returns the CMFUND to the holder.
3. If the issuer has not responded when the response window closes, the
   holder may reclaim their CMFUND.
4. On settlement the queue burns the escrowed CMFUND (it holds the token's
   `burner` role for this, and nothing else) and the issuer records a
   SHA-256 hash of the payment reference on chain.
5. A request still open after the settlement deadline can be flagged as
   breached by anyone. The breach stays on record.

## Lawful orders

The token's `manager` can freeze and unfreeze addresses and burn tokens.
Escrowed CMFUND in an open request can be seized under a lawful order; the
order's hash is recorded on chain.

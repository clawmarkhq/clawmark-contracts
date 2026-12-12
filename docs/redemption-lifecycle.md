# Redemption lifecycle

A request is in exactly one status. Escrow is the holder's tokens held by the queue contract from `request` until the request closes.

```
              request
                 |
                 v
           [Requested] --cancel (holder)-------------> [Cancelled]   escrow returned
             |   |   \--reclaim (holder, after ack)--> [Reclaimed]   escrow returned
             |   \----reject (operator)---------------> [Rejected]    escrow returned
             |
          accept (operator)
             |
             v
          [Accepted] ----reject (operator)------------> [Rejected]   escrow returned
             |
          settle (operator)  <- also allowed straight from [Requested]
             v
          [Settled]   escrow burned, cash_ref_hash on chain

 seize (admin) closes an open request as [Seized] with the hash of the lawful order.
 flag_overdue (anyone) does not close a request. It records that the settle deadline passed.
```

## Deadlines

Both start at `request`, from the asset's policy at that moment:

- `ack_deadline = requested_at + ack_window_secs`. After it, a holder whose request is still `Requested` can `reclaim`.
- `settle_deadline = requested_at + settle_window_secs`. After it, anyone can call `flag_overdue`, which emits `redemption_overdue`. A settlement after this time is recorded with `breached = true`.

Changing a policy does not move the deadlines of requests that already exist.

Settling straight from `Requested` counts as accepting: `accepted_at` is set to the settle time, so the acceptance figures in the public statistics always have a value for a settled request. The tests `an_issuer_may_settle_straight_from_requested` and `settle_statistics_track_the_total_the_slowest_and_the_amount` pin this down.

## Who can call what

| Call | Caller |
| --- | --- |
| `request`, `cancel`, `reclaim` | the holder (must authorize) |
| `accept`, `reject`, `settle` | an operator |
| `seize`, `register_asset`, `update_policy`, `set_asset_enabled`, `set_operator`, `transfer_admin` | the admin |
| `flag_overdue` and all views | anyone |

## Burning on settlement

- **Classic asset (SAC):** the queue calls `burn` on its own balance. The queue's balance must be authorized when the issuer uses AUTH_REQUIRED.
- **OpenZeppelin RWA token:** the queue calls the token's `burn` with itself as the operator, so the queue needs the token's `burner` role.

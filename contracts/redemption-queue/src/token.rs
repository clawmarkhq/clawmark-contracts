//! Moving and burning tokens, for both asset kinds.
//!
//! Escrow and refunds use the standard SEP-41 `transfer`, which both classic
//! assets (through their Stellar Asset Contract) and OpenZeppelin RWA tokens
//! implement. Burning is where the two kinds differ, so it is the only place
//! that branches on `AssetKind`.

use clawmark_token_iface::{AssetKind, RwaTokenClient};
use soroban_sdk::{token::TokenClient, Address, Env};

/// Moves `amount` from the holder into the queue's own balance.
///
/// The holder already authorized the outer `request` call. Soroban's auth is a
/// tree: because this transfer happens inside `request`, the holder's single
/// signature covers it too, and no separate approval is needed.
///
/// Classic assets with the `AUTH_REQUIRED` flag only let a contract hold a
/// balance after the issuer has called `set_authorized(queue, true)` on the
/// asset's SAC. RWA tokens only deliver to addresses that pass the token's
/// identity check, so the issuer must register the queue there too.
pub fn pull_into_escrow(env: &Env, asset: &Address, holder: &Address, amount: i128) {
    let token = TokenClient::new(env, asset);
    token.transfer(holder, &env.current_contract_address(), &amount);
}

/// Sends escrowed tokens back to the holder (reject, cancel, reclaim).
///
/// `transfer` asks `from` to authorize. Here `from` is this contract and it is
/// the direct caller, which Soroban treats as authorized automatically.
pub fn return_from_escrow(env: &Env, asset: &Address, holder: &Address, amount: i128) {
    let token = TokenClient::new(env, asset);
    token.transfer(&env.current_contract_address(), holder, &amount);
}

/// Burns `amount` of the queue's own escrowed balance.
pub fn burn_escrow(env: &Env, kind: AssetKind, asset: &Address, amount: i128) {
    let me = env.current_contract_address();
    match kind {
        // SEP-41 `burn(from, amount)`: any holder may burn its own balance.
        // On a classic asset this reduces the issued supply, exactly as if
        // the tokens had been paid back to the issuer.
        AssetKind::StellarAsset => {
            TokenClient::new(env, asset).burn(&me, &amount);
        }
        // OpenZeppelin RWA tokens replace SEP-41 `burn` with a privileged
        // `burn(user, amount, operator)`. The queue passes itself as both the
        // user and the operator, so the issuer must grant the queue the role
        // the token requires for burning. The queue's code only ever burns
        // its own escrow, so the role cannot be used on anyone else's tokens.
        AssetKind::OzRwa => {
            RwaTokenClient::new(env, asset).burn(&me, &amount, &me);
        }
    }
}

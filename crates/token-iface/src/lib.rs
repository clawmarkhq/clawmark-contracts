//! Shared building blocks for the Clawmark contracts.
//!
//! Clawmark has to talk to two families of regulated tokens on Stellar:
//!
//! 1. **Classic Stellar assets** (for example a USD stablecoin issued by a
//!    `G...` account). Contracts reach them through the asset's *Stellar Asset
//!    Contract* (SAC), a built-in contract that every classic asset has.
//!    The SAC speaks the standard SEP-41 token interface plus admin functions
//!    such as `set_authorized` (freeze/unfreeze) and `clawback`.
//! 2. **OpenZeppelin RWA tokens**, built with the `stellar-tokens` crate's
//!    `rwa` module (a port of the T-REX / ERC-3643 security-token standard).
//!    They also speak SEP-41, but their privileged functions take an extra
//!    `operator` argument that the token checks against its role list.
//!
//! This crate holds the pieces both Clawmark contracts need in order to treat
//! the two families the same way.

#![no_std]

use soroban_sdk::{contractclient, contracttype, Address, Env};

/// Which token standard an asset follows.
///
/// `#[contracttype]` lets the value be stored on chain and passed in and out
/// of contract functions. A Rust `enum` with no data in its variants becomes a
/// small tagged value on chain.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AssetKind {
    /// A classic Stellar asset, reached through its Stellar Asset Contract.
    StellarAsset,
    /// A token built on OpenZeppelin's `stellar-tokens` RWA module.
    OzRwa,
}

/// The part of the OpenZeppelin `RWAToken` interface that Clawmark calls.
///
/// `#[contractclient]` reads this trait and generates `RwaTokenClient`, a
/// struct with one method per function below. Calling a method performs a
/// cross-contract call into the token. We never implement this trait
/// ourselves: it only describes a contract that already exists.
///
/// The signatures match `stellar_tokens::rwa::RWAToken` in OpenZeppelin
/// stellar-contracts v0.8.0. The token decides which role the `operator`
/// needs for each call (the OpenZeppelin example uses a `manager` role).
#[contractclient(name = "RwaTokenClient")]
pub trait RwaTokenInterface {
    /// Burns `amount` from `user_address`. The token checks that `operator`
    /// holds the role it requires for burning and that `operator` authorized
    /// the call.
    fn burn(env: Env, user_address: Address, amount: i128, operator: Address);

    /// Freezes (`freeze = true`) or unfreezes a whole address.
    fn set_address_frozen(env: Env, user_address: Address, freeze: bool, operator: Address);

    /// Returns whether the address is frozen.
    fn is_frozen(env: Env, user_address: Address) -> bool;
}

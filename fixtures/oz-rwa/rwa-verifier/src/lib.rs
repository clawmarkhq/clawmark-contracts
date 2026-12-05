//! TEST FIXTURE: an allowlist identity verifier for an OpenZeppelin RWA token.
//!
//! OpenZeppelin's RWA token asks an identity verifier contract whether an
//! address may hold the token. Their default verifier checks signed KYC
//! claims from claim issuers, which needs a whole on-chain identity stack.
//! OpenZeppelin's `IdentityVerifier` trait is deliberately pluggable, so this
//! fixture implements it with a plain allowlist instead: the admin marks
//! addresses as verified. That is enough to test freeze, burn and escrow
//! paths, and it is NOT a substitute for real KYC.

#![no_std]

// `Symbol` and `Vec` are used by the default AccessControl methods that
// `#[contractimpl(contracttrait)]` generates, so they must be in scope.
use soroban_sdk::{
    contract, contractevent, contractimpl, contracttype, panic_with_error, Address, Env, Symbol,
    Vec,
};
use stellar_access::access_control::{self as access_control, AccessControl};
use stellar_macros::only_admin;
use stellar_tokens::rwa::{
    identity_verifier::{storage as verifier_storage, IdentityVerifier},
    RWAError,
};

#[contracttype]
enum DataKey {
    Allowed(Address),
}

#[contractevent]
pub struct AllowlistUpdated {
    #[topic]
    pub account: Address,
    pub allowed: bool,
}

#[contract]
pub struct AllowlistVerifier;

#[contractimpl]
impl AllowlistVerifier {
    pub fn __constructor(e: &Env, admin: Address) {
        access_control::set_admin(e, &admin);
    }

    /// Adds `account` to, or removes it from, the allowlist. `#[only_admin]`
    /// makes the stored admin authorize the call.
    #[only_admin]
    pub fn set_allowed(e: &Env, account: Address, allowed: bool) {
        let key = DataKey::Allowed(account.clone());
        if allowed {
            e.storage().persistent().set(&key, &true);
        } else {
            e.storage().persistent().remove(&key);
        }
        AllowlistUpdated { account, allowed }.publish(e);
    }

    pub fn is_allowed(e: &Env, account: Address) -> bool {
        e.storage().persistent().has(&DataKey::Allowed(account))
    }
}

#[contractimpl(contracttrait)]
impl IdentityVerifier for AllowlistVerifier {
    /// Panics with OpenZeppelin's `IdentityVerificationFailed` error unless
    /// the account is on the allowlist.
    fn verify_identity(e: &Env, account: &Address) {
        if !e.storage().persistent().has(&DataKey::Allowed(account.clone())) {
            panic_with_error!(e, RWAError::IdentityVerificationFailed);
        }
    }

    /// The allowlist has no recovery records.
    fn recovery_target(_e: &Env, _old_account: &Address) -> Option<Address> {
        None
    }

    /// Stored only because the trait requires it; the allowlist ignores
    /// claim topics.
    #[only_admin]
    fn set_claim_topics_and_issuers(e: &Env, claim_topics_and_issuers: Address, _operator: Address) {
        verifier_storage::set_claim_topics_and_issuers(e, &claim_topics_and_issuers);
    }
}

#[contractimpl(contracttrait)]
impl AccessControl for AllowlistVerifier {}

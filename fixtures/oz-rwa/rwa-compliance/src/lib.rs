//! TEST FIXTURE: an OpenZeppelin compliance contract with no modules.
//!
//! An RWA token calls its compliance contract after every transfer, mint and
//! burn; a registered module can veto the operation by panicking. This
//! fixture uses OpenZeppelin's default hook logic and registers no modules,
//! so every operation passes. Modules can still be added with
//! `add_module_to` to test stricter setups.

#![no_std]

// Some of these names (Vec, Symbol, AccountSnapshot, TransferKind) are only
// used by the default trait methods that `#[contractimpl(contracttrait)]`
// generates, so they must be in scope even though this file never names them.
use soroban_sdk::{contract, contractimpl, Address, Env, Symbol, Vec};
use stellar_access::access_control::{self as access_control, AccessControl};
use stellar_macros::only_admin;
use stellar_tokens::rwa::{
    compliance::{
        storage as compliance, AccountSnapshot, Compliance, ComplianceHook, TransferKind,
    },
    utils::token_binder::{self as token_binder, TokenBinder},
};

#[contract]
pub struct RwaCompliance;

#[contractimpl]
impl RwaCompliance {
    pub fn __constructor(e: &Env, admin: Address) {
        access_control::set_admin(e, &admin);
    }
}

#[contractimpl(contracttrait)]
impl Compliance for RwaCompliance {
    #[only_admin]
    fn add_module_to(e: &Env, hook: ComplianceHook, module: Address, _operator: Address) {
        compliance::add_module_to(e, hook, module);
    }

    #[only_admin]
    fn remove_module_from(e: &Env, hook: ComplianceHook, module: Address, _operator: Address) {
        compliance::remove_module_from(e, hook, module);
    }
}

/// A token must be bound here before its hooks are accepted.
#[contractimpl(contracttrait)]
impl TokenBinder for RwaCompliance {
    #[only_admin]
    fn bind_token(e: &Env, token: Address, _operator: Address) {
        token_binder::bind_token(e, &token);
    }

    #[only_admin]
    fn unbind_token(e: &Env, token: Address, _operator: Address) {
        token_binder::unbind_token(e, &token);
    }
}

#[contractimpl(contracttrait)]
impl AccessControl for RwaCompliance {}

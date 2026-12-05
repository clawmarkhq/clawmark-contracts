//! TEST FIXTURE: an OpenZeppelin RWA token for exercising Clawmark.
//!
//! The token logic is OpenZeppelin's own (`stellar_tokens::rwa::RWA`); this
//! file only wires it up and decides which role guards which function, as the
//! OpenZeppelin docs ask an implementor to do.
//!
//! Two roles, so the redemption queue can be given less power than the
//! issuer's operator:
//! - `manager`: freeze, unfreeze, mint, forced transfer, recovery, settings.
//! - `burner`:  burn. The Clawmark redemption queue gets only this role, and
//!   its code only ever burns its own escrow.

#![no_std]

// `MuxedAddress` is not used directly here, but the default `transfer`
// that `#[contractimpl(contracttrait)]` generates for `FungibleToken`
// refers to it, so it must be in scope.
use soroban_sdk::{
    contract, contractimpl, symbol_short, Address, Env, MuxedAddress, String, Symbol, Vec,
};
use stellar_access::access_control::{self as access_control, AccessControl};
use stellar_contract_utils::pausable::{self as pausable, Pausable};
use stellar_macros::{only_admin, only_role};
use stellar_tokens::{
    fungible::{
        total_supply::{FungibleTotalSupply, TotalSupply},
        Base, Compose, FungibleToken,
    },
    rwa::{RWAToken, RWA},
};

const MANAGER: Symbol = symbol_short!("manager");
const BURNER: Symbol = symbol_short!("burner");

#[contract]
pub struct RwaToken;

#[contractimpl]
impl RwaToken {
    /// `manager` receives both roles; more burners can be granted later with
    /// `grant_role` (for example the redemption queue).
    pub fn __constructor(
        e: &Env,
        name: String,
        symbol: String,
        decimals: u32,
        admin: Address,
        manager: Address,
        compliance: Address,
        identity_verifier: Address,
    ) {
        Base::set_metadata(e, decimals, name, symbol);
        access_control::set_admin(e, &admin);
        access_control::grant_role_no_auth(e, &manager, &MANAGER, &admin);
        access_control::grant_role_no_auth(e, &manager, &BURNER, &admin);
        RWA::set_compliance(e, &compliance);
        RWA::set_identity_verifier(e, &identity_verifier);
    }
}

#[contractimpl(contracttrait)]
impl Pausable for RwaToken {
    #[only_admin]
    fn pause(e: &Env, _caller: Address) {
        pausable::pause(e);
    }

    #[only_admin]
    fn unpause(e: &Env, _caller: Address) {
        pausable::unpause(e);
    }
}

#[contractimpl(contracttrait)]
impl FungibleToken for RwaToken {
    // RWA runs the identity and compliance checks on every transfer;
    // TotalSupply keeps the supply figure that T-REX requires.
    type ContractType = Compose<(RWA, TotalSupply)>;
}

#[contractimpl(contracttrait)]
impl FungibleTotalSupply for RwaToken {}

#[contractimpl(contracttrait)]
impl RWAToken for RwaToken {
    #[only_role(operator, "manager")]
    fn forced_transfer(e: &Env, from: Address, to: Address, amount: i128, operator: Address) {
        RWA::forced_transfer(e, &from, &to, amount);
    }

    #[only_role(operator, "manager")]
    fn batch_forced_transfer(
        e: &Env,
        from_list: Vec<Address>,
        to_list: Vec<Address>,
        amounts: Vec<i128>,
        operator: Address,
    ) {
        RWA::batch_forced_transfer(e, &from_list, &to_list, &amounts);
    }

    #[only_role(operator, "manager")]
    fn mint(e: &Env, to: Address, amount: i128, operator: Address) {
        <Self as FungibleToken>::ContractType::mint(e, &to, amount);
    }

    #[only_role(operator, "manager")]
    fn batch_mint(e: &Env, to_list: Vec<Address>, amounts: Vec<i128>, operator: Address) {
        <Self as FungibleToken>::ContractType::batch_mint(e, &to_list, &amounts);
    }

    #[only_role(operator, "burner")]
    fn burn(e: &Env, user_address: Address, amount: i128, operator: Address) {
        RWA::burn(e, &user_address, amount);
    }

    #[only_role(operator, "burner")]
    fn batch_burn(e: &Env, user_addresses: Vec<Address>, amounts: Vec<i128>, operator: Address) {
        RWA::batch_burn(e, &user_addresses, &amounts);
    }

    #[only_role(operator, "manager")]
    fn recover_balance(
        e: &Env,
        old_account: Address,
        new_account: Address,
        operator: Address,
    ) -> bool {
        RWA::recover_balance(e, &old_account, &new_account)
    }

    #[only_role(operator, "manager")]
    fn set_address_frozen(e: &Env, user_address: Address, freeze: bool, operator: Address) {
        RWA::set_address_frozen(e, &user_address, freeze);
    }

    #[only_role(operator, "manager")]
    fn batch_set_address_frozen(
        e: &Env,
        user_addresses: Vec<Address>,
        freeze_list: Vec<bool>,
        operator: Address,
    ) {
        RWA::batch_set_address_frozen(e, &user_addresses, &freeze_list);
    }

    #[only_role(operator, "manager")]
    fn freeze_partial_tokens(e: &Env, user_address: Address, amount: i128, operator: Address) {
        RWA::freeze_partial_tokens(e, &user_address, amount);
    }

    #[only_role(operator, "manager")]
    fn batch_freeze_partial_tokens(
        e: &Env,
        user_addresses: Vec<Address>,
        amounts: Vec<i128>,
        operator: Address,
    ) {
        RWA::batch_freeze_partial_tokens(e, &user_addresses, &amounts);
    }

    #[only_role(operator, "manager")]
    fn unfreeze_partial_tokens(e: &Env, user_address: Address, amount: i128, operator: Address) {
        RWA::unfreeze_partial_tokens(e, &user_address, amount);
    }

    #[only_role(operator, "manager")]
    fn batch_unfreeze_partial_tokens(
        e: &Env,
        user_addresses: Vec<Address>,
        amounts: Vec<i128>,
        operator: Address,
    ) {
        RWA::batch_unfreeze_partial_tokens(e, &user_addresses, &amounts);
    }

    #[only_role(operator, "manager")]
    fn set_compliance(e: &Env, compliance: Address, operator: Address) {
        RWA::set_compliance(e, &compliance);
    }

    #[only_role(operator, "manager")]
    fn set_identity_verifier(e: &Env, identity_verifier: Address, operator: Address) {
        RWA::set_identity_verifier(e, &identity_verifier);
    }
}

#[contractimpl(contracttrait)]
impl AccessControl for RwaToken {}

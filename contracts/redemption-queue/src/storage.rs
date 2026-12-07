//! Storage keys and small helpers for reading and writing them.
//!
//! Soroban has three kinds of storage:
//! - **instance**: a few values tied to the contract itself (admin, counter).
//!   It is loaded on every call, so keep it small.
//! - **persistent**: one ledger entry per key. Good for data that must not be
//!   lost, such as requests and per-asset settings.
//! - **temporary**: cheap, expires for good. We do not use it.
//!
//! Every entry has a time-to-live (TTL) counted in ledgers. When it runs out,
//! a persistent entry is archived and must be restored before use. We push
//! the TTL forward whenever we touch an entry so active data stays live.

use soroban_sdk::{contracttype, Address, Env, Vec};

use crate::types::{AssetConfig, AssetStats, RedemptionRequest};

/// About one day of ledgers at ~5 seconds per ledger.
const DAY_IN_LEDGERS: u32 = 17_280;
/// When an entry has fewer than this many ledgers left, extend it...
const TTL_THRESHOLD: u32 = 29 * DAY_IN_LEDGERS;
/// ...so that it has this many ledgers left.
const TTL_EXTEND_TO: u32 = 30 * DAY_IN_LEDGERS;

/// The keys under which data is stored. An enum keeps every key in one place
/// and lets variants carry data, such as which request a key refers to.
#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    // --- instance storage ---
    Admin,
    NextId,
    /// List of registered asset addresses, so clients can discover them.
    Assets,
    // --- persistent storage ---
    Operator(Address),
    Asset(Address),
    Stats(Address),
    Request(u64),
}

// ----- instance storage -----

pub fn extend_instance(env: &Env) {
    env.storage()
        .instance()
        .extend_ttl(TTL_THRESHOLD, TTL_EXTEND_TO);
}

pub fn get_admin(env: &Env) -> Address {
    // `unwrap` is safe: the constructor always sets the admin.
    env.storage().instance().get(&DataKey::Admin).unwrap()
}

pub fn set_admin(env: &Env, admin: &Address) {
    env.storage().instance().set(&DataKey::Admin, admin);
}

/// Returns the next request id and bumps the counter.
pub fn take_next_id(env: &Env) -> u64 {
    let id: u64 = env.storage().instance().get(&DataKey::NextId).unwrap_or(1);
    env.storage().instance().set(&DataKey::NextId, &(id + 1));
    id
}

pub fn peek_next_id(env: &Env) -> u64 {
    env.storage().instance().get(&DataKey::NextId).unwrap_or(1)
}

pub fn get_assets(env: &Env) -> Vec<Address> {
    env.storage()
        .instance()
        .get(&DataKey::Assets)
        .unwrap_or(Vec::new(env))
}

pub fn set_assets(env: &Env, assets: &Vec<Address>) {
    env.storage().instance().set(&DataKey::Assets, assets);
}

// ----- persistent storage -----

/// Reads a persistent value and, if present, extends its TTL.
/// `T` is the type we expect to find, for example `AssetConfig`.
fn read_persistent<T>(env: &Env, key: &DataKey) -> Option<T>
where
    T: soroban_sdk::TryFromVal<Env, soroban_sdk::Val>,
{
    let store = env.storage().persistent();
    let value: Option<T> = store.get(key);
    if value.is_some() {
        store.extend_ttl(key, TTL_THRESHOLD, TTL_EXTEND_TO);
    }
    value
}

/// Writes a persistent value and extends its TTL.
fn write_persistent<T>(env: &Env, key: &DataKey, value: &T)
where
    T: soroban_sdk::IntoVal<Env, soroban_sdk::Val>,
{
    let store = env.storage().persistent();
    store.set(key, value);
    store.extend_ttl(key, TTL_THRESHOLD, TTL_EXTEND_TO);
}

pub fn is_operator(env: &Env, who: &Address) -> bool {
    read_persistent::<bool>(env, &DataKey::Operator(who.clone())).unwrap_or(false)
}

pub fn set_operator(env: &Env, who: &Address, enabled: bool) {
    let key = DataKey::Operator(who.clone());
    if enabled {
        write_persistent(env, &key, &true);
    } else {
        env.storage().persistent().remove(&key);
    }
}

pub fn get_asset(env: &Env, asset: &Address) -> Option<AssetConfig> {
    read_persistent(env, &DataKey::Asset(asset.clone()))
}

pub fn set_asset(env: &Env, asset: &Address, config: &AssetConfig) {
    write_persistent(env, &DataKey::Asset(asset.clone()), config);
}

pub fn get_stats(env: &Env, asset: &Address) -> AssetStats {
    read_persistent(env, &DataKey::Stats(asset.clone())).unwrap_or_default()
}

pub fn set_stats(env: &Env, asset: &Address, stats: &AssetStats) {
    write_persistent(env, &DataKey::Stats(asset.clone()), stats);
}

pub fn get_request(env: &Env, id: u64) -> Option<RedemptionRequest> {
    read_persistent(env, &DataKey::Request(id))
}

pub fn set_request(env: &Env, request: &RedemptionRequest) {
    write_persistent(env, &DataKey::Request(request.id), request);
}

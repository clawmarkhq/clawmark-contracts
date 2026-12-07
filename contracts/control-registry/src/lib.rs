//! # Clawmark control registry
//!
//! Regulators ask stablecoin and tokenized-fund issuers to show that they can
//! freeze, unfreeze and seize tokens when a lawful order requires it. The
//! usual answer is a screenshot or a statement. This contract produces a
//! better one: an on-chain record, created in the same transaction as the
//! test itself, that says what the token did.
//!
//! A run applies three controls to a test holder, in order:
//! 1. **Freeze** the holder, then read the token to confirm they are frozen.
//! 2. **Unfreeze** them, then confirm they are not.
//! 3. **Seize** `amount` from them, then confirm the balance fell by exactly
//!    that much.
//!
//! The token calls are made with `try_` variants, which return an error value
//! instead of aborting the transaction. A control that fails (for example
//! because clawback was never enabled on the asset) is therefore recorded as a
//! failed step rather than leaving no trace.
//!
//! The registry has no admin and holds no privileges. Every run must be
//! authorized by the token's own authority (the SAC admin, or the RWA
//! operator), so nobody can create records for an asset without its issuer.

#![no_std]

mod types;

#[cfg(test)]
mod test;

pub use clawmark_token_iface::AssetKind;
pub use types::{Control, ControlRun, StepResult};

use clawmark_token_iface::RwaTokenClient;
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error,
    token::{StellarAssetClient, TokenClient},
    Address, BytesN, ConversionError, Env, String, Vec,
};

/// About one day of ledgers at ~5 seconds per ledger.
const DAY_IN_LEDGERS: u32 = 17_280;
const TTL_THRESHOLD: u32 = 29 * DAY_IN_LEDGERS;
const TTL_EXTEND_TO: u32 = 30 * DAY_IN_LEDGERS;
/// Longest evidence URI we store, in bytes.
const MAX_URI_LEN: u32 = 256;

#[contracttype]
#[derive(Clone)]
enum DataKey {
    /// Instance storage: id of the next run.
    NextId,
    /// Persistent: run by id.
    Run(u64),
    /// Persistent: id of the most recent run for an asset.
    Latest(Address),
    /// Persistent: number of runs recorded for an asset.
    Count(Address),
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum RegistryError {
    /// The seize amount must be positive.
    InvalidAmount = 1,
    /// The test holder cannot be the token authority itself.
    HolderIsAuthority = 2,
    /// No run has this id.
    RunNotFound = 3,
    /// Evidence was already attached to this run; records are write-once.
    EvidenceAlreadyAttached = 4,
    /// The evidence URI is longer than 256 bytes.
    UriTooLong = 5,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ControlRunRecorded {
    #[topic]
    pub asset: Address,
    #[topic]
    pub holder: Address,
    pub id: u64,
    pub passed: bool,
    pub authorizer: Address,
    pub attester: Address,
    pub steps: Vec<StepResult>,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EvidenceAttached {
    #[topic]
    pub asset: Address,
    pub id: u64,
    pub evidence_hash: BytesN<32>,
    pub evidence_uri: String,
}

#[contract]
pub struct ControlRegistry;

#[contractimpl]
impl ControlRegistry {
    /// Runs freeze, unfreeze and seize against `holder` on a classic Stellar
    /// asset, through the asset's Stellar Asset Contract at `asset`.
    ///
    /// The SAC admin must authorize this call. Their signature covers the
    /// whole call tree, including the `set_authorized` and `clawback` calls
    /// the registry makes on their behalf, and it fixes the holder and amount
    /// so the attester cannot change them.
    ///
    /// The asset must have `AUTH_REVOCABLE` (for freezing) and
    /// `AUTH_CLAWBACK_ENABLED` (for seizing) set, and the holder's trustline
    /// must have been created after clawback was enabled. If not, the run is
    /// still recorded, with the failing steps marked.
    pub fn run_sac_test(
        env: Env,
        attester: Address,
        asset: Address,
        holder: Address,
        amount: i128,
    ) -> u64 {
        let authorizer = StellarAssetClient::new(&env, &asset).admin();
        Self::require_run_auth(&env, &attester, &authorizer, &holder, amount);
        Self::run(
            &env,
            attester,
            asset,
            AssetKind::StellarAsset,
            holder,
            authorizer,
            amount,
        )
    }

    /// Runs freeze, unfreeze and seize against `holder` on an OpenZeppelin
    /// RWA token, using `operator` as the token operator for each call.
    ///
    /// `operator` must authorize this call and must hold the roles the token
    /// requires for `set_address_frozen` and `burn`. If it does not, the
    /// token refuses and the run records the failed steps.
    pub fn run_rwa_test(
        env: Env,
        attester: Address,
        asset: Address,
        holder: Address,
        operator: Address,
        amount: i128,
    ) -> u64 {
        Self::require_run_auth(&env, &attester, &operator, &holder, amount);
        Self::run(
            &env,
            attester,
            asset,
            AssetKind::OzRwa,
            holder,
            operator,
            amount,
        )
    }

    /// Attaches the hash and location of the signed evidence pack to a run.
    /// Only the run's attester may do this, and only once.
    pub fn attach_evidence(env: Env, id: u64, evidence_hash: BytesN<32>, evidence_uri: String) {
        let mut run = Self::load_run(&env, id);
        run.attester.require_auth();
        if run.evidence_hash.is_some() {
            panic_with_error!(&env, RegistryError::EvidenceAlreadyAttached);
        }
        if evidence_uri.len() > MAX_URI_LEN {
            panic_with_error!(&env, RegistryError::UriTooLong);
        }
        run.evidence_hash = Some(evidence_hash.clone());
        run.evidence_uri = Some(evidence_uri.clone());
        Self::save_run(&env, &run);

        EvidenceAttached {
            asset: run.asset,
            id,
            evidence_hash,
            evidence_uri,
        }
        .publish(&env);
    }

    // ----- read-only views -----

    pub fn get_run(env: Env, id: u64) -> Option<ControlRun> {
        env.storage().persistent().get(&DataKey::Run(id))
    }

    /// The most recent run for `asset`, if any.
    pub fn latest_run(env: Env, asset: Address) -> Option<ControlRun> {
        let id: Option<u64> = env.storage().persistent().get(&DataKey::Latest(asset));
        id.and_then(|id| Self::get_run(env.clone(), id))
    }

    pub fn run_count(env: Env, asset: Address) -> u64 {
        env.storage()
            .persistent()
            .get(&DataKey::Count(asset))
            .unwrap_or(0)
    }

    pub fn next_id(env: Env) -> u64 {
        env.storage().instance().get(&DataKey::NextId).unwrap_or(1)
    }
}

impl ControlRegistry {
    /// Checks the inputs and collects the signatures a run needs.
    fn require_run_auth(
        env: &Env,
        attester: &Address,
        authorizer: &Address,
        holder: &Address,
        amount: i128,
    ) {
        if amount <= 0 {
            panic_with_error!(env, RegistryError::InvalidAmount);
        }
        if holder == authorizer {
            panic_with_error!(env, RegistryError::HolderIsAuthority);
        }
        attester.require_auth();
        // Soroban refuses a second `require_auth` for the same address in the
        // same call, so only ask again if the authority is someone else.
        if authorizer != attester {
            authorizer.require_auth();
        }
    }

    /// The test itself, shared by both asset kinds.
    fn run(
        env: &Env,
        attester: Address,
        asset: Address,
        kind: AssetKind,
        holder: Address,
        authorizer: Address,
        amount: i128,
    ) -> u64 {
        let balance_before = read_balance(env, &asset, &holder);
        let mut steps: Vec<StepResult> = Vec::new(env);

        // Step 1: freeze, then confirm the token reports the holder frozen.
        let (call_ok, error_code) = set_frozen(env, kind, &asset, &holder, &authorizer, true);
        let probe_ok = read_frozen(env, kind, &asset, &holder) == Some(true);
        steps.push_back(StepResult {
            control: Control::Freeze,
            call_ok,
            probe_ok,
            error_code,
        });

        // Step 2: unfreeze, then confirm the holder is free again.
        let (call_ok, error_code) = set_frozen(env, kind, &asset, &holder, &authorizer, false);
        let probe_ok = read_frozen(env, kind, &asset, &holder) == Some(false);
        steps.push_back(StepResult {
            control: Control::Unfreeze,
            call_ok,
            probe_ok,
            error_code,
        });

        // Step 3: seize `amount`, then confirm the balance fell by exactly
        // that amount.
        let (call_ok, error_code) = seize(env, kind, &asset, &holder, &authorizer, amount);
        let balance_after = read_balance(env, &asset, &holder);
        let probe_ok = match (balance_before, balance_after) {
            (Some(before), Some(after)) => after == before - amount,
            _ => false,
        };
        steps.push_back(StepResult {
            control: Control::Seize,
            call_ok,
            probe_ok,
            error_code,
        });

        // A run passes only if every step's call and probe succeeded.
        let passed = steps.iter().all(|s| s.call_ok && s.probe_ok);

        let id: u64 = env.storage().instance().get(&DataKey::NextId).unwrap_or(1);
        env.storage().instance().set(&DataKey::NextId, &(id + 1));
        env.storage()
            .instance()
            .extend_ttl(TTL_THRESHOLD, TTL_EXTEND_TO);

        let run = ControlRun {
            id,
            asset: asset.clone(),
            kind,
            holder: holder.clone(),
            authorizer: authorizer.clone(),
            attester: attester.clone(),
            amount,
            balance_before: balance_before.unwrap_or(0),
            balance_after: balance_after.unwrap_or(0),
            steps: steps.clone(),
            passed,
            ran_at: env.ledger().timestamp(),
            ledger: env.ledger().sequence(),
            evidence_hash: None,
            evidence_uri: None,
        };
        Self::save_run(env, &run);

        let store = env.storage().persistent();
        let latest_key = DataKey::Latest(asset.clone());
        store.set(&latest_key, &id);
        store.extend_ttl(&latest_key, TTL_THRESHOLD, TTL_EXTEND_TO);
        let count_key = DataKey::Count(asset.clone());
        let count: u64 = store.get(&count_key).unwrap_or(0);
        store.set(&count_key, &(count + 1));
        store.extend_ttl(&count_key, TTL_THRESHOLD, TTL_EXTEND_TO);

        ControlRunRecorded {
            asset,
            holder,
            id,
            passed,
            authorizer,
            attester,
            steps,
        }
        .publish(env);

        id
    }

    fn load_run(env: &Env, id: u64) -> ControlRun {
        match env.storage().persistent().get(&DataKey::Run(id)) {
            Some(run) => run,
            None => panic_with_error!(env, RegistryError::RunNotFound),
        }
    }

    fn save_run(env: &Env, run: &ControlRun) {
        let key = DataKey::Run(run.id);
        env.storage().persistent().set(&key, run);
        env.storage()
            .persistent()
            .extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND_TO);
    }
}

// ----- token calls -----
//
// Every `try_` call returns a nested `Result`:
// - `Ok(Ok(value))`      the call succeeded and the value decoded,
// - `Ok(Err(_))`         the call succeeded but the value did not decode,
// - `Err(Ok(error))`     the called contract returned an error,
// - `Err(Err(_))`        the error itself could not be decoded.
// `outcome` folds that into "did it work?" plus an error code for the record.

fn outcome<T, E>(
    result: Result<Result<T, ConversionError>, Result<soroban_sdk::Error, E>>,
) -> (bool, u32) {
    match result {
        Ok(Ok(_)) => (true, 0),
        Err(Ok(error)) => (false, error.get_code()),
        // Anything else is a failure we cannot describe with a code.
        _ => (false, u32::MAX),
    }
}

/// Freezes (`frozen = true`) or unfreezes the holder.
fn set_frozen(
    env: &Env,
    kind: AssetKind,
    asset: &Address,
    holder: &Address,
    authorizer: &Address,
    frozen: bool,
) -> (bool, u32) {
    match kind {
        // On the SAC, "authorized" is the opposite of "frozen".
        AssetKind::StellarAsset => {
            outcome(StellarAssetClient::new(env, asset).try_set_authorized(holder, &!frozen))
        }
        AssetKind::OzRwa => outcome(
            RwaTokenClient::new(env, asset).try_set_address_frozen(holder, &frozen, authorizer),
        ),
    }
}

/// Takes `amount` from the holder and destroys it.
fn seize(
    env: &Env,
    kind: AssetKind,
    asset: &Address,
    holder: &Address,
    authorizer: &Address,
    amount: i128,
) -> (bool, u32) {
    match kind {
        AssetKind::StellarAsset => {
            outcome(StellarAssetClient::new(env, asset).try_clawback(holder, &amount))
        }
        AssetKind::OzRwa => {
            outcome(RwaTokenClient::new(env, asset).try_burn(holder, &amount, authorizer))
        }
    }
}

/// Reads whether the token considers the holder frozen. `None` means the
/// token could not answer (for example: no trustline for this asset).
fn read_frozen(env: &Env, kind: AssetKind, asset: &Address, holder: &Address) -> Option<bool> {
    match kind {
        AssetKind::StellarAsset => match StellarAssetClient::new(env, asset).try_authorized(holder)
        {
            Ok(Ok(authorized)) => Some(!authorized),
            _ => None,
        },
        AssetKind::OzRwa => match RwaTokenClient::new(env, asset).try_is_frozen(holder) {
            Ok(Ok(frozen)) => Some(frozen),
            _ => None,
        },
    }
}

/// Reads the holder's balance through the standard SEP-41 interface.
fn read_balance(env: &Env, asset: &Address, holder: &Address) -> Option<i128> {
    match TokenClient::new(env, asset).try_balance(holder) {
        Ok(Ok(balance)) => Some(balance),
        _ => None,
    }
}

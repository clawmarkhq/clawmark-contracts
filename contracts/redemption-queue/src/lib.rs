//! # Clawmark redemption queue
//!
//! A holder of a regulated token (a stablecoin, a tokenized fund share) asks
//! the issuer for cash. The cash moves off chain, over a bank rail, so the
//! chain cannot settle the trade on its own. What the chain *can* do is make
//! the wait visible and binding:
//!
//! 1. The holder calls [`RedemptionQueue::request`]. Their tokens move into
//!    the queue's escrow and two deadlines are fixed from the asset's
//!    published policy: one for the issuer to respond, one to settle.
//! 2. The issuer's operator calls [`RedemptionQueue::accept`], pays the cash
//!    off chain, then calls [`RedemptionQueue::settle`]. Settlement burns the
//!    escrowed tokens and records a hash of the cash payment reference.
//! 3. If the issuer never responds, the holder can [`RedemptionQueue::reclaim`]
//!    the tokens after the ack deadline. If settlement runs late, anyone can
//!    call [`RedemptionQueue::flag_overdue`] to put the breach on record.
//!
//! The contract has no upgrade function, so nobody, including the admin, can
//! change the deadline logic under an open request.

#![no_std]

mod errors;
mod events;
mod storage;
mod token;
mod types;

#[cfg(test)]
mod test;

pub use clawmark_token_iface::AssetKind;
pub use errors::QueueError;
pub use types::{AssetConfig, AssetStats, RedemptionPolicy, RedemptionRequest, Status};

use soroban_sdk::{
    contract, contractimpl, panic_with_error, Address, BytesN, Env, Symbol, Vec,
};

use events::*;

#[contract]
pub struct RedemptionQueue;

#[contractimpl]
impl RedemptionQueue {
    // =====================================================================
    // Setup and administration
    // =====================================================================

    /// Runs once, when the contract is deployed. `__constructor` is a special
    /// name: Soroban calls it as part of deployment, so the admin can never
    /// be left unset or claimed by someone else.
    pub fn __constructor(env: Env, admin: Address) {
        storage::set_admin(&env, &admin);
        storage::extend_instance(&env);
    }

    /// Hands the admin role to `new_admin`. Both the current and the new
    /// admin must sign, which prevents handing the role to a mistyped address
    /// that nobody controls.
    pub fn transfer_admin(env: Env, new_admin: Address) {
        let admin = Self::require_admin(&env);
        new_admin.require_auth();
        storage::set_admin(&env, &new_admin);
        AdminTransferred {
            previous: admin,
            admin: new_admin,
        }
        .publish(&env);
    }

    /// Adds or removes an operator. Operators process requests.
    pub fn set_operator(env: Env, operator: Address, enabled: bool) {
        Self::require_admin(&env);
        storage::set_operator(&env, &operator, enabled);
        OperatorSet { operator, enabled }.publish(&env);
    }

    /// Registers an asset and publishes its redemption policy.
    pub fn register_asset(env: Env, asset: Address, kind: AssetKind, policy: RedemptionPolicy) {
        Self::require_admin(&env);
        if storage::get_asset(&env, &asset).is_some() {
            panic_with_error!(&env, QueueError::AssetAlreadyRegistered);
        }
        Self::validate_policy(&env, &policy);

        let config = AssetConfig {
            kind,
            policy: policy.clone(),
            enabled: true,
        };
        storage::set_asset(&env, &asset, &config);

        let mut assets = storage::get_assets(&env);
        assets.push_back(asset.clone());
        storage::set_assets(&env, &assets);

        AssetRegistered {
            asset,
            kind,
            policy,
        }
        .publish(&env);
    }

    /// Replaces an asset's policy. Requests that are already open keep the
    /// deadlines they were given; only new requests use the new terms.
    pub fn update_policy(env: Env, asset: Address, policy: RedemptionPolicy) {
        Self::require_admin(&env);
        Self::validate_policy(&env, &policy);
        let mut config = Self::load_asset(&env, &asset);
        config.policy = policy.clone();
        storage::set_asset(&env, &asset, &config);
        PolicyUpdated { asset, policy }.publish(&env);
    }

    /// Opens or closes an asset to new requests.
    pub fn set_asset_enabled(env: Env, asset: Address, enabled: bool) {
        Self::require_admin(&env);
        let mut config = Self::load_asset(&env, &asset);
        config.enabled = enabled;
        storage::set_asset(&env, &asset, &config);
        AssetEnabled { asset, enabled }.publish(&env);
    }

    // =====================================================================
    // Holder actions
    // =====================================================================

    /// Opens a redemption request and escrows `amount` of `asset`.
    ///
    /// `payout_ref` identifies the holder's payout instructions in the
    /// issuer's own records (see [`RedemptionRequest::payout_ref`]).
    /// Returns the new request id.
    pub fn request(
        env: Env,
        holder: Address,
        asset: Address,
        amount: i128,
        payout_ref: BytesN<32>,
    ) -> u64 {
        // The holder must sign. This one signature also covers the token
        // transfer into escrow below.
        holder.require_auth();

        let config = Self::load_asset(&env, &asset);
        if !config.enabled {
            panic_with_error!(&env, QueueError::AssetDisabled);
        }
        if amount < config.policy.min_amount {
            panic_with_error!(&env, QueueError::AmountBelowMinimum);
        }

        token::pull_into_escrow(&env, &asset, &holder, amount);

        // Fix both deadlines now, from the policy in force at request time.
        let now = env.ledger().timestamp();
        let request = RedemptionRequest {
            id: storage::take_next_id(&env),
            asset: asset.clone(),
            holder: holder.clone(),
            amount,
            payout_ref,
            status: Status::Requested,
            requested_at: now,
            ack_deadline: now + config.policy.ack_window_secs,
            settle_deadline: now + config.policy.settle_window_secs,
            accepted_at: 0,
            closed_at: 0,
            breached: false,
            cash_ref_hash: None,
            rail: None,
            reason: None,
        };
        storage::set_request(&env, &request);

        let mut stats = storage::get_stats(&env, &asset);
        stats.requested += 1;
        stats.escrowed += amount;
        storage::set_stats(&env, &asset, &stats);
        storage::extend_instance(&env);

        RedemptionRequested {
            asset,
            holder,
            id: request.id,
            amount,
            ack_deadline: request.ack_deadline,
            settle_deadline: request.settle_deadline,
        }
        .publish(&env);

        request.id
    }

    /// Withdraws a request the issuer has not accepted yet. Tokens go back
    /// to the holder.
    pub fn cancel(env: Env, holder: Address, id: u64) {
        holder.require_auth();
        let mut request = Self::load_request(&env, id);
        Self::require_holder(&env, &request, &holder);
        Self::require_status(&env, &request, &[Status::Requested]);

        token::return_from_escrow(&env, &request.asset, &holder, request.amount);
        Self::close(&env, &mut request, Status::Cancelled);

        RedemptionCancelled {
            asset: request.asset,
            holder,
            id,
            amount: request.amount,
        }
        .publish(&env);
    }

    /// Takes the tokens back when the issuer has not responded by the ack
    /// deadline. This is the holder's protection against tokens being stuck
    /// in escrow forever.
    pub fn reclaim(env: Env, holder: Address, id: u64) {
        holder.require_auth();
        let mut request = Self::load_request(&env, id);
        Self::require_holder(&env, &request, &holder);
        Self::require_status(&env, &request, &[Status::Requested]);
        if env.ledger().timestamp() <= request.ack_deadline {
            panic_with_error!(&env, QueueError::AckWindowOpen);
        }

        token::return_from_escrow(&env, &request.asset, &holder, request.amount);
        Self::close(&env, &mut request, Status::Reclaimed);

        RedemptionReclaimed {
            asset: request.asset,
            holder,
            id,
            amount: request.amount,
        }
        .publish(&env);
    }

    // =====================================================================
    // Operator actions
    // =====================================================================

    /// Accepts a request. From now on the holder cannot cancel, and the
    /// issuer is committed to settle or reject it.
    pub fn accept(env: Env, operator: Address, id: u64) {
        Self::require_operator(&env, &operator);
        let mut request = Self::load_request(&env, id);
        Self::require_status(&env, &request, &[Status::Requested]);

        request.status = Status::Accepted;
        request.accepted_at = env.ledger().timestamp();
        storage::set_request(&env, &request);

        RedemptionAccepted {
            asset: request.asset,
            holder: request.holder,
            id,
            operator,
        }
        .publish(&env);
    }

    /// Declines a request and returns the tokens. `reason` is a short code
    /// such as `kyc` or `below_min`, chosen by the issuer.
    pub fn reject(env: Env, operator: Address, id: u64, reason: Symbol) {
        Self::require_operator(&env, &operator);
        let mut request = Self::load_request(&env, id);
        Self::require_status(&env, &request, &[Status::Requested, Status::Accepted]);

        token::return_from_escrow(&env, &request.asset, &request.holder, request.amount);
        request.reason = Some(reason.clone());
        Self::close(&env, &mut request, Status::Rejected);

        RedemptionRejected {
            asset: request.asset,
            holder: request.holder,
            id,
            amount: request.amount,
            operator,
            reason,
        }
        .publish(&env);
    }

    /// Settles a request once the cash has been sent: burns the escrowed
    /// tokens and records the payment reference hash and rail.
    ///
    /// Settling straight from `Requested` is allowed, for issuers that pay
    /// and settle in one step.
    pub fn settle(env: Env, operator: Address, id: u64, cash_ref_hash: BytesN<32>, rail: Symbol) {
        Self::require_operator(&env, &operator);
        let mut request = Self::load_request(&env, id);
        Self::require_status(&env, &request, &[Status::Requested, Status::Accepted]);
        let config = Self::load_asset(&env, &request.asset);

        token::burn_escrow(&env, config.kind, &request.asset, request.amount);

        let now = env.ledger().timestamp();
        let settle_secs = now - request.requested_at;
        let late = now > request.settle_deadline;

        let mut stats = storage::get_stats(&env, &request.asset);
        stats.settled_amount += request.amount;
        stats.total_settle_secs += settle_secs;
        if settle_secs > stats.max_settle_secs {
            stats.max_settle_secs = settle_secs;
        }
        // Count a breach here only if nobody flagged it earlier, so each
        // late request is counted once.
        if late && !request.breached {
            stats.breached += 1;
            request.breached = true;
        }
        storage::set_stats(&env, &request.asset, &stats);

        if request.accepted_at == 0 {
            request.accepted_at = now;
        }
        request.cash_ref_hash = Some(cash_ref_hash.clone());
        request.rail = Some(rail.clone());
        Self::close(&env, &mut request, Status::Settled);

        RedemptionSettled {
            asset: request.asset,
            holder: request.holder,
            id,
            amount: request.amount,
            operator,
            cash_ref_hash,
            rail,
            settle_secs,
            breached: request.breached,
        }
        .publish(&env);
    }

    // =====================================================================
    // Lawful orders and public accountability
    // =====================================================================

    /// Burns the escrow of an open request under a lawful order, without
    /// paying the holder. Admin only. `order_hash` is the SHA-256 of the
    /// order document, so the action can be matched to its legal basis.
    pub fn seize(env: Env, id: u64, order_hash: BytesN<32>) {
        Self::require_admin(&env);
        let mut request = Self::load_request(&env, id);
        Self::require_status(&env, &request, &[Status::Requested, Status::Accepted]);
        let config = Self::load_asset(&env, &request.asset);

        token::burn_escrow(&env, config.kind, &request.asset, request.amount);
        request.reason = Some(Symbol::new(&env, "lawful_order"));
        Self::close(&env, &mut request, Status::Seized);

        RedemptionSeized {
            asset: request.asset,
            holder: request.holder,
            id,
            amount: request.amount,
            order_hash,
        }
        .publish(&env);
    }

    /// Marks an open request that is past its settle deadline as breached.
    /// Anyone may call this; it moves no tokens, it only makes the breach a
    /// permanent public record. The tokens stay in escrow, because the cash
    /// may already be on its way.
    pub fn flag_overdue(env: Env, id: u64) {
        let mut request = Self::load_request(&env, id);
        Self::require_status(&env, &request, &[Status::Requested, Status::Accepted]);
        let now = env.ledger().timestamp();
        if now <= request.settle_deadline {
            panic_with_error!(&env, QueueError::NotOverdue);
        }
        if request.breached {
            panic_with_error!(&env, QueueError::AlreadyFlagged);
        }

        request.breached = true;
        storage::set_request(&env, &request);
        let mut stats = storage::get_stats(&env, &request.asset);
        stats.breached += 1;
        storage::set_stats(&env, &request.asset, &stats);

        RedemptionOverdue {
            asset: request.asset,
            holder: request.holder,
            id,
            settle_deadline: request.settle_deadline,
            flagged_at: now,
        }
        .publish(&env);
    }

    // =====================================================================
    // Read-only views
    // =====================================================================

    pub fn admin(env: Env) -> Address {
        storage::get_admin(&env)
    }

    pub fn is_operator(env: Env, who: Address) -> bool {
        storage::is_operator(&env, &who)
    }

    /// All registered assets, in registration order.
    pub fn assets(env: Env) -> Vec<Address> {
        storage::get_assets(&env)
    }

    pub fn asset_config(env: Env, asset: Address) -> Option<AssetConfig> {
        storage::get_asset(&env, &asset)
    }

    pub fn stats(env: Env, asset: Address) -> AssetStats {
        storage::get_stats(&env, &asset)
    }

    pub fn get_request(env: Env, id: u64) -> Option<RedemptionRequest> {
        storage::get_request(&env, id)
    }

    /// The id the next request will get. Ids start at 1, so `next_id - 1`
    /// requests exist.
    pub fn next_id(env: Env) -> u64 {
        storage::peek_next_id(&env)
    }
}

// Private helpers. A plain `impl` block (without `#[contractimpl]`) is not
// exported, so none of these can be called from outside the contract.
impl RedemptionQueue {
    fn require_admin(env: &Env) -> Address {
        let admin = storage::get_admin(env);
        admin.require_auth();
        admin
    }

    fn require_operator(env: &Env, operator: &Address) {
        operator.require_auth();
        if !storage::is_operator(env, operator) {
            panic_with_error!(env, QueueError::NotOperator);
        }
    }

    fn require_holder(env: &Env, request: &RedemptionRequest, holder: &Address) {
        if request.holder != *holder {
            panic_with_error!(env, QueueError::NotHolder);
        }
    }

    fn require_status(env: &Env, request: &RedemptionRequest, allowed: &[Status]) {
        if !allowed.contains(&request.status) {
            panic_with_error!(env, QueueError::InvalidStatus);
        }
    }

    fn load_asset(env: &Env, asset: &Address) -> AssetConfig {
        match storage::get_asset(env, asset) {
            Some(config) => config,
            None => panic_with_error!(env, QueueError::AssetNotRegistered),
        }
    }

    fn load_request(env: &Env, id: u64) -> RedemptionRequest {
        match storage::get_request(env, id) {
            Some(request) => request,
            None => panic_with_error!(env, QueueError::RequestNotFound),
        }
    }

    /// The rules a policy must follow:
    /// - the issuer gets a non-zero window to respond,
    /// - settlement cannot be due before the response is,
    /// - the fee is at most 100%,
    /// - the minimum is positive (a zero-amount redemption means nothing).
    fn validate_policy(env: &Env, policy: &RedemptionPolicy) {
        let ok = policy.ack_window_secs > 0
            && policy.settle_window_secs >= policy.ack_window_secs
            && policy.fee_bps <= 10_000
            && policy.min_amount > 0;
        if !ok {
            panic_with_error!(env, QueueError::InvalidPolicy);
        }
    }

    /// Moves a request to a final status, updates the stats and saves it.
    /// Used by every path that ends a request.
    fn close(env: &Env, request: &mut RedemptionRequest, status: Status) {
        request.status = status;
        request.closed_at = env.ledger().timestamp();
        storage::set_request(env, request);

        let mut stats = storage::get_stats(env, &request.asset);
        stats.escrowed -= request.amount;
        match status {
            Status::Settled => stats.settled += 1,
            Status::Rejected => stats.rejected += 1,
            Status::Cancelled => stats.cancelled += 1,
            Status::Reclaimed => stats.reclaimed += 1,
            Status::Seized => stats.seized += 1,
            // `close` is never called with an open status.
            Status::Requested | Status::Accepted => {}
        }
        storage::set_stats(env, &request.asset, &stats);
    }
}

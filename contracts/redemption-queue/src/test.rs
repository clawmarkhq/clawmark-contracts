//! Tests for the redemption queue.
//!
//! They run against two real token implementations:
//! - a Stellar Asset Contract, created by the test environment with the
//!   issuer flags a regulated stablecoin would use, and
//! - the OpenZeppelin RWA token fixture, loaded from its compiled wasm.
//!
//! Run `scripts/build-fixtures.sh` first if `fixtures/wasm/` is empty.

#![cfg(test)]
extern crate std;

use soroban_sdk::{
    symbol_short,
    testutils::{
        storage::{Instance as _, Persistent as _},
        Address as _, Events as _, IssuerFlags, Ledger,
    },
    token::{StellarAssetClient, TokenClient},
    Address, BytesN, Env, String,
};

use crate::{
    AssetKind, QueueError, RedemptionPolicy, RedemptionQueue, RedemptionQueueClient, Status,
};

/// Contracts compiled from `fixtures/oz-rwa`. `contractimport!` reads the
/// wasm at compile time and generates a client type for each.
// The generated client mirrors the fixture constructor, which takes seven
// arguments plus `env`; that is the token's API, not something to refactor here.
#[allow(clippy::too_many_arguments)]
mod rwa_token {
    soroban_sdk::contractimport!(file = "../../fixtures/wasm/clawmark_fixture_rwa_token.wasm");
}
mod rwa_compliance {
    soroban_sdk::contractimport!(file = "../../fixtures/wasm/clawmark_fixture_rwa_compliance.wasm");
}
mod rwa_verifier {
    soroban_sdk::contractimport!(file = "../../fixtures/wasm/clawmark_fixture_rwa_verifier.wasm");
}

const ACK: u64 = 3_600; // 1 hour to respond
const SETTLE: u64 = 86_400; // 1 day to settle

fn policy(env: &Env) -> RedemptionPolicy {
    RedemptionPolicy {
        ack_window_secs: ACK,
        settle_window_secs: SETTLE,
        fee_bps: 10,
        min_amount: 100,
        policy_hash: BytesN::from_array(env, &[7; 32]),
    }
}

fn hash(env: &Env, byte: u8) -> BytesN<32> {
    BytesN::from_array(env, &[byte; 32])
}

/// Everything a test needs, built around a classic asset.
struct SacSetup<'a> {
    env: Env,
    queue: RedemptionQueueClient<'a>,
    asset: Address,
    token: TokenClient<'a>,
    admin: Address,
    operator: Address,
    holder: Address,
}

fn setup_sac<'a>() -> SacSetup<'a> {
    let env = Env::default();
    // Accept every `require_auth` so tests can focus on behavior. The auth
    // tests below check who was asked to sign.
    env.mock_all_auths();
    env.ledger().set_timestamp(1_000_000);

    let issuer = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(issuer.clone());
    // The flags a regulated issuer sets: holders need approval, approval can
    // be revoked (freeze), and balances can be clawed back.
    sac.issuer().set_flag(IssuerFlags::RequiredFlag);
    sac.issuer().set_flag(IssuerFlags::RevocableFlag);
    sac.issuer().set_flag(IssuerFlags::ClawbackEnabledFlag);
    let asset = sac.address();
    let sac_admin = StellarAssetClient::new(&env, &asset);

    let admin = Address::generate(&env);
    let operator = Address::generate(&env);
    let holder = Address::generate(&env);

    let queue_id = env.register(RedemptionQueue, (admin.clone(),));
    let queue = RedemptionQueueClient::new(&env, &queue_id);

    // AUTH_REQUIRED: both the holder and the queue need the issuer's approval
    // before they can hold the asset.
    sac_admin.set_authorized(&holder, &true);
    sac_admin.set_authorized(&queue_id, &true);
    sac_admin.mint(&holder, &10_000);

    queue.set_operator(&operator, &true);
    queue.register_asset(&asset, &AssetKind::StellarAsset, &policy(&env));

    SacSetup {
        token: TokenClient::new(&env, &asset),
        env,
        queue,
        asset,
        admin,
        operator,
        holder,
    }
}

#[test]
fn request_escrows_tokens_and_fixes_deadlines() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));

    assert_eq!(id, 1);
    assert_eq!(s.token.balance(&s.holder), 9_000);
    assert_eq!(s.token.balance(&s.queue.address), 1_000);

    let r = s.queue.get_request(&id).unwrap();
    assert_eq!(r.status, Status::Requested);
    assert_eq!(r.ack_deadline, 1_000_000 + ACK);
    assert_eq!(r.settle_deadline, 1_000_000 + SETTLE);

    let stats = s.queue.stats(&s.asset);
    assert_eq!(stats.requested, 1);
    assert_eq!(stats.escrowed, 1_000);
}

#[test]
fn settle_burns_escrow_and_records_timing() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));

    s.env.ledger().set_timestamp(1_000_000 + 600);
    s.queue.accept(&s.operator, &id);
    s.env.ledger().set_timestamp(1_000_000 + 7_200);
    s.queue
        .settle(&s.operator, &id, &hash(&s.env, 9), &symbol_short!("wire"));

    // The escrow is gone, not sent anywhere: supply went down.
    assert_eq!(s.token.balance(&s.queue.address), 0);
    assert_eq!(s.token.balance(&s.holder), 9_000);

    let r = s.queue.get_request(&id).unwrap();
    assert_eq!(r.status, Status::Settled);
    assert_eq!(r.accepted_at, 1_000_600);
    assert_eq!(r.closed_at, 1_007_200);
    assert_eq!(r.cash_ref_hash, Some(hash(&s.env, 9)));
    assert!(!r.breached);

    let stats = s.queue.stats(&s.asset);
    assert_eq!(stats.settled, 1);
    assert_eq!(stats.escrowed, 0);
    assert_eq!(stats.settled_amount, 1_000);
    assert_eq!(stats.total_settle_secs, 7_200);
    assert_eq!(stats.max_settle_secs, 7_200);
}

#[test]
fn late_settlement_counts_one_breach() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    s.queue.accept(&s.operator, &id);

    // A watchdog flags the request after the deadline...
    s.env.ledger().set_timestamp(1_000_000 + SETTLE + 1);
    s.queue.flag_overdue(&id);
    // ...and the issuer settles even later. Still one breach, not two.
    s.env.ledger().set_timestamp(1_000_000 + SETTLE + 500);
    s.queue
        .settle(&s.operator, &id, &hash(&s.env, 9), &symbol_short!("wire"));

    let r = s.queue.get_request(&id).unwrap();
    assert!(r.breached);
    assert_eq!(s.queue.stats(&s.asset).breached, 1);
}

#[test]
fn flag_overdue_too_early_fails() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    let result = s.queue.try_flag_overdue(&id);
    assert_eq!(result, Err(Ok(QueueError::NotOverdue.into())));
}

#[test]
fn holder_can_cancel_before_acceptance_only() {
    let s = setup_sac();
    let first = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    s.queue.cancel(&s.holder, &first);
    assert_eq!(s.token.balance(&s.holder), 10_000);
    assert_eq!(
        s.queue.get_request(&first).unwrap().status,
        Status::Cancelled
    );

    let second = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    s.queue.accept(&s.operator, &second);
    let result = s.queue.try_cancel(&s.holder, &second);
    assert_eq!(result, Err(Ok(QueueError::InvalidStatus.into())));
}

#[test]
fn reclaim_only_after_ack_deadline() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));

    let early = s.queue.try_reclaim(&s.holder, &id);
    assert_eq!(early, Err(Ok(QueueError::AckWindowOpen.into())));

    s.env.ledger().set_timestamp(1_000_000 + ACK + 1);
    s.queue.reclaim(&s.holder, &id);
    assert_eq!(s.token.balance(&s.holder), 10_000);
    assert_eq!(s.queue.stats(&s.asset).reclaimed, 1);
}

#[test]
fn reject_returns_tokens_with_reason() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    s.queue.reject(&s.operator, &id, &symbol_short!("kyc"));

    assert_eq!(s.token.balance(&s.holder), 10_000);
    let r = s.queue.get_request(&id).unwrap();
    assert_eq!(r.status, Status::Rejected);
    assert_eq!(r.reason, Some(symbol_short!("kyc")));
}

#[test]
fn admin_seize_burns_escrow_without_refund() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    s.queue.seize(&id, &hash(&s.env, 4));

    assert_eq!(s.token.balance(&s.queue.address), 0);
    assert_eq!(s.token.balance(&s.holder), 9_000);
    assert_eq!(s.queue.get_request(&id).unwrap().status, Status::Seized);
    assert_eq!(s.queue.stats(&s.asset).seized, 1);
}

#[test]
fn non_operator_cannot_settle() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    let stranger = Address::generate(&s.env);
    let result = s
        .queue
        .try_settle(&stranger, &id, &hash(&s.env, 9), &symbol_short!("wire"));
    assert_eq!(result, Err(Ok(QueueError::NotOperator.into())));
}

#[test]
fn minimum_and_disabled_assets_are_enforced() {
    let s = setup_sac();
    let small = s
        .queue
        .try_request(&s.holder, &s.asset, &99, &hash(&s.env, 1));
    assert_eq!(small, Err(Ok(QueueError::AmountBelowMinimum.into())));

    s.queue.set_asset_enabled(&s.asset, &false);
    let off = s
        .queue
        .try_request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    assert_eq!(off, Err(Ok(QueueError::AssetDisabled.into())));
}

#[test]
fn invalid_policy_is_rejected() {
    let s = setup_sac();
    let mut bad = policy(&s.env);
    bad.settle_window_secs = bad.ack_window_secs - 1;
    let result = s.queue.try_update_policy(&s.asset, &bad);
    assert_eq!(result, Err(Ok(QueueError::InvalidPolicy.into())));
}

#[test]
fn policy_update_keeps_open_deadlines() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    let mut longer = policy(&s.env);
    longer.settle_window_secs = SETTLE * 10;
    s.queue.update_policy(&s.asset, &longer);

    let r = s.queue.get_request(&id).unwrap();
    assert_eq!(r.settle_deadline, 1_000_000 + SETTLE);
}

#[test]
fn request_requires_the_holders_signature() {
    let s = setup_sac();
    s.queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    // The last call's auth tree: the holder signed `request`, and that
    // signature also covered the token transfer into escrow.
    let auths = s.env.auths();
    assert_eq!(auths.len(), 1);
    assert_eq!(auths[0].0, s.holder);
}

#[test]
fn frozen_queue_balance_blocks_escrow() {
    // If the issuer has not authorized the queue under AUTH_REQUIRED, the
    // escrow transfer fails and no request is created.
    let env = Env::default();
    env.mock_all_auths();
    let issuer = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(issuer);
    sac.issuer().set_flag(IssuerFlags::RequiredFlag);
    sac.issuer().set_flag(IssuerFlags::RevocableFlag);
    let asset = sac.address();
    let holder = Address::generate(&env);
    StellarAssetClient::new(&env, &asset).set_authorized(&holder, &true);
    StellarAssetClient::new(&env, &asset).mint(&holder, &5_000);

    let admin = Address::generate(&env);
    let queue = RedemptionQueueClient::new(&env, &env.register(RedemptionQueue, (admin,)));
    queue.register_asset(&asset, &AssetKind::StellarAsset, &policy(&env));

    let result = queue.try_request(&holder, &asset, &1_000, &hash(&env, 1));
    assert!(result.is_err());
    assert_eq!(queue.next_id(), 1);
}

#[test]
fn transfer_admin_needs_both_signatures() {
    let s = setup_sac();
    let new_admin = Address::generate(&s.env);
    s.queue.transfer_admin(&new_admin);
    // `env.auths()` describes the most recent call, so read it before
    // making any other call.
    let signers: std::vec::Vec<Address> = s.env.auths().into_iter().map(|a| a.0).collect();
    assert!(signers.contains(&s.admin));
    assert!(signers.contains(&new_admin));
    assert_eq!(s.queue.admin(), new_admin);
}

// -------------------------------------------------------------------------
// OpenZeppelin RWA token
// -------------------------------------------------------------------------

#[test]
fn rwa_request_and_settle_burns_through_burner_role() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(2_000_000);

    let admin = Address::generate(&env);
    let manager = Address::generate(&env);
    let holder = Address::generate(&env);
    let operator = Address::generate(&env);

    // The token's two helpers: compliance (no modules) and an allowlist
    // identity verifier.
    let compliance_id = env.register(rwa_compliance::WASM, (admin.clone(),));
    let verifier_id = env.register(rwa_verifier::WASM, (admin.clone(),));
    let token_id = env.register(
        rwa_token::WASM,
        (
            String::from_str(&env, "Clawmark Test Fund"),
            String::from_str(&env, "CMFUND"),
            7u32,
            admin.clone(),
            manager.clone(),
            compliance_id.clone(),
            verifier_id.clone(),
        ),
    );
    let compliance = rwa_compliance::Client::new(&env, &compliance_id);
    let verifier = rwa_verifier::Client::new(&env, &verifier_id);
    let rwa = rwa_token::Client::new(&env, &token_id);
    compliance.bind_token(&token_id, &admin);

    let queue_id = env.register(RedemptionQueue, (admin.clone(),));
    let queue = RedemptionQueueClient::new(&env, &queue_id);
    queue.set_operator(&operator, &true);
    queue.register_asset(&token_id, &AssetKind::OzRwa, &policy(&env));

    // The issuer verifies the holder and the queue, and gives the queue the
    // burner role so it can burn its own escrow on settlement.
    verifier.set_allowed(&holder, &true);
    verifier.set_allowed(&queue_id, &true);
    rwa.grant_role(&queue_id, &soroban_sdk::Symbol::new(&env, "burner"), &admin);
    rwa.mint(&holder, &5_000, &manager);

    let id = queue.request(&holder, &token_id, &2_000, &hash(&env, 1));
    assert_eq!(rwa.balance(&queue_id), 2_000);
    assert_eq!(rwa.total_supply(), 5_000);

    env.ledger().set_timestamp(2_000_000 + 1_800);
    queue.settle(&operator, &id, &hash(&env, 9), &symbol_short!("sepa"));

    assert_eq!(rwa.balance(&queue_id), 0);
    assert_eq!(rwa.total_supply(), 3_000);
    let r = queue.get_request(&id).unwrap();
    assert_eq!(r.status, Status::Settled);
    assert_eq!(queue.stats(&token_id).total_settle_secs, 1_800);
}

#[test]
fn rwa_escrow_needs_a_verified_queue() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let manager = Address::generate(&env);
    let holder = Address::generate(&env);

    let compliance_id = env.register(rwa_compliance::WASM, (admin.clone(),));
    let verifier_id = env.register(rwa_verifier::WASM, (admin.clone(),));
    let token_id = env.register(
        rwa_token::WASM,
        (
            String::from_str(&env, "Clawmark Test Fund"),
            String::from_str(&env, "CMFUND"),
            7u32,
            admin.clone(),
            manager.clone(),
            compliance_id.clone(),
            verifier_id.clone(),
        ),
    );
    rwa_compliance::Client::new(&env, &compliance_id).bind_token(&token_id, &admin);
    let verifier = rwa_verifier::Client::new(&env, &verifier_id);
    verifier.set_allowed(&holder, &true);
    rwa_token::Client::new(&env, &token_id).mint(&holder, &5_000, &manager);

    let queue_id = env.register(RedemptionQueue, (admin.clone(),));
    let queue = RedemptionQueueClient::new(&env, &queue_id);
    queue.register_asset(&token_id, &AssetKind::OzRwa, &policy(&env));

    // The queue is not on the token's identity allowlist, so the token
    // refuses to deliver to it.
    let result = queue.try_request(&holder, &token_id, &1_000, &hash(&env, 1));
    assert!(result.is_err());
}

// ---------------------------------------------------------------------------
// Deadline boundaries. The contract compares with `<=`, so a call landing
// exactly on a deadline still counts as inside the window. These tests pin
// that down so a later change to `<` is caught.
// ---------------------------------------------------------------------------

#[test]
fn reclaim_exactly_at_ack_deadline_is_still_too_early() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));

    // At the deadline the issuer still has time to respond.
    s.env.ledger().set_timestamp(1_000_000 + ACK);
    let at = s.queue.try_reclaim(&s.holder, &id);
    assert_eq!(at, Err(Ok(QueueError::AckWindowOpen.into())));

    // One second later the holder can take the tokens back.
    s.env.ledger().set_timestamp(1_000_000 + ACK + 1);
    s.queue.reclaim(&s.holder, &id);
    assert_eq!(s.queue.get_request(&id).unwrap().status, Status::Reclaimed);
}

#[test]
fn accepted_request_cannot_be_reclaimed_even_after_ack_deadline() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    s.queue.accept(&s.operator, &id);

    // Once accepted, the issuer has answered; reclaim is no longer an option.
    s.env.ledger().set_timestamp(1_000_000 + ACK + 1);
    let result = s.queue.try_reclaim(&s.holder, &id);
    assert_eq!(result, Err(Ok(QueueError::InvalidStatus.into())));
}

#[test]
fn flag_overdue_exactly_at_settle_deadline_is_too_early() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));

    s.env.ledger().set_timestamp(1_000_000 + SETTLE);
    let at = s.queue.try_flag_overdue(&id);
    assert_eq!(at, Err(Ok(QueueError::NotOverdue.into())));

    s.env.ledger().set_timestamp(1_000_000 + SETTLE + 1);
    s.queue.flag_overdue(&id);
    assert!(s.queue.get_request(&id).unwrap().breached);
}

#[test]
fn settling_exactly_at_the_deadline_is_on_time() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));

    s.env.ledger().set_timestamp(1_000_000 + SETTLE);
    s.queue
        .settle(&s.operator, &id, &hash(&s.env, 9), &symbol_short!("wire"));

    let r = s.queue.get_request(&id).unwrap();
    assert!(!r.breached);
    assert_eq!(s.queue.stats(&s.asset).breached, 0);
    // Settling straight from Requested also stamps the acceptance time.
    assert_eq!(r.accepted_at, 1_000_000 + SETTLE);
}

// ---------------------------------------------------------------------------
// Wrong caller, wrong id, wrong order.
// ---------------------------------------------------------------------------

#[test]
fn only_the_holder_can_cancel_their_request() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    let someone_else = Address::generate(&s.env);

    let result = s.queue.try_cancel(&someone_else, &id);
    assert_eq!(result, Err(Ok(QueueError::NotHolder.into())));
    // Nothing moved.
    assert_eq!(s.token.balance(&s.queue.address), 1_000);
}

#[test]
fn unknown_request_id_is_reported() {
    let s = setup_sac();
    assert_eq!(s.queue.get_request(&42), None);
    let result = s.queue.try_accept(&s.operator, &42);
    assert_eq!(result, Err(Ok(QueueError::RequestNotFound.into())));
}

#[test]
fn a_closed_request_cannot_be_settled_or_flagged_again() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    s.queue
        .settle(&s.operator, &id, &hash(&s.env, 9), &symbol_short!("wire"));

    // A second settle would burn tokens that are no longer in escrow.
    let again = s
        .queue
        .try_settle(&s.operator, &id, &hash(&s.env, 9), &symbol_short!("wire"));
    assert_eq!(again, Err(Ok(QueueError::InvalidStatus.into())));

    // Closed requests are not open to the overdue flag either.
    s.env.ledger().set_timestamp(1_000_000 + SETTLE + 1);
    let flag = s.queue.try_flag_overdue(&id);
    assert_eq!(flag, Err(Ok(QueueError::InvalidStatus.into())));
}

#[test]
fn overdue_flag_is_recorded_once() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    s.env.ledger().set_timestamp(1_000_000 + SETTLE + 1);
    s.queue.flag_overdue(&id);

    let twice = s.queue.try_flag_overdue(&id);
    assert_eq!(twice, Err(Ok(QueueError::AlreadyFlagged.into())));
    assert_eq!(s.queue.stats(&s.asset).breached, 1);
}

// ---------------------------------------------------------------------------
// Policy validation: each rule on its own, at and just past its limit.
// ---------------------------------------------------------------------------

#[test]
fn every_policy_rule_is_checked() {
    let s = setup_sac();
    let bad = |f: fn(&mut RedemptionPolicy)| {
        let mut p = policy(&s.env);
        f(&mut p);
        s.queue.try_update_policy(&s.asset, &p)
    };
    let invalid = Err(Ok(QueueError::InvalidPolicy.into()));

    assert_eq!(bad(|p| p.ack_window_secs = 0), invalid);
    assert_eq!(bad(|p| p.fee_bps = 10_001), invalid);
    assert_eq!(bad(|p| p.min_amount = 0), invalid);
    assert_eq!(bad(|p| p.min_amount = -5), invalid);
}

#[test]
fn policy_limits_themselves_are_allowed() {
    let s = setup_sac();
    let mut p = policy(&s.env);
    // Settle window equal to the ack window, and a 100% fee, are the edges.
    p.settle_window_secs = p.ack_window_secs;
    p.fee_bps = 10_000;
    p.min_amount = 1;
    s.queue.update_policy(&s.asset, &p);
    assert_eq!(s.queue.asset_config(&s.asset).unwrap().policy, p);
}

#[test]
fn registering_an_asset_twice_is_refused() {
    let s = setup_sac();
    let again = s
        .queue
        .try_register_asset(&s.asset, &AssetKind::StellarAsset, &policy(&s.env));
    assert_eq!(again, Err(Ok(QueueError::AssetAlreadyRegistered.into())));
}

#[test]
fn updating_the_policy_of_an_unknown_asset_is_refused() {
    let s = setup_sac();
    let other = Address::generate(&s.env);
    let result = s.queue.try_update_policy(&other, &policy(&s.env));
    assert_eq!(result, Err(Ok(QueueError::AssetNotRegistered.into())));
}

// ---------------------------------------------------------------------------
// Accounting. Every request ends in exactly one place, and the counters, the
// escrow total and the token balances must agree about where.
// ---------------------------------------------------------------------------

#[test]
fn counters_and_balances_agree_after_every_kind_of_outcome() {
    let s = setup_sac();
    let ask = |amount: i128| {
        s.queue
            .request(&s.holder, &s.asset, &amount, &hash(&s.env, 1))
    };
    let settled = ask(1_000);
    let rejected = ask(500);
    let cancelled = ask(200);
    let reclaimed = ask(300);
    let seized = ask(400);
    let open = ask(600);

    s.queue.settle(
        &s.operator,
        &settled,
        &hash(&s.env, 9),
        &symbol_short!("wire"),
    );
    s.queue
        .reject(&s.operator, &rejected, &symbol_short!("kyc"));
    s.queue.cancel(&s.holder, &cancelled);
    s.queue.seize(&seized, &hash(&s.env, 4));
    // Only a request nobody answered can be reclaimed, and only later.
    s.env.ledger().set_timestamp(1_000_000 + ACK + 1);
    s.queue.reclaim(&s.holder, &reclaimed);

    let stats = s.queue.stats(&s.asset);
    assert_eq!(stats.requested, 6);
    assert_eq!(stats.settled, 1);
    assert_eq!(stats.rejected, 1);
    assert_eq!(stats.cancelled, 1);
    assert_eq!(stats.reclaimed, 1);
    assert_eq!(stats.seized, 1);
    // Five requests are closed; one is still open.
    assert_eq!(
        s.queue.get_request(&open).unwrap().status,
        Status::Requested
    );

    // Only the open request is still in escrow.
    assert_eq!(stats.escrowed, 600);
    assert_eq!(s.token.balance(&s.queue.address), 600);
    // Settled and seized tokens were burned; the rest came back or is escrowed.
    assert_eq!(stats.settled_amount, 1_000);
    assert_eq!(s.token.balance(&s.holder), 10_000 - 1_000 - 400 - 600);
}

#[test]
fn ids_count_up_from_one_and_never_repeat() {
    let s = setup_sac();
    assert_eq!(s.queue.next_id(), 1);
    let first = s.queue.request(&s.holder, &s.asset, &100, &hash(&s.env, 1));
    s.queue.cancel(&s.holder, &first);
    // A closed request keeps its id; the next one gets a fresh number.
    let second = s.queue.request(&s.holder, &s.asset, &100, &hash(&s.env, 1));
    assert_eq!((first, second), (1, 2));
    assert_eq!(s.queue.next_id(), 3);
}

#[test]
fn removing_an_operator_takes_away_their_powers() {
    let s = setup_sac();
    assert!(s.queue.is_operator(&s.operator));
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));

    s.queue.set_operator(&s.operator, &false);
    assert!(!s.queue.is_operator(&s.operator));

    let result = s.queue.try_accept(&s.operator, &id);
    assert_eq!(result, Err(Ok(QueueError::NotOperator.into())));
}

// ---------------------------------------------------------------------------
// OpenZeppelin RWA token: the paths other than settle.
// ---------------------------------------------------------------------------

struct RwaSetup<'a> {
    env: Env,
    queue: RedemptionQueueClient<'a>,
    rwa: rwa_token::Client<'a>,
    token: Address,
    operator: Address,
    holder: Address,
}

/// An RWA token with a verified holder (5,000 minted) and a verified queue
/// that holds the burner role, registered with the standard test policy.
fn setup_rwa<'a>() -> RwaSetup<'a> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(2_000_000);

    let admin = Address::generate(&env);
    let manager = Address::generate(&env);
    let holder = Address::generate(&env);
    let operator = Address::generate(&env);

    let compliance_id = env.register(rwa_compliance::WASM, (admin.clone(),));
    let verifier_id = env.register(rwa_verifier::WASM, (admin.clone(),));
    let token = env.register(
        rwa_token::WASM,
        (
            String::from_str(&env, "Clawmark Test Fund"),
            String::from_str(&env, "CMFUND"),
            7u32,
            admin.clone(),
            manager.clone(),
            compliance_id.clone(),
            verifier_id.clone(),
        ),
    );
    rwa_compliance::Client::new(&env, &compliance_id).bind_token(&token, &admin);
    let verifier = rwa_verifier::Client::new(&env, &verifier_id);
    let rwa = rwa_token::Client::new(&env, &token);

    let queue_id = env.register(RedemptionQueue, (admin.clone(),));
    let queue = RedemptionQueueClient::new(&env, &queue_id);
    queue.set_operator(&operator, &true);
    queue.register_asset(&token, &AssetKind::OzRwa, &policy(&env));

    verifier.set_allowed(&holder, &true);
    verifier.set_allowed(&queue_id, &true);
    rwa.grant_role(&queue_id, &soroban_sdk::Symbol::new(&env, "burner"), &admin);
    rwa.mint(&holder, &5_000, &manager);

    RwaSetup {
        env,
        queue,
        rwa,
        token,
        operator,
        holder,
    }
}

#[test]
fn rwa_reject_and_cancel_return_the_escrow_without_burning() {
    let s = setup_rwa();
    let rejected = s
        .queue
        .request(&s.holder, &s.token, &1_000, &hash(&s.env, 1));
    let cancelled = s.queue.request(&s.holder, &s.token, &500, &hash(&s.env, 1));
    assert_eq!(s.rwa.balance(&s.queue.address), 1_500);

    s.queue
        .reject(&s.operator, &rejected, &symbol_short!("kyc"));
    s.queue.cancel(&s.holder, &cancelled);

    // Everything is back with the holder and nothing was destroyed.
    assert_eq!(s.rwa.balance(&s.holder), 5_000);
    assert_eq!(s.rwa.balance(&s.queue.address), 0);
    assert_eq!(s.rwa.total_supply(), 5_000);
    let stats = s.queue.stats(&s.token);
    assert_eq!((stats.rejected, stats.cancelled, stats.escrowed), (1, 1, 0));
}

#[test]
fn rwa_reclaim_after_the_ack_window_returns_the_escrow() {
    let s = setup_rwa();
    let id = s
        .queue
        .request(&s.holder, &s.token, &1_000, &hash(&s.env, 1));

    s.env.ledger().set_timestamp(2_000_000 + ACK + 1);
    s.queue.reclaim(&s.holder, &id);

    assert_eq!(s.rwa.balance(&s.holder), 5_000);
    assert_eq!(s.rwa.total_supply(), 5_000);
    assert_eq!(s.queue.get_request(&id).unwrap().status, Status::Reclaimed);
}

#[test]
fn rwa_seize_burns_the_escrow_through_the_burner_role() {
    let s = setup_rwa();
    let id = s
        .queue
        .request(&s.holder, &s.token, &1_000, &hash(&s.env, 1));

    s.queue.seize(&id, &hash(&s.env, 4));

    // The tokens are gone from the supply, not handed to anyone.
    assert_eq!(s.rwa.balance(&s.queue.address), 0);
    assert_eq!(s.rwa.balance(&s.holder), 4_000);
    assert_eq!(s.rwa.total_supply(), 4_000);
    assert_eq!(s.queue.get_request(&id).unwrap().status, Status::Seized);
}

// ---------------------------------------------------------------------------
// Events
//
// Indexers and the issuer's monitoring depend on these, so the tests check the
// exact topics and data the contract publishes, not just that "something" was
// emitted. `env.events().all()` returns the events of the most recent contract
// call, so each test checks one call at a time.
// ---------------------------------------------------------------------------

use crate::events::{AdminTransferred, AssetEnabled, OperatorSet, PolicyUpdated};
use crate::events::{
    RedemptionAccepted, RedemptionCancelled, RedemptionOverdue, RedemptionReclaimed,
    RedemptionRejected, RedemptionRequested, RedemptionSeized, RedemptionSettled,
};
use soroban_sdk::Event as _;

#[test]
fn request_publishes_one_event_with_the_deadlines() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));

    let expected = RedemptionRequested {
        asset: s.asset.clone(),
        holder: s.holder.clone(),
        id,
        amount: 1_000,
        ack_deadline: 1_000_000 + ACK,
        settle_deadline: 1_000_000 + SETTLE,
    };
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.queue.address),
        std::vec![expected.to_xdr(&s.env, &s.queue.address)]
    );
}

#[test]
fn accept_publishes_the_operator_who_accepted() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    s.queue.accept(&s.operator, &id);

    let expected = RedemptionAccepted {
        asset: s.asset.clone(),
        holder: s.holder.clone(),
        id,
        operator: s.operator.clone(),
    };
    assert_eq!(
        s.env.events().all().filter_by_contract(&s.queue.address),
        std::vec![expected.to_xdr(&s.env, &s.queue.address)]
    );
}

/// The events from the most recent call, as XDR, filtered to the queue.
fn queue_events(s: &SacSetup) -> soroban_sdk::testutils::ContractEvents {
    s.env.events().all().filter_by_contract(&s.queue.address)
}

#[test]
fn settle_publishes_timing_and_the_breach_flag() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    // Settle one second after the deadline, so the event must say breached.
    s.env.ledger().set_timestamp(1_000_000 + SETTLE + 1);
    s.queue
        .settle(&s.operator, &id, &hash(&s.env, 9), &symbol_short!("wire"));

    let expected = RedemptionSettled {
        asset: s.asset.clone(),
        holder: s.holder.clone(),
        id,
        amount: 1_000,
        operator: s.operator.clone(),
        cash_ref_hash: hash(&s.env, 9),
        rail: symbol_short!("wire"),
        settle_secs: SETTLE + 1,
        breached: true,
    };
    assert_eq!(
        queue_events(&s),
        std::vec![expected.to_xdr(&s.env, &s.queue.address)]
    );
}

#[test]
fn reject_publishes_the_reason_code() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    s.queue.reject(&s.operator, &id, &symbol_short!("kyc"));

    let expected = RedemptionRejected {
        asset: s.asset.clone(),
        holder: s.holder.clone(),
        id,
        amount: 1_000,
        operator: s.operator.clone(),
        reason: symbol_short!("kyc"),
    };
    assert_eq!(
        queue_events(&s),
        std::vec![expected.to_xdr(&s.env, &s.queue.address)]
    );
}

#[test]
fn cancel_and_reclaim_publish_their_own_events() {
    let s = setup_sac();
    let first = s.queue.request(&s.holder, &s.asset, &300, &hash(&s.env, 1));
    s.queue.cancel(&s.holder, &first);
    let cancelled = RedemptionCancelled {
        asset: s.asset.clone(),
        holder: s.holder.clone(),
        id: first,
        amount: 300,
    };
    assert_eq!(
        queue_events(&s),
        std::vec![cancelled.to_xdr(&s.env, &s.queue.address)]
    );

    let second = s.queue.request(&s.holder, &s.asset, &400, &hash(&s.env, 2));
    s.env.ledger().set_timestamp(1_000_000 + ACK + 1);
    s.queue.reclaim(&s.holder, &second);
    let reclaimed = RedemptionReclaimed {
        asset: s.asset.clone(),
        holder: s.holder.clone(),
        id: second,
        amount: 400,
    };
    assert_eq!(
        queue_events(&s),
        std::vec![reclaimed.to_xdr(&s.env, &s.queue.address)]
    );
}

#[test]
fn seize_publishes_the_order_hash() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    s.queue.seize(&id, &hash(&s.env, 5));

    let expected = RedemptionSeized {
        asset: s.asset.clone(),
        holder: s.holder.clone(),
        id,
        amount: 1_000,
        order_hash: hash(&s.env, 5),
    };
    assert_eq!(
        queue_events(&s),
        std::vec![expected.to_xdr(&s.env, &s.queue.address)]
    );
}

#[test]
fn flag_overdue_publishes_when_it_was_flagged() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    s.env.ledger().set_timestamp(1_000_000 + SETTLE + 50);
    s.queue.flag_overdue(&id);

    let expected = RedemptionOverdue {
        asset: s.asset.clone(),
        holder: s.holder.clone(),
        id,
        settle_deadline: 1_000_000 + SETTLE,
        flagged_at: 1_000_000 + SETTLE + 50,
    };
    assert_eq!(
        queue_events(&s),
        std::vec![expected.to_xdr(&s.env, &s.queue.address)]
    );
}

#[test]
fn admin_changes_publish_events() {
    let s = setup_sac();

    s.queue.set_asset_enabled(&s.asset, &false);
    let enabled = AssetEnabled {
        asset: s.asset.clone(),
        enabled: false,
    };
    assert_eq!(
        queue_events(&s),
        std::vec![enabled.to_xdr(&s.env, &s.queue.address)]
    );

    let mut new_policy = policy(&s.env);
    new_policy.min_amount = 250;
    s.queue.update_policy(&s.asset, &new_policy);
    let updated = PolicyUpdated {
        asset: s.asset.clone(),
        policy: new_policy,
    };
    assert_eq!(
        queue_events(&s),
        std::vec![updated.to_xdr(&s.env, &s.queue.address)]
    );

    let other = Address::generate(&s.env);
    s.queue.set_operator(&other, &true);
    let operator = OperatorSet {
        operator: other,
        enabled: true,
    };
    assert_eq!(
        queue_events(&s),
        std::vec![operator.to_xdr(&s.env, &s.queue.address)]
    );
}

#[test]
fn transfer_admin_publishes_both_addresses() {
    let s = setup_sac();
    let new_admin = Address::generate(&s.env);
    s.queue.transfer_admin(&new_admin);

    let expected = AdminTransferred {
        previous: s.admin.clone(),
        admin: new_admin,
    };
    assert_eq!(
        queue_events(&s),
        std::vec![expected.to_xdr(&s.env, &s.queue.address)]
    );
}

/// The event reference in `docs/events.md` must name every event the contract
/// can publish. If someone adds an event and forgets the docs, this fails.
#[test]
fn event_reference_lists_every_queue_event() {
    let docs = include_str!("../../../docs/events.md");
    let events = include_str!("events.rs");
    for line in events.lines().filter(|l| l.starts_with("pub struct ")) {
        let name = line
            .trim_start_matches("pub struct ")
            .trim_end_matches(" {");
        // RedemptionRequested -> redemption_requested
        let mut snake = std::string::String::new();
        for (i, c) in name.chars().enumerate() {
            if c.is_uppercase() && i > 0 {
                snake.push('_');
            }
            snake.push(c.to_ascii_lowercase());
        }
        let needle = std::format!("`{}`", snake);
        assert!(
            docs.contains(&needle),
            "docs/events.md does not mention {needle}"
        );
    }
}

// ---------------------------------------------------------------------------
// Storage lifetime
//
// `docs/storage-layout.md` says what keeps each entry alive. These tests read
// the real TTL back from the ledger so the docs stay honest.
// ---------------------------------------------------------------------------

const DAY_IN_LEDGERS: u32 = 17_280;

/// Ledgers left on the contract's instance entry.
fn instance_ttl(s: &SacSetup) -> u32 {
    s.env
        .as_contract(&s.queue.address, || s.env.storage().instance().get_ttl())
}

/// Ledgers left on a persistent entry of the queue.
fn persistent_ttl(s: &SacSetup, key: &crate::storage::DataKey) -> u32 {
    s.env.as_contract(&s.queue.address, || {
        s.env.storage().persistent().get_ttl(key)
    })
}

#[test]
fn a_new_request_keeps_the_contract_and_the_request_alive_for_about_30_days() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));

    assert!(instance_ttl(&s) >= 29 * DAY_IN_LEDGERS);
    assert!(persistent_ttl(&s, &crate::storage::DataKey::Request(id)) >= 29 * DAY_IN_LEDGERS);
    assert!(
        persistent_ttl(&s, &crate::storage::DataKey::Stats(s.asset.clone())) >= 29 * DAY_IN_LEDGERS
    );
}

#[test]
fn the_ttl_is_pushed_forward_again_when_the_queue_is_used_later() {
    let s = setup_sac();
    s.queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));

    // Twenty days pass, so the entries have roughly ten days left.
    let start = s.env.ledger().sequence();
    s.env
        .ledger()
        .set_sequence_number(start + 20 * DAY_IN_LEDGERS);
    assert!(instance_ttl(&s) < 11 * DAY_IN_LEDGERS);

    // A second request restores the full lifetime.
    s.queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 2));
    assert!(instance_ttl(&s) >= 29 * DAY_IN_LEDGERS);
}

// ---------------------------------------------------------------------------
// Statistics and edge cases
// ---------------------------------------------------------------------------

#[test]
fn settle_statistics_track_the_total_the_slowest_and_the_amount() {
    let s = setup_sac();
    let t0 = 1_000_000u64;
    // Three requests made together, settled after 100s, 4000s and 900s.
    let ids: std::vec::Vec<u64> = (1..=3)
        .map(|n| {
            s.queue
                .request(&s.holder, &s.asset, &(n * 100), &hash(&s.env, n as u8))
        })
        .collect();
    for (id, after) in ids.iter().zip([100u64, 4_000, 900]) {
        s.env.ledger().set_timestamp(t0 + after);
        s.queue
            .settle(&s.operator, id, &hash(&s.env, 9), &symbol_short!("wire"));
    }

    let stats = s.queue.stats(&s.asset);
    assert_eq!(stats.settled, 3);
    assert_eq!(stats.settled_amount, 100 + 200 + 300);
    assert_eq!(stats.total_settle_secs, 100 + 4_000 + 900);
    // The slowest is kept even though a faster one settled after it.
    assert_eq!(stats.max_settle_secs, 4_000);
    assert_eq!(stats.escrowed, 0);
}

#[test]
fn an_issuer_may_settle_straight_from_requested() {
    let s = setup_sac();
    let id = s
        .queue
        .request(&s.holder, &s.asset, &1_000, &hash(&s.env, 1));
    s.queue
        .settle(&s.operator, &id, &hash(&s.env, 9), &symbol_short!("sepa"));

    let r = s.queue.get_request(&id).unwrap();
    assert_eq!(r.status, Status::Settled);
    // Settling counts as accepting, so the acceptance time is the settle time
    // and timing figures built on `accepted_at` still work.
    assert_eq!(r.accepted_at, r.closed_at);
    assert_eq!(r.accepted_at, 1_000_000);
    assert_eq!(r.rail, Some(symbol_short!("sepa")));
    assert_eq!(s.token.balance(&s.queue.address), 0);
}

#[test]
fn a_request_for_more_than_the_balance_fails_and_changes_nothing() {
    let s = setup_sac();
    let result = s
        .queue
        .try_request(&s.holder, &s.asset, &10_001, &hash(&s.env, 1));
    assert!(result.is_err());

    assert_eq!(s.token.balance(&s.holder), 10_000);
    assert_eq!(s.token.balance(&s.queue.address), 0);
    let stats = s.queue.stats(&s.asset);
    assert_eq!((stats.requested, stats.escrowed), (0, 0));
    // The failed call did not use up an id.
    assert_eq!(s.queue.next_id(), 1);
}

#[test]
fn zero_and_negative_amounts_are_below_the_minimum() {
    let s = setup_sac();
    for amount in [0i128, -1, -1_000, 99] {
        let result = s
            .queue
            .try_request(&s.holder, &s.asset, &amount, &hash(&s.env, 1));
        assert_eq!(
            result,
            Err(Ok(QueueError::AmountBelowMinimum.into())),
            "amount {amount}"
        );
    }
}

//! Data types stored by the redemption queue.
//!
//! Every struct here carries `#[contracttype]`, which teaches the Soroban SDK
//! how to turn it into an on-chain value (an `ScVal` map keyed by field name)
//! and back again. That is what lets us keep these structs in storage, return
//! them from functions and put them in events.

use clawmark_token_iface::AssetKind;
use soroban_sdk::{contracttype, Address, BytesN, Symbol};

/// The redemption terms an issuer publishes for one asset.
///
/// Regimes such as the US GENIUS Act and EU MiCA require stablecoin issuers to
/// publish how long redemption takes and what it costs. Keeping the terms on
/// chain means a holder can read the exact deadlines that will apply before
/// they hand over their tokens.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RedemptionPolicy {
    /// Seconds the issuer has to accept or reject a new request. After this,
    /// the holder may take their tokens back with `reclaim`.
    pub ack_window_secs: u64,
    /// Seconds, counted from the request, by which the issuer must settle
    /// (burn the tokens and pay cash off chain). Settling later is recorded as
    /// a breach.
    pub settle_window_secs: u64,
    /// Published redemption fee in basis points (1 bps = 0.01%) of the
    /// redeemed amount. The fee is taken from the off-chain cash payment; the
    /// contract only publishes it.
    pub fee_bps: u32,
    /// Smallest amount (in the token's base units) that may be redeemed.
    pub min_amount: i128,
    /// SHA-256 hash of the full written redemption policy, so anyone can check
    /// that the document they were given is the one the issuer committed to.
    pub policy_hash: BytesN<32>,
}

/// Everything the queue knows about one registered asset.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssetConfig {
    pub kind: AssetKind,
    pub policy: RedemptionPolicy,
    /// When false, new requests are refused. Open requests are unaffected.
    pub enabled: bool,
}

/// Where a redemption request is in its life.
///
/// ```text
///  request ──► Requested ──accept──► Accepted ──settle──► Settled
///                │  │  │                │  │
///                │  │  └─settle─────────┼──┼───────────► Settled
///                │  └─cancel (holder)───┘  │
///                │      reclaim (holder,   └─reject─────► Rejected
///                │      after ack deadline)
///                └─reject──────────────────────────────► Rejected
///  admin `seize` (Requested or Accepted) ───────────────► Seized
/// ```
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    /// Tokens are escrowed; waiting for the issuer to respond.
    Requested,
    /// The issuer accepted the request; cash is being arranged off chain.
    /// The holder can no longer cancel.
    Accepted,
    /// Tokens burned and the off-chain payment reference posted.
    Settled,
    /// The issuer declined; tokens returned to the holder.
    Rejected,
    /// The holder withdrew the request before the issuer accepted it.
    Cancelled,
    /// The issuer did not respond within the ack window, so the holder took
    /// the tokens back.
    Reclaimed,
    /// Tokens burned under a lawful order; no cash is paid by the queue.
    Seized,
}

/// One redemption request.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RedemptionRequest {
    pub id: u64,
    pub asset: Address,
    pub holder: Address,
    /// Amount escrowed, in the token's base units.
    pub amount: i128,
    /// An opaque reference to the holder's payout instructions, held off chain
    /// by the issuer (for example the hash of a bank-account record in the
    /// issuer's customer system). Bank details never go on chain.
    pub payout_ref: BytesN<32>,
    pub status: Status,
    /// Ledger timestamps (seconds since the Unix epoch).
    pub requested_at: u64,
    pub ack_deadline: u64,
    pub settle_deadline: u64,
    /// 0 until the issuer accepts.
    pub accepted_at: u64,
    /// 0 while the request is open.
    pub closed_at: u64,
    /// True once the request has missed its settle deadline.
    pub breached: bool,
    /// SHA-256 of the off-chain cash payment reference (wire UETR, ACH trace
    /// number, ...), set on settlement. The issuer can reveal the plain
    /// reference to an auditor, who can check it against this hash.
    pub cash_ref_hash: Option<BytesN<32>>,
    /// The payment rail used for the cash leg, for example `wire` or `sepa`.
    pub rail: Option<Symbol>,
    /// Reason code for a rejection, or the order hash's label for a seizure.
    pub reason: Option<Symbol>,
}

/// Running totals per asset. They are updated in the same transaction as each
/// state change, so the public numbers cannot drift from the requests.
#[contracttype]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AssetStats {
    pub requested: u64,
    pub settled: u64,
    pub rejected: u64,
    pub cancelled: u64,
    pub reclaimed: u64,
    pub seized: u64,
    /// Requests that missed their settle deadline (counted once each).
    pub breached: u64,
    /// Tokens currently held in escrow by the queue.
    pub escrowed: i128,
    /// Total amount redeemed through settlement.
    pub settled_amount: i128,
    /// Sum of (closed_at - requested_at) over settled requests. Divide by
    /// `settled` for the mean time to settle.
    pub total_settle_secs: u64,
    /// Slowest settlement so far, in seconds.
    pub max_settle_secs: u64,
}

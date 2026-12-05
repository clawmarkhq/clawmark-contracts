//! Events the queue publishes.
//!
//! With `#[contractevent]`, the struct name in snake_case becomes the first
//! topic (`RedemptionRequested` -> `"redemption_requested"`). Fields marked
//! `#[topic]` are added to the topic list, which is what indexers filter on;
//! the other fields go into the event's data as a map keyed by field name.
//!
//! Every event that concerns one asset carries the asset address as its
//! second topic, so an indexer can follow a single asset with one filter.

use clawmark_token_iface::AssetKind;
use soroban_sdk::{contractevent, Address, BytesN, Symbol};

use crate::types::RedemptionPolicy;

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RedemptionRequested {
    #[topic]
    pub asset: Address,
    #[topic]
    pub holder: Address,
    pub id: u64,
    pub amount: i128,
    pub ack_deadline: u64,
    pub settle_deadline: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RedemptionAccepted {
    #[topic]
    pub asset: Address,
    #[topic]
    pub holder: Address,
    pub id: u64,
    pub operator: Address,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RedemptionSettled {
    #[topic]
    pub asset: Address,
    #[topic]
    pub holder: Address,
    pub id: u64,
    pub amount: i128,
    pub operator: Address,
    pub cash_ref_hash: BytesN<32>,
    pub rail: Symbol,
    /// Seconds from request to settlement.
    pub settle_secs: u64,
    /// True if settlement came after the settle deadline.
    pub breached: bool,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RedemptionRejected {
    #[topic]
    pub asset: Address,
    #[topic]
    pub holder: Address,
    pub id: u64,
    pub amount: i128,
    pub operator: Address,
    pub reason: Symbol,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RedemptionCancelled {
    #[topic]
    pub asset: Address,
    #[topic]
    pub holder: Address,
    pub id: u64,
    pub amount: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RedemptionReclaimed {
    #[topic]
    pub asset: Address,
    #[topic]
    pub holder: Address,
    pub id: u64,
    pub amount: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RedemptionSeized {
    #[topic]
    pub asset: Address,
    #[topic]
    pub holder: Address,
    pub id: u64,
    pub amount: i128,
    /// SHA-256 of the lawful order (court order, regulator notice, ...).
    pub order_hash: BytesN<32>,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RedemptionOverdue {
    #[topic]
    pub asset: Address,
    #[topic]
    pub holder: Address,
    pub id: u64,
    pub settle_deadline: u64,
    /// Ledger time of the flag. `flag_overdue` is open to anyone, so a holder
    /// or a watchdog can make the breach public without the issuer's help.
    pub flagged_at: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssetRegistered {
    #[topic]
    pub asset: Address,
    pub kind: AssetKind,
    pub policy: RedemptionPolicy,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PolicyUpdated {
    #[topic]
    pub asset: Address,
    pub policy: RedemptionPolicy,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AssetEnabled {
    #[topic]
    pub asset: Address,
    pub enabled: bool,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OperatorSet {
    #[topic]
    pub operator: Address,
    pub enabled: bool,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminTransferred {
    pub previous: Address,
    pub admin: Address,
}

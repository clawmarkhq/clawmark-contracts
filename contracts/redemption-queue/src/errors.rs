//! Errors the queue can return.
//!
//! `#[contracterror]` turns each variant into a numbered error that callers
//! see as `Error(Contract, #n)`. The numbers are part of the public interface:
//! never renumber an existing variant, only add new ones.

use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum QueueError {
    /// The caller is not a registered operator.
    NotOperator = 1,
    /// The asset has not been registered with this queue.
    AssetNotRegistered = 2,
    /// The asset is already registered.
    AssetAlreadyRegistered = 3,
    /// New requests for this asset are switched off.
    AssetDisabled = 4,
    /// The amount is below the asset's published minimum.
    AmountBelowMinimum = 5,
    /// The policy values are inconsistent (see `validate_policy`).
    InvalidPolicy = 6,
    /// No request has this id.
    RequestNotFound = 7,
    /// The request is not in a status that allows this action.
    InvalidStatus = 8,
    /// Only the holder who made the request may do this.
    NotHolder = 9,
    /// The ack window is still open, so the holder cannot reclaim yet.
    AckWindowOpen = 10,
    /// The settle deadline has not passed yet.
    NotOverdue = 11,
    /// The request was already flagged as overdue.
    AlreadyFlagged = 12,
}

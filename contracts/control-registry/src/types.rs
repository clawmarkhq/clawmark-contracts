//! Data types stored by the control registry.

use clawmark_token_iface::AssetKind;
use soroban_sdk::{contracttype, Address, BytesN, String, Vec};

/// The regulatory controls a run exercises, in the order they run.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Control {
    /// Stop the holder from moving tokens. On a classic asset this is
    /// `set_authorized(holder, false)`; on an RWA token it is
    /// `set_address_frozen(holder, true, operator)`.
    Freeze,
    /// Lift the freeze again.
    Unfreeze,
    /// Take tokens away from the holder and destroy them. On a classic asset
    /// this is `clawback`; on an RWA token it is the privileged `burn`.
    Seize,
}

/// What happened in one step of a run.
///
/// A step passes only if **both** the token accepted the admin call **and**
/// reading the token afterwards shows the expected state. The second check is
/// done by the registry itself, inside the same transaction, so a record
/// cannot claim a freeze that the token does not show.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StepResult {
    pub control: Control,
    /// The token accepted the call.
    pub call_ok: bool,
    /// The state read back from the token matches what the control should
    /// have done.
    pub probe_ok: bool,
    /// The error code the token returned if the call failed, otherwise 0.
    pub error_code: u32,
}

/// One recorded control test.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ControlRun {
    pub id: u64,
    pub asset: Address,
    pub kind: AssetKind,
    /// The test holder the controls were applied to.
    pub holder: Address,
    /// Who authorized the token calls: the SAC admin for a classic asset, or
    /// the operator for an RWA token.
    pub authorizer: Address,
    /// Who started the run, and who may attach the evidence pack later.
    pub attester: Address,
    /// Amount the seize step tried to take.
    pub amount: i128,
    /// Holder balance read from the token before the run and after it.
    pub balance_before: i128,
    pub balance_after: i128,
    pub steps: Vec<StepResult>,
    /// True only if every step passed.
    pub passed: bool,
    /// Ledger timestamp and sequence number of the run.
    pub ran_at: u64,
    pub ledger: u32,
    /// SHA-256 of the signed evidence pack, attached after the run.
    pub evidence_hash: Option<BytesN<32>>,
    /// Where the evidence pack can be fetched.
    pub evidence_uri: Option<String>,
}

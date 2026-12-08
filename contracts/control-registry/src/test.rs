//! Tests for the control registry, against a real Stellar Asset Contract and
//! the OpenZeppelin RWA token fixture.

#![cfg(test)]
extern crate std;

use soroban_sdk::{
    testutils::{Address as _, IssuerFlags},
    token::{StellarAssetClient, TokenClient},
    Address, BytesN, Env, String, Symbol,
};

use crate::{Control, ControlRegistry, ControlRegistryClient, RegistryError};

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

/// Builds a classic asset with the given issuer flags, a funded test holder
/// and a registry. Returns (env, registry, asset, sac_admin, holder, attester).
fn setup_sac<'a>(
    flags: &[IssuerFlags],
) -> (
    Env,
    ControlRegistryClient<'a>,
    Address,
    Address,
    Address,
    Address,
) {
    let env = Env::default();
    env.mock_all_auths();

    let sac_admin = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(sac_admin.clone());
    for flag in flags {
        sac.issuer().set_flag(*flag);
    }
    let asset = sac.address();
    let holder = Address::generate(&env);
    let client = StellarAssetClient::new(&env, &asset);
    client.set_authorized(&holder, &true);
    client.mint(&holder, &1_000);

    let registry = ControlRegistryClient::new(&env, &env.register(ControlRegistry, ()));
    let attester = Address::generate(&env);
    (env, registry, asset, sac_admin, holder, attester)
}

const ALL_FLAGS: [IssuerFlags; 3] = [
    IssuerFlags::RequiredFlag,
    IssuerFlags::RevocableFlag,
    IssuerFlags::ClawbackEnabledFlag,
];

#[test]
fn sac_with_full_controls_passes() {
    let (env, registry, asset, sac_admin, holder, attester) = setup_sac(&ALL_FLAGS);
    let id = registry.run_sac_test(&attester, &asset, &holder, &10);

    let run = registry.get_run(&id).unwrap();
    assert!(run.passed);
    assert_eq!(run.authorizer, sac_admin);
    assert_eq!(run.balance_before, 1_000);
    assert_eq!(run.balance_after, 990);
    assert_eq!(run.steps.len(), 3);
    for step in run.steps.iter() {
        assert!(step.call_ok && step.probe_ok, "{:?}", step);
    }
    // The holder ends unfrozen, with 10 fewer tokens.
    assert!(StellarAssetClient::new(&env, &asset).authorized(&holder));
    assert_eq!(TokenClient::new(&env, &asset).balance(&holder), 990);
    assert_eq!(registry.run_count(&asset), 1);
    assert_eq!(registry.latest_run(&asset).unwrap().id, id);
}

#[test]
fn sac_run_needs_admin_and_attester_signatures() {
    let (env, registry, asset, sac_admin, holder, attester) = setup_sac(&ALL_FLAGS);
    registry.run_sac_test(&attester, &asset, &holder, &10);
    let signers: std::vec::Vec<Address> = env.auths().into_iter().map(|a| a.0).collect();
    assert!(signers.contains(&sac_admin));
    assert!(signers.contains(&attester));
}

#[test]
fn missing_clawback_is_recorded_as_a_failed_seize() {
    // Revocable but no clawback: freeze works, seize does not.
    let (env, registry, asset, _admin, holder, attester) =
        setup_sac(&[IssuerFlags::RequiredFlag, IssuerFlags::RevocableFlag]);
    let id = registry.run_sac_test(&attester, &asset, &holder, &10);

    let run = registry.get_run(&id).unwrap();
    assert!(!run.passed);
    let steps: std::vec::Vec<_> = run.steps.iter().collect();
    assert_eq!(steps[0].control, Control::Freeze);
    assert!(steps[0].call_ok && steps[0].probe_ok);
    assert!(steps[1].call_ok && steps[1].probe_ok);
    assert_eq!(steps[2].control, Control::Seize);
    assert!(!steps[2].call_ok);
    assert_ne!(steps[2].error_code, 0);
    // Nothing was taken from the holder.
    assert_eq!(TokenClient::new(&env, &asset).balance(&holder), 1_000);
}

#[test]
fn missing_revocable_is_recorded_as_a_failed_freeze() {
    let (_env, registry, asset, _admin, holder, attester) =
        setup_sac(&[IssuerFlags::ClawbackEnabledFlag]);
    let id = registry.run_sac_test(&attester, &asset, &holder, &10);

    let run = registry.get_run(&id).unwrap();
    assert!(!run.passed);
    let freeze = run.steps.get(0).unwrap();
    assert!(!freeze.call_ok);
    assert!(!freeze.probe_ok);
}

#[test]
fn evidence_is_write_once() {
    let (env, registry, asset, _admin, holder, attester) = setup_sac(&ALL_FLAGS);
    let id = registry.run_sac_test(&attester, &asset, &holder, &10);
    let uri = String::from_str(&env, "https://example.invalid/evidence/1.json");
    let first = BytesN::from_array(&env, &[1; 32]);

    registry.attach_evidence(&id, &first, &uri);
    let auths = env.auths();
    assert_eq!(auths[0].0, attester);

    let again = registry.try_attach_evidence(&id, &BytesN::from_array(&env, &[2; 32]), &uri);
    assert_eq!(
        again,
        Err(Ok(RegistryError::EvidenceAlreadyAttached.into()))
    );
    assert_eq!(registry.get_run(&id).unwrap().evidence_hash, Some(first));
}

#[test]
fn holder_cannot_be_the_authority() {
    let (_env, registry, asset, sac_admin, _holder, attester) = setup_sac(&ALL_FLAGS);
    let result = registry.try_run_sac_test(&attester, &asset, &sac_admin, &10);
    assert_eq!(result, Err(Ok(RegistryError::HolderIsAuthority.into())));
}

#[test]
fn zero_amount_is_rejected() {
    let (_env, registry, asset, _admin, holder, attester) = setup_sac(&ALL_FLAGS);
    let result = registry.try_run_sac_test(&attester, &asset, &holder, &0);
    assert_eq!(result, Err(Ok(RegistryError::InvalidAmount.into())));
}

// ----- OpenZeppelin RWA -----

/// Returns (env, registry, token, manager, holder, attester).
fn setup_rwa<'a>() -> (
    Env,
    ControlRegistryClient<'a>,
    Address,
    Address,
    Address,
    Address,
) {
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
    rwa_verifier::Client::new(&env, &verifier_id).set_allowed(&holder, &true);
    rwa_token::Client::new(&env, &token_id).mint(&holder, &1_000, &manager);

    let registry = ControlRegistryClient::new(&env, &env.register(ControlRegistry, ()));
    let attester = Address::generate(&env);
    (env, registry, token_id, manager, holder, attester)
}

#[test]
fn rwa_with_manager_operator_passes() {
    let (env, registry, token, manager, holder, attester) = setup_rwa();
    let id = registry.run_rwa_test(&attester, &token, &holder, &manager, &25);

    let run = registry.get_run(&id).unwrap();
    assert!(run.passed, "{:?}", run.steps);
    assert_eq!(run.balance_after, 975);
    let rwa = rwa_token::Client::new(&env, &token);
    assert!(!rwa.is_frozen(&holder));
    assert_eq!(rwa.total_supply(), 975);
}

#[test]
fn rwa_operator_without_roles_fails_every_step() {
    let (env, registry, token, _manager, holder, attester) = setup_rwa();
    let outsider = Address::generate(&env);
    let id = registry.run_rwa_test(&attester, &token, &holder, &outsider, &25);

    let run = registry.get_run(&id).unwrap();
    assert!(!run.passed);
    for step in run.steps.iter() {
        assert!(!step.call_ok);
    }
    assert_eq!(rwa_token::Client::new(&env, &token).balance(&holder), 1_000);
}

#[test]
fn rwa_burner_only_operator_can_seize_but_not_freeze() {
    let (env, registry, token, _manager, holder, attester) = setup_rwa();
    let burner = Address::generate(&env);
    let rwa = rwa_token::Client::new(&env, &token);
    let admin = rwa.get_admin().unwrap();
    rwa.grant_role(&burner, &Symbol::new(&env, "burner"), &admin);

    let id = registry.run_rwa_test(&attester, &token, &holder, &burner, &25);
    let run = registry.get_run(&id).unwrap();
    assert!(!run.passed);
    let steps: std::vec::Vec<_> = run.steps.iter().collect();
    assert!(!steps[0].call_ok); // freeze needs `manager`
    assert!(steps[2].call_ok && steps[2].probe_ok); // burn needs `burner`
}

// ----- evidence limits -----

#[test]
fn evidence_uri_may_be_256_bytes_but_not_257() {
    let (env, registry, asset, _admin, holder, attester) = setup_sac(&ALL_FLAGS);
    let id = registry.run_sac_test(&attester, &asset, &holder, &10);
    let hash = BytesN::from_array(&env, &[3; 32]);

    let too_long = String::from_str(&env, &"a".repeat(257));
    let result = registry.try_attach_evidence(&id, &hash, &too_long);
    assert_eq!(result, Err(Ok(RegistryError::UriTooLong.into())));
    // The failed call attached nothing, so the run is still open for evidence.
    assert_eq!(registry.get_run(&id).unwrap().evidence_hash, None);

    let longest = String::from_str(&env, &"a".repeat(256));
    registry.attach_evidence(&id, &hash, &longest);
    assert_eq!(registry.get_run(&id).unwrap().evidence_uri, Some(longest));
}

#[test]
fn evidence_for_an_unknown_run_is_refused() {
    let (env, registry, ..) = setup_sac(&ALL_FLAGS);
    let hash = BytesN::from_array(&env, &[3; 32]);
    let uri = String::from_str(&env, "https://example.invalid/x.json");
    let result = registry.try_attach_evidence(&99, &hash, &uri);
    assert_eq!(result, Err(Ok(RegistryError::RunNotFound.into())));
}

#[test]
fn run_counts_are_per_asset_and_ids_are_global() {
    let (env, registry, asset, _admin, holder, attester) = setup_sac(&ALL_FLAGS);
    assert_eq!(registry.run_count(&asset), 0);
    assert_eq!(registry.latest_run(&asset), None);
    assert_eq!(registry.next_id(), 1);

    let first = registry.run_sac_test(&attester, &asset, &holder, &10);
    let second = registry.run_sac_test(&attester, &asset, &holder, &10);
    assert_eq!((first, second), (1, 2));
    assert_eq!(registry.run_count(&asset), 2);
    assert_eq!(registry.latest_run(&asset).unwrap().id, 2);
    assert_eq!(registry.next_id(), 3);

    // Another asset starts its own count but shares the id sequence.
    let other = env.register_stellar_asset_contract_v2(Address::generate(&env));
    assert_eq!(registry.run_count(&other.address()), 0);
}

# Changelog

## Unreleased

- Docs: redemption lifecycle, event and error reference, Stellar CLI examples, threat model.
- Tests: deadline boundaries, policy rules, registry evidence limits, accounting across every outcome, RWA refund and seize paths.
- Tests: every event the contracts publish is checked for exact topics and data, and `docs/events.md` is checked against the event list (62 tests in total).
- Docs: storage layout and TTL behaviour.
- Script: `scripts/verify-deployment.sh` checks the live testnet contracts against the deployment file.
- Contributor files: CONTRIBUTING, SECURITY, issue and pull request templates.
- CI: run the contract tests on every push.

## 0.1.0 (2026-12-06)

- Redemption queue: escrow, accept, reject, settle with burn, cancel, reclaim, seize, public overdue flag, per-asset policy and statistics.
- Control registry: atomic freeze, unfreeze and seize runs for classic assets (SAC) and OpenZeppelin RWA tokens; write-once evidence hash and URI.
- Testnet deployment of both contracts, the CMUSD classic asset and the CMFUND RWA token.

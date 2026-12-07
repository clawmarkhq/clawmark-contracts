# Contributing to clawmark-contracts

Thanks for helping. This repo holds two Soroban contracts: the redemption queue and the control registry. Read [docs/redemption-lifecycle.md](docs/redemption-lifecycle.md) first; it explains the statuses, deadlines and who can call what.

## Setup

- Rust stable with the `wasm32v1-none` target: `rustup target add wasm32v1-none`
- [Stellar CLI](https://github.com/stellar/stellar-cli) 30.0.1 or later

```bash
cargo test --workspace        # unit tests against a real SAC and the OpenZeppelin RWA fixture
stellar contract build        # builds the wasm (soroban-sdk 30 needs this, not plain cargo build)
./scripts/build-fixtures.sh   # only after changing fixtures/oz-rwa
```

## Picking up an issue

1. Comment on the issue before you start, so two people don't do the same work.
2. Branch from `main`. One issue per pull request.
3. Keep the change to what the issue asks. If you find something else, open a new issue.

## What a pull request needs

- **Tests.** Every behaviour change comes with a test in the contract's `test.rs`. A bug fix comes with a test that fails without the fix.
- **Comments.** Explain why, not what, on anything non-obvious: auth rules, storage and TTL choices, error paths. Many readers are learning Soroban.
- **No new `unwrap()` on contract input.** Return or panic with a `QueueError` / `RegistryError` instead, and add the code to [docs/events.md](docs/events.md).
- **Events.** If you add or change an event, update [docs/events.md](docs/events.md). The backend indexer depends on the topic order.
- **Storage layout.** The deployed queue is not upgradeable. Changes to stored types need a note in the PR on what that means for the testnet deployment.
- **CI passes.** `cargo test --workspace` runs on every push.
- `cargo fmt` and `cargo clippy` clean.

## Never commit

Secret keys, CLI identity files, or anything from `~/.config/stellar`. The deploy script creates fresh keys locally; they stay on your machine.

## Security issues

Don't open a public issue for a vulnerability. See [SECURITY.md](SECURITY.md).

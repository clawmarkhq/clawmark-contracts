# Security policy

## Status

These contracts are a **testnet MVP**. They have not been audited. Do not use them with assets of real value.

## Reporting a vulnerability

Please report privately through GitHub: open the repository's **Security** tab and choose **Report a vulnerability**. Do not open a public issue or pull request for a security problem.

Include what you found, how to reproduce it (a failing test is ideal), and what an attacker could do with it.

## What counts

In scope:

- Moving, burning or freezing tokens without the authorization the docs describe
- Bypassing a deadline, status check or role check in the redemption queue
- Making the control registry record a run that did not happen, or attaching evidence to someone else's run
- Breaking the accounting in queue statistics

Out of scope: the test fixtures in `fixtures/oz-rwa` (they exist only for tests), issues that need the admin key, and testnet faucet or RPC availability.

## Related repositories

- [clawmark-backend](https://github.com/clawmarkhq/clawmark-backend/security)
- [clawmark-frontend](https://github.com/clawmarkhq/clawmark-frontend/security)

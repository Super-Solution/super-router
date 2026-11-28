# super-router-campaign

Campaigns for Super Router as an **extension**: a referral program and redeem codes. Not in the router's core and not
needed by it. The router already has the one primitive every giveaway needs, `grant(customer, asset, amount, source,
expires)`, idempotent on `source`. This crate decides who gets a grant and how much, and gives it through that call.

```toml
super-router-campaign = "0.5"   # not published yet: see below
```

## The seam

```text
host facts ──►  Campaigns  ──►  GrantSink  ──►  the router's ledger (or any ledger)
 attach / purchase / redeem       one idempotent grant, key = program + the fact's own id
```

- **Facts in:** the host reports `attach` (a new customer arrived with an invite code), `purchase` (a customer paid),
  `redeem` (a customer typed a code), and calls `release_due` on a timer.
- **Effects out:** one `Grant { customer, amount, kind, expires_ms, key }` through a [`GrantSink`] the host
  provides. `DataStoreSink` (feature `router`, on by default) is a ready sink for any router `DataStore`; with the feature off the crate depends on nothing of the core; a host whose ledger wants the bucket kind
  writes its own (about twenty lines).
- **Its own tables.** `Campaigns::migrate(&pool)` creates `sc_*` tables in the schema the pool's `search_path` names,
  with its own `sc_migrations` history. It never reads or writes the router's tables.
- **Units.** Amounts are integers in the host's own unit; the sink converts to the router's atoms.
- **No app names, no payment provider, no environment variables.** Rates, holds and limits are data the host stores
  (`Settings`, rate classes) and the extension validates.

## Referral

An inviter has a code (made on first use). A new customer attaches it once, inside a window after their account was
made and before their first purchase; the first attachment wins. A purchase by the invited customer pays the inviter
`floor(base × rate)` where the rate comes from the inviter's **rate class** (`default` is 3%; a host adds more, for
example 5% for partners). The rebate is **held** for `hold_days` (default 7) and only then granted, so a disputed
payment can still void it (`void_referred`). Granted rebates are never taken back: the router has no revoke.

Abuse handling: self-referral is refused; two people inviting each other are flagged; a referral that shares a hashed
signal (normalised e-mail, network prefix, device id, whatever the host reports) with the inviter, or with more than
`max_per_signal` of the inviter's other invitees, is **flagged** and earns nothing until a person approves it
(`review`). Optional per-inviter cap and rebate window.

## Codes

`create_batch` makes serial codes (`XXXX-XXXX-XXXX`, 55 random bits plus a check symbol) or one chosen word, each worth
an amount, usable once or by up to N customers (each customer once per code), redeemable until a date, with credits that
optionally expire. The codes are returned **once**; only keyed hashes and the last four symbols are stored. Every
redemption is audited. A customer who tries too many unknown codes, and a network that does, is locked out for a window.

## Resets (a plan's quota starting over)

The router cannot take a bucket back or move its expiry, so a reset is never an edit: a period's quota is a grant that
**expires with its period**, and "starting over" is the next period's grant.

- `start_allowance(customer, plan, amount, period_ms, scope, now)` grants period 0 now. `allowance_tick(now, limit)` is the
  host's clock: it grants each period that has begun, once, from any number of instances; a period missed in an outage
  is not made up (it would have expired).
- `reset(.., Reset::Both)`: quota **and** time start over (a new period begins now).
- `reset(.., Reset::Quota { amount, scope, request })`: only the quota; the refill expires when the current period does,
  so time does not move. A `scope` (service names) is "reset only these models"; a `request` id makes a retry grant once.
- `reset(.., Reset::Time)` is refused with the reason: moving the end of what is already granted needs a primitive in the
  core.
- A refill or restart is **on top of** what is left (nothing is taken back); a host that wants "back to exactly N" passes
  the shortfall it computed from its own balance. `Grant.scope` carries the services; a sink that cannot limit a grant to
  services must refuse it (`DataStoreSink` does).

## Not built

- Resetting **time only**, and taking back an unspent remainder: both need a core primitive (expire or move a bucket).
- Go, Python and TypeScript ports. The pure parts share `conformance/campaign.v1.json`.
- A hosted API (super-router-cloud).

## Tests

```bash
CAMPAIGN_TEST_DATABASE_URL=postgres://… cargo test -p super-router-campaign
```

Without a database the integration tests skip, unless `SR_REQUIRE_POSTGRES` is set, as in CI.

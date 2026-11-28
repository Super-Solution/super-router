//! The "reset" family: a periodic allowance, a plan's quota that starts over every period.
//!
//! The router has no way to take a bucket back or move its expiry, and this crate does not ask for one. A period's
//! quota is a grant that **expires with its period**, so "the quota starts over" is simply the next period's grant:
//!
//! - [`Campaigns::start_allowance`] begins a plan: period 0 is granted now and expires at the end of the period.
//! - [`Campaigns::allowance_tick`] (the host's clock, say once a minute) grants each period that has begun, once.
//! - [`Campaigns::reset`] with [`Reset::Both`] restarts quota **and** time: a new period begins now.
//! - [`Campaigns::reset`] with [`Reset::Quota`] refills the quota **without moving time**: the refill expires when the
//!   current period does. It can be limited to some services (models), which is "reset only one model's usage".
//! - [`Reset::Time`] (moving the end of what is already granted) is **not possible without a core primitive** and is
//!   refused with a message saying so, never faked.
//!
//! What this cannot do: take back what is unspent. A refill or a restart gives a fresh amount **on top of** what is
//! left; the old remainder keeps its original expiry. A host that wants "back to exactly N" gives `Quota { amount }`
//! the shortfall it computed from its own balance.

use crate::error::{invalid, Error};
use crate::sink::{Cause, Grant, GrantKind};
use crate::store::Campaigns;
use crate::types::{Allowance, AllowanceTicked, Reset};

const MIN_PERIOD_MS: i64 = 3_600_000;
const MAX_SCOPE: usize = 100;

fn clean_scope(scope: Option<Vec<String>>) -> Result<Option<Vec<String>>, Error> {
    let Some(mut s) = scope else { return Ok(None) };
    s.iter_mut().for_each(|x| *x = x.trim().to_owned());
    s.sort();
    s.dedup();
    if s.is_empty() || s.len() > MAX_SCOPE || s.iter().any(|x| x.is_empty() || x.chars().count() > 120) {
        return invalid("a scope is 1 to 100 service names of up to 120 characters; leave it out for all services");
    }
    Ok(Some(s))
}

const COLUMNS: &str = "id, customer, plan, amount, period_ms, scope, anchor_ms, epoch, refills, state, created_at";

impl Campaigns {
    /// Begins a plan's allowance for a customer: `amount` every `period_ms` (at least an hour), granted now for the
    /// first period. Starting a plan that is already active changes nothing and returns it; a stopped one starts over
    /// as a new epoch.
    pub async fn start_allowance(
        &self,
        customer: &str,
        plan: &str,
        amount: i64,
        period_ms: i64,
        scope: Option<Vec<String>>,
        now_ms: i64,
    ) -> Result<Allowance, Error> {
        let plan = plan.trim();
        if customer.is_empty() || plan.is_empty() || plan.chars().count() > 80 {
            return invalid("an allowance needs a customer and a plan name of 1 to 80 characters");
        }
        if amount <= 0 {
            return invalid("an allowance gives a positive amount");
        }
        if period_ms < MIN_PERIOD_MS {
            return invalid("a period is at least an hour");
        }
        let scope = clean_scope(scope)?;
        let mut tx = self.pool.begin().await?;
        let existing: Option<Allowance> =
            sqlx::query_as(&format!("SELECT {COLUMNS} FROM sc_allowances WHERE customer = $1 AND plan = $2 FOR UPDATE"))
                .bind(customer)
                .bind(plan)
                .fetch_optional(&mut *tx)
                .await?;
        let allowance = match existing {
            Some(a) if a.state == "active" => return Ok(a),
            Some(a) => {
                // Starting again after a stop: a new epoch, so no key of the old one is reused.
                sqlx::query_as(&format!(
                    "UPDATE sc_allowances SET state = 'active', stopped_at = NULL, amount = $2, period_ms = $3, scope = $4,
                            anchor_ms = $5, epoch = epoch + 1 WHERE id = $1 RETURNING {COLUMNS}"
                ))
                .bind(&a.id)
                .bind(amount)
                .bind(period_ms)
                .bind(&scope)
                .bind(now_ms)
                .fetch_one(&mut *tx)
                .await?
            }
            None => {
                sqlx::query_as(&format!(
                    "INSERT INTO sc_allowances (id, customer, plan, amount, period_ms, scope, anchor_ms, state, created_at)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, 'active', $7) RETURNING {COLUMNS}"
                ))
                .bind(uuid::Uuid::new_v4().to_string())
                .bind(customer)
                .bind(plan)
                .bind(amount)
                .bind(period_ms)
                .bind(&scope)
                .bind(now_ms)
                .fetch_one(&mut *tx)
                .await?
            }
        };
        self.grant_period(&mut tx, &allowance, 0, now_ms).await?;
        tx.commit().await?;
        Ok(allowance)
    }

    /// Grants the period `idx` of the allowance's current epoch if it has not been (the row is the claim), before
    /// the commit: a failed grant leaves nothing recorded and a retry grants once because the key is the same.
    async fn grant_period(&self, tx: &mut sqlx::PgConnection, a: &Allowance, idx: i64, now_ms: i64) -> Result<bool, Error> {
        let claimed = sqlx::query(
            "INSERT INTO sc_allowance_periods (allowance, epoch, idx, amount, granted_at) VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT DO NOTHING",
        )
        .bind(&a.id)
        .bind(a.epoch)
        .bind(idx)
        .bind(a.amount)
        .bind(now_ms)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if claimed == 0 {
            return Ok(false);
        }
        let end = a.anchor_ms.saturating_add(a.period_ms.saturating_mul(idx + 1));
        self.sink
            .grant(&Grant {
                customer: a.customer.clone(),
                amount: a.amount,
                kind: GrantKind::Promotion,
                expires_ms: Some(end),
                key: format!("allowance:{}:e{}:p{}", a.id, a.epoch, idx),
                cause: Cause::AllowancePeriod,
                scope: a.scope.clone(),
            })
            .await?;
        Ok(true)
    }

    /// Grants every active allowance whose current period has begun and has no grant yet. A period missed in an
    /// outage is not made up (it would have expired already); the current one is granted. Safe to repeat and from
    /// several instances. A failed grant stays ungranted and is tried again next tick.
    pub async fn allowance_tick(&self, now_ms: i64, limit: i64) -> Result<AllowanceTicked, Error> {
        let due: Vec<Allowance> = sqlx::query_as(&format!(
            "SELECT {COLUMNS} FROM sc_allowances a
              WHERE state = 'active' AND anchor_ms <= $1
                AND NOT EXISTS (SELECT 1 FROM sc_allowance_periods p
                                 WHERE p.allowance = a.id AND p.epoch = a.epoch
                                   AND p.idx = (($1 - a.anchor_ms) / a.period_ms))
              ORDER BY anchor_ms LIMIT $2"
        ))
        .bind(now_ms)
        .bind(limit.clamp(1, 1000))
        .fetch_all(&self.pool)
        .await?;
        let mut out = AllowanceTicked::default();
        for a in due {
            let idx = (now_ms - a.anchor_ms) / a.period_ms;
            let mut tx = self.pool.begin().await?;
            match self.grant_period(&mut tx, &a, idx, now_ms).await {
                Ok(true) => {
                    tx.commit().await?;
                    out.granted += 1;
                }
                Ok(false) => {}
                Err(Error::Grant(_)) => out.failed += 1,
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    /// Resets a customer's allowance by hand. See [`Reset`] for the three kinds and what each can and cannot do.
    /// A refill given a `request` id is idempotent on it (a host's retry grants once); `Reset::Both` and a refill
    /// without one are not, so the host de-duplicates those.
    pub async fn reset(&self, customer: &str, plan: &str, kind: Reset, now_ms: i64) -> Result<Allowance, Error> {
        if matches!(kind, Reset::Time) {
            return invalid(
                "moving the end of what is already granted needs a primitive in the router's core that does not exist; \
                 use Reset::Both to start a new period now, or Reset::Quota to refill inside this one",
            );
        }
        let mut tx = self.pool.begin().await?;
        let a: Allowance = sqlx::query_as(&format!(
            "SELECT {COLUMNS} FROM sc_allowances WHERE customer = $1 AND plan = $2 AND state = 'active' FOR UPDATE"
        ))
        .bind(customer)
        .bind(plan.trim())
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| Error::Invalid("that customer has no active allowance on that plan".into()))?;
        let out = match kind {
            Reset::Both => {
                let a: Allowance = sqlx::query_as(&format!(
                    "UPDATE sc_allowances SET anchor_ms = $2, epoch = epoch + 1 WHERE id = $1 RETURNING {COLUMNS}"
                ))
                .bind(&a.id)
                .bind(now_ms)
                .fetch_one(&mut *tx)
                .await?;
                self.grant_period(&mut tx, &a, 0, now_ms).await?;
                a
            }
            Reset::Quota { amount, scope, request } => {
                let amount = amount.unwrap_or(a.amount);
                if amount <= 0 {
                    return invalid("a refill is a positive amount");
                }
                let scope = match scope {
                    Some(s) => clean_scope(Some(s))?,
                    None => a.scope.clone(),
                };
                if now_ms < a.anchor_ms {
                    return invalid("the allowance has not begun");
                }
                let idx = (now_ms - a.anchor_ms) / a.period_ms;
                let end = a.anchor_ms.saturating_add(a.period_ms.saturating_mul(idx + 1));
                let a: Allowance =
                    sqlx::query_as(&format!("UPDATE sc_allowances SET refills = refills + 1 WHERE id = $1 RETURNING {COLUMNS}"))
                        .bind(&a.id)
                        .fetch_one(&mut *tx)
                        .await?;
                // The refill expires with the period it is made in: time does not move.
                self.sink
                    .grant(&Grant {
                        customer: a.customer.clone(),
                        amount,
                        kind: GrantKind::Promotion,
                        expires_ms: Some(end),
                        key: match request {
                            Some(r) => format!("allowance:{}:refill:r:{}", a.id, r),
                            None => format!("allowance:{}:refill:{}", a.id, a.refills),
                        },
                        cause: Cause::AllowanceReset,
                        scope,
                    })
                    .await?;
                a
            }
            Reset::Time => unreachable!("refused above"),
        };
        tx.commit().await?;
        Ok(out)
    }

    /// Stops an allowance: no later period is granted. What was granted stays until it expires.
    pub async fn stop_allowance(&self, customer: &str, plan: &str, now_ms: i64) -> Result<bool, Error> {
        let r = sqlx::query(
            "UPDATE sc_allowances SET state = 'stopped', stopped_at = $3 WHERE customer = $1 AND plan = $2 AND state = 'active'",
        )
        .bind(customer)
        .bind(plan.trim())
        .bind(now_ms)
        .execute(&self.pool)
        .await?;
        Ok(r.rows_affected() > 0)
    }

    /// A customer's allowances, newest first.
    pub async fn allowances(&self, customer: &str) -> Result<Vec<Allowance>, Error> {
        Ok(sqlx::query_as(&format!("SELECT {COLUMNS} FROM sc_allowances WHERE customer = $1 ORDER BY created_at DESC"))
            .bind(customer)
            .fetch_all(&self.pool)
            .await?)
    }
}

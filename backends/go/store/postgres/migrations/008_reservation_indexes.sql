-- The reservation reads a customer's buckets by account, then their entitlements by bucket. Neither had an
-- index, so every inference scanned every bucket and entitlement of the database (45 ms at 300,000 buckets,
-- growing with customers). The primary keys cannot serve these lookups: account and bucket are not leading columns.
CREATE INDEX IF NOT EXISTS sr_buckets_account ON sr_buckets(workspace,environment,account);
CREATE INDEX IF NOT EXISTS sr_entitlements_bucket ON sr_entitlements(workspace,environment,bucket);

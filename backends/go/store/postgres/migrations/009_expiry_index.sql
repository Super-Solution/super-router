-- Every settlement and release first expires the workspace's spent-by-time buckets: a read of all of the
-- workspace's buckets for `expires_at <= now() AND remaining > held`. The filter matches almost nothing, but with
-- no index it scanned every bucket of the workspace on every request (46 ms at 300,000 buckets, growing with
-- customers; 0.05 ms with this index). Only buckets that still hold something to expire are indexed, so a bucket
-- leaves the index the moment it has been expired.
CREATE INDEX IF NOT EXISTS sr_buckets_expiring ON sr_buckets(workspace,environment,expires_at) WHERE remaining > held;

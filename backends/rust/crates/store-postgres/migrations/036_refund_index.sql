-- A refund is looked up by the request and leg it corrects: the running total before each new refund, and the
-- per-request net-settled amount in every console overview and report. sr_refunds is keyed by business_key alone,
-- so each of those lookups read the whole table (once per request listed).
CREATE INDEX IF NOT EXISTS sr_refunds_request ON sr_refunds(workspace,environment,request,kind);

-- Indexes for the reads that grow with request history. Without them every settlement read the whole
-- of sr_attempts to find a request's attempts (twice), and the recent-requests lists scanned and sorted
-- every request of the workspace: 36 ms and 4.5 s at 600,000 attempts / 300,000 requests, and linear from there.
CREATE INDEX IF NOT EXISTS sr_attempts_request ON sr_attempts(workspace,environment,request,created_at,id);
CREATE INDEX IF NOT EXISTS sr_requests_page ON sr_requests(workspace,environment,created_at DESC,id DESC);
CREATE INDEX IF NOT EXISTS sr_requests_customer_time ON sr_requests(workspace,environment,customer,created_at DESC,id DESC);

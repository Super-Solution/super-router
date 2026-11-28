-- The "reset" family: a periodic allowance (a plan's quota) that starts over every period. No bucket is ever revoked or
-- edited: a period's grant simply expires with its period, which is what makes the quota start over.
CREATE TABLE sc_allowances (
 id text PRIMARY KEY,
 customer text NOT NULL,
 plan text NOT NULL CHECK (char_length(plan) BETWEEN 1 AND 80),
 amount bigint NOT NULL CHECK (amount > 0),
 period_ms bigint NOT NULL CHECK (period_ms >= 3600000),
 -- Services (models) the quota may be spent on; NULL for all.
 scope text[],
 -- The start of period 0 of the current epoch. A restart moves it and counts a new epoch.
 anchor_ms bigint NOT NULL,
 epoch integer NOT NULL DEFAULT 0,
 -- Refills made so far (never reset): the key of a refill is unique for ever.
 refills integer NOT NULL DEFAULT 0,
 state text NOT NULL CHECK (state IN ('active', 'stopped')),
 created_at bigint NOT NULL,
 stopped_at bigint,
 UNIQUE (customer, plan)
);
CREATE INDEX sc_allowances_active ON sc_allowances (state, customer);

-- One row per period granted, so the clock tick grants each period once.
CREATE TABLE sc_allowance_periods (
 allowance text NOT NULL REFERENCES sc_allowances (id),
 epoch integer NOT NULL,
 idx bigint NOT NULL,
 amount bigint NOT NULL,
 granted_at bigint NOT NULL,
 PRIMARY KEY (allowance, epoch, idx)
);

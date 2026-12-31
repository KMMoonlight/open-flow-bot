CREATE TABLE inference_requests(
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    request_id TEXT NOT NULL,
    device_id TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    charge_id TEXT NOT NULL UNIQUE REFERENCES model_charges(id) ON DELETE CASCADE,
    model_id TEXT NOT NULL,
    provider TEXT NOT NULL,
    model TEXT NOT NULL,
    assignment_id TEXT,
    lease_version INTEGER,
    status TEXT NOT NULL CHECK(status IN ('running','completed','failed','cancelled','interrupted')),
    settlement TEXT NOT NULL CHECK(settlement IN ('reserved','settled','unresolved','adjusted')),
    cancel_requested INTEGER NOT NULL DEFAULT 0,
    price_input INTEGER NOT NULL,
    price_output INTEGER NOT NULL,
    amount_micros INTEGER NOT NULL,
    token_hold INTEGER NOT NULL,
    input_tokens INTEGER NOT NULL DEFAULT 0,
    output_tokens INTEGER NOT NULL DEFAULT 0,
    estimated INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    finished_at TEXT,
    adjusted_at TEXT,
    adjusted_by TEXT,
    PRIMARY KEY(user_id,request_id)
);
CREATE INDEX inference_daily ON inference_requests(user_id,created_at);
CREATE INDEX inference_inflight ON inference_requests(user_id,device_id) WHERE status='running';
CREATE INDEX inference_unresolved ON inference_requests(created_at) WHERE settlement='unresolved';
CREATE UNIQUE INDEX inference_group_request ON inference_requests(assignment_id,lease_version) WHERE assignment_id IS NOT NULL;

-- A person's paid plan, as last reported by the payment provider (Paddle).
-- One row per user; webhooks keep it current. People without a row are on the
-- free trial (counted from users.created_at) or, once that ends, locked out.
CREATE TABLE subscriptions (
    user_id         TEXT PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    customer_id     TEXT NOT NULL,
    subscription_id TEXT NOT NULL,
    -- The provider's status: active, trialing, past_due, paused or canceled.
    status          TEXT NOT NULL,
    -- When a scheduled cancellation or pause takes effect (unix seconds).
    ends_at         INTEGER,
    -- When the provider says this state was current (unix microseconds); events
    -- can arrive out of order, and an older one must not overwrite a newer one.
    occurred_at     INTEGER NOT NULL
);
CREATE INDEX subscriptions_customer ON subscriptions (customer_id);

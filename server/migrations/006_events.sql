-- The connected apps that are told about new inbox items, each at the address of a webhook.
CREATE TABLE event_subscriptions (
    -- Made from the user, the address, the event and the arguments, so that the same request finds it
    -- again.
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- The app that asked last.
    grant_id TEXT NOT NULL REFERENCES oauth_grants (id) ON DELETE CASCADE,
    url TEXT NOT NULL,
    -- JSON in a single form for the same meaning.
    arguments TEXT NOT NULL,
    -- In clear, because every message is signed with it.
    secret TEXT NOT NULL,
    -- The one before also signs until this moment.
    old_secret TEXT,
    old_secret_until INTEGER,
    -- When the address last proved that it wants the messages.
    verified_at INTEGER NOT NULL,
    -- A UUIDv7. Only inbox items with a later id are sent.
    after_item TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    CHECK ((old_secret IS NULL) = (old_secret_until IS NULL))
) STRICT;
CREATE INDEX event_subscriptions_user ON event_subscriptions (user_id, url);
CREATE INDEX event_subscriptions_grant ON event_subscriptions (grant_id);

CREATE TABLE event_deliveries (
    subscription_id TEXT NOT NULL REFERENCES event_subscriptions (id) ON DELETE CASCADE,
    item_id TEXT NOT NULL REFERENCES inbox_items (id) ON DELETE CASCADE,
    -- Counted before each one is sent, so that a sudden stop cannot repeat it forever.
    attempts INTEGER NOT NULL DEFAULT 0,
    -- Empty once it was received or given up.
    next_attempt_at INTEGER,
    PRIMARY KEY (subscription_id, item_id)
) STRICT;
CREATE INDEX event_deliveries_item ON event_deliveries (item_id);
CREATE INDEX event_deliveries_due ON event_deliveries (next_attempt_at)
    WHERE next_attempt_at IS NOT NULL;

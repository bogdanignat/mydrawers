-- Ids are UUIDv7 text, times are unix seconds, secrets are stored only as SHA-256.

CREATE TABLE users (
    id TEXT PRIMARY KEY,
    -- Trimmed and lowercased by the application.
    email TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('admin', 'member')),
    password_hash TEXT,
    google_sub TEXT UNIQUE,
    disabled_at INTEGER,
    created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE sessions (
    token_hash BLOB PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
) STRICT;
CREATE INDEX sessions_user ON sessions (user_id);
CREATE INDEX sessions_expiry ON sessions (expires_at);

CREATE TABLE setup_tokens (
    -- At most one row.
    id INTEGER PRIMARY KEY CHECK (id = 1),
    token_hash BLOB NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE invites (
    id TEXT PRIMARY KEY,
    email TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('admin', 'member')),
    token_hash BLOB NOT NULL UNIQUE,
    invited_by TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    expires_at INTEGER NOT NULL,
    accepted_at INTEGER,
    revoked_at INTEGER,
    created_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX invites_open_email ON invites (email)
    WHERE accepted_at IS NULL AND revoked_at IS NULL;

CREATE TABLE oauth_states (
    state_hash BLOB PRIMARY KEY,
    browser_hash BLOB NOT NULL,
    -- In clear: both are sent to the provider and live only as long as the row.
    pkce_verifier TEXT NOT NULL,
    nonce TEXT NOT NULL,
    redirect_to TEXT NOT NULL,
    invite_id TEXT REFERENCES invites (id) ON DELETE CASCADE,
    link_user_id TEXT REFERENCES users (id) ON DELETE CASCADE,
    expires_at INTEGER NOT NULL
) STRICT;

CREATE TABLE mcp_tokens (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    -- The first characters of the token, so its owner can recognize it in a list.
    token_prefix TEXT NOT NULL,
    token_hash BLOB NOT NULL UNIQUE,
    -- Space separated.
    scopes TEXT NOT NULL,
    expires_at INTEGER,
    last_used_at INTEGER,
    revoked_at INTEGER,
    created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX mcp_tokens_user ON mcp_tokens (user_id);

-- One row per login attempt that has not succeeded.
CREATE TABLE login_attempts (
    -- Never reused: a successful login forgives only the attempts up to its own id.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    email TEXT NOT NULL,
    -- An IPv4 address or an IPv6 /64 network.
    ip TEXT NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX login_attempts_email ON login_attempts (email, ip);
CREATE INDEX login_attempts_ip ON login_attempts (ip);
CREATE INDEX login_attempts_age ON login_attempts (created_at);

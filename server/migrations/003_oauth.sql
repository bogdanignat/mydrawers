-- This server as the OAuth authorization server of its own /mcp. `oauth_states` is something else:
-- the sign-in with Google.

CREATE TABLE oauth_clients (
    -- For 'cimd', the https URL of the document that describes the client.
    client_id TEXT PRIMARY KEY,
    -- 'dcr': the client has registered itself.
    kind TEXT NOT NULL CHECK (kind IN ('dcr', 'cimd')),
    name TEXT NOT NULL,
    -- A JSON array of strings.
    redirect_uris TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    -- When a user last approved it. Clients that were never approved are cleaned up.
    last_used_at INTEGER,
    -- When the document was last read.
    fetched_at INTEGER,
    CHECK ((kind = 'cimd') = (fetched_at IS NOT NULL))
) STRICT;
CREATE INDEX oauth_clients_unused ON oauth_clients (kind, created_at) WHERE last_used_at IS NULL;

-- A connected app: what one user has allowed one client.
CREATE TABLE oauth_grants (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    client_id TEXT NOT NULL REFERENCES oauth_clients (client_id),
    -- As the user saw it when approving.
    client_name TEXT NOT NULL,
    -- Space separated.
    scopes TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    last_used_at INTEGER,
    revoked_at INTEGER
) STRICT;
CREATE INDEX oauth_grants_user ON oauth_grants (user_id);
CREATE INDEX oauth_grants_client ON oauth_grants (client_id);

CREATE TABLE oauth_codes (
    code_hash BLOB PRIMARY KEY,
    grant_id TEXT NOT NULL REFERENCES oauth_grants (id) ON DELETE CASCADE,
    redirect_uri TEXT NOT NULL,
    code_challenge TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    -- Used codes stay until they expire, so that a second use is noticed.
    used_at INTEGER
) STRICT;
CREATE INDEX oauth_codes_grant ON oauth_codes (grant_id);
CREATE INDEX oauth_codes_expiry ON oauth_codes (expires_at);

CREATE TABLE oauth_tokens (
    token_hash BLOB PRIMARY KEY,
    grant_id TEXT NOT NULL REFERENCES oauth_grants (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('access', 'refresh')),
    -- Of an access token, possibly less than its grant allows.
    scopes TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    -- When a refresh token was first exchanged. It stays until it expires, so that reuse is noticed.
    rotated_at INTEGER,
    created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX oauth_tokens_grant ON oauth_tokens (grant_id);
CREATE INDEX oauth_tokens_expiry ON oauth_tokens (expires_at);

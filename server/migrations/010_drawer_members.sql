-- The users whom the owner of a private drawer has chosen to share it with. A shared drawer has none.
CREATE TABLE drawer_members (
    drawer_id TEXT NOT NULL REFERENCES drawers (id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    PRIMARY KEY (drawer_id, user_id)
) STRICT;
CREATE INDEX drawer_members_user ON drawer_members (user_id);

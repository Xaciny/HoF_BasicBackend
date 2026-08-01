ALTER TABLE families ADD COLUMN invite_code TEXT;
UPDATE families SET invite_code = upper(substr(md5(random()::text || id::text), 1, 10)) WHERE invite_code IS NULL;
ALTER TABLE families ALTER COLUMN invite_code SET NOT NULL;
CREATE UNIQUE INDEX families_invite_code_uidx ON families(invite_code);

CREATE TYPE family_role AS ENUM ('admin', 'member');

CREATE TABLE family_memberships (
    family_id UUID NOT NULL REFERENCES families(id) ON DELETE CASCADE,
    user_id UUID NOT NULL,
    role family_role NOT NULL DEFAULT 'member',
    person_id UUID,
    joined_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (family_id, user_id),
    FOREIGN KEY (person_id, family_id) REFERENCES people(id, family_id) ON DELETE SET NULL
);

CREATE INDEX family_memberships_user_idx ON family_memberships(user_id);

CREATE TABLE memories (
    id UUID PRIMARY KEY,
    family_id UUID NOT NULL REFERENCES families(id) ON DELETE CASCADE,
    person_id UUID NOT NULL,
    author_user_id UUID NOT NULL,
    body TEXT NOT NULL CHECK (length(trim(body)) BETWEEN 1 AND 10000),
    occurred_on DATE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (person_id, family_id) REFERENCES people(id, family_id) ON DELETE CASCADE
);

CREATE INDEX memories_person_idx ON memories(person_id, created_at DESC);

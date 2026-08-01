CREATE TYPE relationship_kind AS ENUM ('parent_child', 'partner');

CREATE TABLE families (
    id UUID PRIMARY KEY,
    name TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 200),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE people (
    id UUID PRIMARY KEY,
    family_id UUID NOT NULL REFERENCES families(id) ON DELETE CASCADE,
    first_name TEXT NOT NULL CHECK (length(trim(first_name)) BETWEEN 1 AND 100),
    last_name TEXT CHECK (last_name IS NULL OR length(trim(last_name)) BETWEEN 1 AND 100),
    birth_date DATE,
    death_date DATE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (death_date IS NULL OR birth_date IS NULL OR death_date >= birth_date),
    UNIQUE (id, family_id)
);

CREATE INDEX people_family_id_idx ON people(family_id);

CREATE TABLE relationships (
    id UUID PRIMARY KEY,
    family_id UUID NOT NULL REFERENCES families(id) ON DELETE CASCADE,
    kind relationship_kind NOT NULL,
    person_a_id UUID NOT NULL,
    person_b_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (person_a_id <> person_b_id),
    FOREIGN KEY (person_a_id, family_id) REFERENCES people(id, family_id) ON DELETE CASCADE,
    FOREIGN KEY (person_b_id, family_id) REFERENCES people(id, family_id) ON DELETE CASCADE,
    UNIQUE (family_id, kind, person_a_id, person_b_id)
);

CREATE INDEX relationships_family_id_idx ON relationships(family_id);
CREATE INDEX relationships_person_a_idx ON relationships(person_a_id);
CREATE INDEX relationships_person_b_idx ON relationships(person_b_id);

COMMENT ON COLUMN relationships.person_a_id IS 'Parent for parent_child; smaller UUID for partner';
COMMENT ON COLUMN relationships.person_b_id IS 'Child for parent_child; larger UUID for partner';

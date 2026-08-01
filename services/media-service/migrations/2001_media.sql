CREATE TYPE media_kind AS ENUM ('photo', 'video', 'document');
CREATE TYPE media_status AS ENUM ('pending', 'ready');

CREATE TABLE media_assets (
    id UUID PRIMARY KEY,
    family_id UUID NOT NULL,
    person_id UUID,
    uploaded_by UUID NOT NULL,
    kind media_kind NOT NULL,
    status media_status NOT NULL DEFAULT 'pending',
    file_name TEXT NOT NULL,
    content_type TEXT NOT NULL,
    object_key TEXT NOT NULL UNIQUE,
    caption TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX media_assets_family_idx ON media_assets(family_id, created_at DESC);
CREATE INDEX media_assets_person_idx ON media_assets(person_id, created_at DESC);

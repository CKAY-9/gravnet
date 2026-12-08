-- S3 files deleted while their upload URL may still work (docs/STORAGE.md). A presigned PUT
-- can't be revoked, so bytes can still arrive at a deleted file's staging key until it
-- expires; nothing else would ever clear them. The upload sweeper deletes both keys once the
-- URL has expired, then the row. The upload rate limit counts these rows too, so deleting
-- uploads doesn't make room for more.
CREATE TABLE file_deletions (
    owner_id    BIGINT      NOT NULL,
    id          TEXT        NOT NULL,
    backend     TEXT        NOT NULL,
    key         TEXT        NOT NULL,
    uploaded_by BIGINT,
    -- When the upload started (`files.created_at`), which is when its URL was issued.
    created_at  TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (owner_id, id)
);

CREATE INDEX file_deletions_created_idx ON file_deletions (created_at);
CREATE INDEX file_deletions_uploader_idx ON file_deletions (uploaded_by, created_at DESC);

-- Every way a row goes (the delete route, sweeps, forum deletions, demo reset) is covered.
-- An hour is well past `storage::UPLOAD_TTL` (15 minutes): older uploads' URLs have expired.
CREATE FUNCTION files_record_deletion() RETURNS trigger AS $$
BEGIN
    IF OLD.backend = 's3' AND OLD.created_at > now() - interval '1 hour' THEN
        INSERT INTO file_deletions (owner_id, id, backend, key, uploaded_by, created_at)
        VALUES (OLD.owner_id, OLD.id, OLD.backend, OLD.key, OLD.uploaded_by, OLD.created_at)
        ON CONFLICT DO NOTHING;
    END IF;
    RETURN NULL;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER files_record_deletion
    AFTER DELETE ON files
    FOR EACH ROW EXECUTE FUNCTION files_record_deletion();

-- EXPORT-FRESHNESS-01 (thoth-pub/thoth#1101): a change to a work refreshes the
-- export freshness (`updated_at_with_relations`) of the works that list it as a
-- related work.
--
-- Why: the export of a work embeds the exported fields of every work it relates
-- to (`relations { relatedWork { ... } }` in `thoth-client/assets/queries.graphql`:
-- titles, abstracts, contributions, affiliations, imprint, dates, ...). The
-- export server keys its cache on the work's own `updated_at_with_relations`.
-- Every table that feeds a work already bumps that work, but nothing bumped the
-- works that embed it, so editing a chapter left the book's cached Crossref file
-- (and the hourly Crossref deposit selection) stale.
--
-- Rule: after `work.updated_at_with_relations` changes, every work that has this
-- work as the target of a relation row is bumped once, to the same
-- `current_timestamp`. `work_relation` rows are stored in mirrored pairs (see
-- `work_relation_active_passive_pair`), so the works that list W as a related
-- work are exactly `related_work_id` of the rows whose `relator_work_id` is W.
-- The bump does not cascade: while it runs, a transaction-local flag stops the
-- trigger from firing again for the works it bumped. Only `updated_at_with_relations`
-- moves on those works; their `updated_at` is unchanged.
--
-- No data is changed by this migration and no backfill is run: works whose
-- exports are cached now only refresh at their next change, as before.
-- Locking: CREATE TRIGGER takes SHARE ROW EXCLUSIVE on `work` for a moment;
-- `lock_timeout` 5 s fails the migration with nothing applied.

SET LOCAL lock_timeout = '5s';

CREATE OR REPLACE FUNCTION work_bump_related_works_updated_at_with_relations() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    -- A work bumped by this function must not bump its own related works.
    IF current_setting('thoth.bumping_related_works', true) = 'on' THEN
        RETURN NULL;
    END IF;

    PERFORM set_config('thoth.bumping_related_works', 'on', true);

    UPDATE work
    SET updated_at_with_relations = current_timestamp
    FROM work_relation
    WHERE work_relation.relator_work_id = NEW.work_id
      AND work.work_id = work_relation.related_work_id
      AND work.updated_at_with_relations IS DISTINCT FROM current_timestamp;

    PERFORM set_config('thoth.bumping_related_works', 'off', true);
    RETURN NULL;
END;
$$;

CREATE TRIGGER set_related_works_updated_at_with_relations
    AFTER UPDATE ON work
    FOR EACH ROW
    WHEN (NEW.updated_at_with_relations IS DISTINCT FROM OLD.updated_at_with_relations)
    EXECUTE FUNCTION work_bump_related_works_updated_at_with_relations();

-- An accessibility report belongs to a publication, like a publication file.
-- The rules for the other file types are unchanged.
ALTER TABLE file DROP CONSTRAINT file_type_check;
ALTER TABLE file
    ADD CONSTRAINT file_type_check CHECK (
        (file_type = 'frontcover' AND work_id IS NOT NULL AND publication_id IS NULL AND additional_resource_id IS NULL AND work_featured_video_id IS NULL)
        OR (file_type = 'publication' AND publication_id IS NOT NULL AND work_id IS NULL AND additional_resource_id IS NULL AND work_featured_video_id IS NULL)
        OR (file_type = 'accessibility_report' AND publication_id IS NOT NULL AND work_id IS NULL AND additional_resource_id IS NULL AND work_featured_video_id IS NULL)
        OR (file_type NOT IN ('frontcover', 'publication', 'accessibility_report') AND work_id IS NULL AND publication_id IS NULL
            AND ((additional_resource_id IS NOT NULL AND work_featured_video_id IS NULL)
                OR (work_featured_video_id IS NOT NULL AND additional_resource_id IS NULL)))
    );

ALTER TABLE file_upload DROP CONSTRAINT file_upload_type_check;
ALTER TABLE file_upload
    ADD CONSTRAINT file_upload_type_check CHECK (
        (file_type = 'frontcover' AND work_id IS NOT NULL AND publication_id IS NULL AND additional_resource_id IS NULL AND work_featured_video_id IS NULL)
        OR (file_type = 'publication' AND publication_id IS NOT NULL AND work_id IS NULL AND additional_resource_id IS NULL AND work_featured_video_id IS NULL)
        OR (file_type = 'accessibility_report' AND publication_id IS NOT NULL AND work_id IS NULL AND additional_resource_id IS NULL AND work_featured_video_id IS NULL)
        OR (file_type NOT IN ('frontcover', 'publication', 'accessibility_report') AND work_id IS NULL AND publication_id IS NULL
            AND ((additional_resource_id IS NOT NULL AND work_featured_video_id IS NULL)
                OR (work_featured_video_id IS NOT NULL AND additional_resource_id IS NULL)))
    );

-- At most one hosted accessibility report per publication.
CREATE UNIQUE INDEX file_accessibility_report_unique_idx
    ON file (publication_id) WHERE file_type = 'accessibility_report';

CREATE INDEX file_upload_accessibility_report_idx
    ON file_upload (publication_id) WHERE file_type = 'accessibility_report';

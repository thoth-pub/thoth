-- Lossy: the records of hosted accessibility reports are deleted (their objects
-- stay in the bucket), because the restored rules do not allow them.
DROP INDEX file_upload_accessibility_report_idx;
DROP INDEX file_accessibility_report_unique_idx;

DELETE FROM file WHERE file_type = 'accessibility_report';
DELETE FROM file_upload WHERE file_type = 'accessibility_report';

ALTER TABLE file DROP CONSTRAINT file_type_check;
ALTER TABLE file
    ADD CONSTRAINT file_type_check CHECK ((((file_type = 'frontcover'::public.file_type) AND (work_id IS NOT NULL) AND (publication_id IS NULL) AND (additional_resource_id IS NULL) AND (work_featured_video_id IS NULL)) OR ((file_type = 'publication'::public.file_type) AND (publication_id IS NOT NULL) AND (work_id IS NULL) AND (additional_resource_id IS NULL) AND (work_featured_video_id IS NULL)) OR ((file_type <> ALL (ARRAY['frontcover'::public.file_type, 'publication'::public.file_type])) AND (work_id IS NULL) AND (publication_id IS NULL) AND (((additional_resource_id IS NOT NULL) AND (work_featured_video_id IS NULL)) OR ((work_featured_video_id IS NOT NULL) AND (additional_resource_id IS NULL))))));

ALTER TABLE file_upload DROP CONSTRAINT file_upload_type_check;
ALTER TABLE file_upload
    ADD CONSTRAINT file_upload_type_check CHECK ((((file_type = 'frontcover'::public.file_type) AND (work_id IS NOT NULL) AND (publication_id IS NULL) AND (additional_resource_id IS NULL) AND (work_featured_video_id IS NULL)) OR ((file_type = 'publication'::public.file_type) AND (publication_id IS NOT NULL) AND (work_id IS NULL) AND (additional_resource_id IS NULL) AND (work_featured_video_id IS NULL)) OR ((file_type <> ALL (ARRAY['frontcover'::public.file_type, 'publication'::public.file_type])) AND (work_id IS NULL) AND (publication_id IS NULL) AND (((additional_resource_id IS NOT NULL) AND (work_featured_video_id IS NULL)) OR ((work_featured_video_id IS NOT NULL) AND (additional_resource_id IS NULL))))));

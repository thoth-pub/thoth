use crate::model::file::File;
use crate::model::work::{Work, WorkType};
use crate::model::work_featured_video::{
    NewWorkFeaturedVideo, PatchWorkFeaturedVideo, WorkFeaturedVideo,
};
use crate::model::Crud;
use crate::policy::{CreatePolicy, DeletePolicy, PolicyContext, UpdatePolicy};
use thoth_errors::{ThothError, ThothResult};

/// Write policies for `WorkFeaturedVideo`.
///
/// These policies are responsible for:
/// - enforcing publisher scoping
/// - preventing attachment to chapter records
/// - preventing manual update of auto-generated Thoth Hosting URLs
pub struct WorkFeaturedVideoPolicy;

fn ensure_work_is_book(db: &crate::db::PgPool, work_id: crate::model::Uuid) -> ThothResult<()> {
    let work = Work::from_id(db, &work_id)?;
    if work.work_type == WorkType::BookChapter {
        Err(ThothError::ChapterBookMetadataError)
    } else {
        Ok(())
    }
}

fn ensure_no_hosted_file(
    db: &crate::db::PgPool,
    work_featured_video_id: crate::model::Uuid,
) -> ThothResult<()> {
    let file = File::from_work_featured_video_id(db, &work_featured_video_id)?;
    if file.is_some() {
        Err(ThothError::HostedFileUrlEditError)
    } else {
        Ok(())
    }
}

impl CreatePolicy<NewWorkFeaturedVideo> for WorkFeaturedVideoPolicy {
    fn can_create<C: PolicyContext>(
        ctx: &C,
        data: &NewWorkFeaturedVideo,
        _params: (),
    ) -> ThothResult<()> {
        ctx.require_publisher_for(data)?;
        ensure_work_is_book(ctx.db(), data.work_id)
    }
}

impl UpdatePolicy<WorkFeaturedVideo, PatchWorkFeaturedVideo> for WorkFeaturedVideoPolicy {
    fn can_update<C: PolicyContext>(
        ctx: &C,
        current: &WorkFeaturedVideo,
        patch: &PatchWorkFeaturedVideo,
        _params: (),
    ) -> ThothResult<()> {
        ctx.require_publisher_for(current)?;
        ctx.require_publisher_for(patch)?;
        ensure_work_is_book(ctx.db(), current.work_id)?;
        ensure_work_is_book(ctx.db(), patch.work_id)?;

        if patch.url != current.url && !ctx.allow_hosted_file_url_update() {
            ensure_no_hosted_file(ctx.db(), current.work_featured_video_id)?;
        }
        Ok(())
    }
}

impl DeletePolicy<WorkFeaturedVideo> for WorkFeaturedVideoPolicy {
    fn can_delete<C: PolicyContext>(ctx: &C, current: &WorkFeaturedVideo) -> ThothResult<()> {
        ctx.require_publisher_for(current)?;
        ensure_work_is_book(ctx.db(), current.work_id)
    }
}

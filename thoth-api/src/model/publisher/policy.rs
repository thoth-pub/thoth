use crate::model::publisher::{NewPublisher, PatchPublisher, Publisher};
use crate::policy::{CreatePolicy, DeletePolicy, PolicyContext, UpdatePolicy};
use thoth_errors::ThothResult;

/// Write policies for `Publisher`.
///
/// Publisher records define tenancy boundaries. As such, write access is restricted to superusers.
pub struct PublisherPolicy;

impl CreatePolicy<NewPublisher> for PublisherPolicy {
    fn can_create<C: PolicyContext>(ctx: &C, _data: &NewPublisher, _params: ()) -> ThothResult<()> {
        ctx.require_superuser()?;
        Ok(())
    }
}

impl UpdatePolicy<Publisher, PatchPublisher> for PublisherPolicy {
    fn can_update<C: PolicyContext>(
        ctx: &C,
        current: &Publisher,
        patch: &PatchPublisher,
        _params: (),
    ) -> ThothResult<()> {
        ctx.require_publisher_for(current)?;
        ctx.require_publisher_for(patch)?;

        if patch.zitadel_id != current.zitadel_id {
            ctx.require_superuser()?;
        }

        Ok(())
    }
}

impl DeletePolicy<Publisher> for PublisherPolicy {
    fn can_delete<C: PolicyContext>(ctx: &C, _current: &Publisher) -> ThothResult<()> {
        ctx.require_superuser()?;
        Ok(())
    }
}

impl PublisherPolicy {
    /// Setting or clearing a publisher's metrics dashboard URL
    /// (`PUB-DASH-URL-01`) is superuser only: no publisher-scoped role, however
    /// broad, may write it, and it is denied before the database is touched.
    pub(crate) fn can_set_metrics_dashboard_url<C: PolicyContext>(ctx: &C) -> ThothResult<()> {
        ctx.require_superuser()?;
        Ok(())
    }

    /// Setting or clearing a publisher's CMS URL (thoth#1116) is
    /// superuser only, and is denied before the database is touched.
    pub(crate) fn can_set_cms_url<C: PolicyContext>(ctx: &C) -> ThothResult<()> {
        ctx.require_superuser()?;
        Ok(())
    }
}

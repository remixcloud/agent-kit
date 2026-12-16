//! Shared checks: who may change what, and which path manages an app.

use crate::Error;
use crate::app::{App, Source};
use crate::config::DEPLOY_FOLDER;
use crate::identity::Tenant;
use crate::repo::file_path;

/// Refuses a change when the person's role in the tenant cannot make one.
pub fn may_change(tenant: &Tenant) -> Result<(), Error> {
    if tenant.role.can_change() {
        Ok(())
    } else {
        Err(Error::Refused(format!(
            "your role in {} can read apps but not change them; ask an owner or admin of your organization",
            tenant.short_name()
        )))
    }
}

/// Refuses a direct change to an app the repo manages, naming the file to edit instead.
pub fn not_repo(app: &App) -> Result<(), Error> {
    if app.source() == Source::Repo {
        return Err(Error::Refused(format!(
            "{} {} is managed by your repo, so a direct change would be undone by the next deploy; edit {} in the repo instead (write_app_file writes it), then commit and push",
            app.kind,
            app.name,
            file_path(DEPLOY_FOLDER, &app.kind, &app.name)
        )));
    }
    Ok(())
}

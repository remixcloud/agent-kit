//! Shared checks: who may change what, and which path manages an app.

use crate::Error;
use crate::app::{App, Source};
use crate::config::DEPLOY_FOLDER;
use crate::repo::file_path;

use super::Scope;

/// Refuses a change when the person's role in the project cannot make one.
pub fn may_change(scope: &Scope) -> Result<(), Error> {
    if scope.role.can_change() {
        Ok(())
    } else {
        Err(Error::Refused(format!(
            "you may look at the apps in {} but not change them; ask an owner or admin of your organization",
            scope.project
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

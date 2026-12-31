//! Port of `server/src/services/teamCaptaincy.ts`.

use crate::auth::require::require_team_tx;
use crate::shared::errors::{AppResult, ErrorOptions, forbidden_error};
use crate::shared::schemas::{Member, User};
use rusqlite::Connection;

/// `requireCaptainOrAdmin(user, teamId, message, allowMember)`: admins pass
/// straight through. Anyone else must be an active member of the team and
/// its captain (or satisfy `allow_member`), otherwise this fails with a
/// `member.captain_required` error carrying `message`. Runs on the connection
/// of the write it guards, so the captaincy cannot change in between.
pub fn require_captain_or_admin(
    c: &Connection,
    user: &User,
    team_id: &str,
    message: &str,
    allow_member: Option<&dyn Fn(&Member) -> bool>,
) -> AppResult<()> {
    if user.admin == Some(true) {
        return Ok(());
    }
    let (_, member) = require_team_tx(c, &user.id, team_id)?;
    if member.captain == Some(true) || allow_member.is_some_and(|allow| allow(&member)) {
        return Ok(());
    }
    Err(forbidden_error(
        message,
        ErrorOptions::code("member.captain_required"),
    ))
}

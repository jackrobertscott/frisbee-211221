//! Ports of `server/src/auth/requireUser.ts`, `requireAccess.ts` and
//! `requireTeam.ts`.

use super::sessions::{digest_request, is_session_valid, token_from_request};
use crate::db::Db;
use crate::http::endpoint::Ctx;
use crate::shared::auth_access::AuthPoint;
use crate::shared::errors::{
    AppError, AppResult, ErrorOptions, forbidden_error, unauthorized_error,
};
use crate::shared::schemas::{Member, Session, Team, User};
use crate::tables::{MEMBER, SESSION, TEAM, USER};
use rusqlite::Connection;

/// `requireUser(req)`: the signed-in user and session, or 401.
pub async fn require_user(ctx: &Ctx) -> AppResult<(User, Session)> {
    let Some(auth) = digest_request(&ctx.headers, &ctx.config().jwt_secret) else {
        if token_from_request(&ctx.headers).is_some() {
            return Err(unauthorized_error(
                "Auth token is not valid.",
                ErrorOptions::code("auth.token_invalid"),
            ));
        }
        return Err(unauthorized_error(
            "Auth token not present on request.",
            ErrorOptions::code("auth.token_missing"),
        ));
    };
    let db = ctx.db();
    let (user, session) = tokio::try_join!(
        USER.maybe_one(db, User::ID.eq(&auth.user_id)),
        SESSION.maybe_one(db, Session::ID.eq(&auth.session_id)),
    )?;
    match (user, session) {
        (Some(user), Some(session))
            if is_session_valid(Some(&auth), Some(&session), crate::js::date::now_ms()) =>
        {
            Ok((user, session))
        }
        _ => Err(unauthorized_error(
            "Auth token is not valid.",
            ErrorOptions::code("auth.token_invalid"),
        )),
    }
}

/// `requireAccess(req, point)`: `requireUser` plus the point's admin/team rule.
pub async fn require_access(ctx: &Ctx, point: AuthPoint) -> AppResult<(User, Session)> {
    let (user, session) = require_user(ctx).await?;
    let rule = point.rule();
    let is_admin = user.admin == Some(true);
    if rule.admin && !is_admin {
        return Err(admin_required());
    }
    if rule.team && !is_admin {
        let member = MEMBER
            .maybe_one(
                ctx.db(),
                Member::USER_ID
                    .eq(&user.id)
                    .and_also(Member::PENDING.eq(false)),
            )
            .await?;
        if member.is_none() {
            return Err(forbidden_error(
                "Failed because user is not on a team.",
                ErrorOptions::code("auth.team_required"),
            ));
        }
    }
    Ok((user, session))
}

fn admin_required() -> AppError {
    forbidden_error(
        "Failed because user is not an admin.",
        ErrorOptions::code("auth.admin_required"),
    )
}

/// Re-reads the signed-in user inside a transaction, or 401 when the account
/// or session has gone since the request was authorised. Writes that depend on
/// who the user is check the returned record, not the one read earlier.
pub fn recheck_user(c: &Connection, user: &User, session: &Session) -> AppResult<User> {
    let session = SESSION.tx(c).maybe_one(
        &Session::ID
            .eq(&session.id)
            .and_also(Session::USER_ID.eq(&user.id)),
    )?;
    let user = USER.tx(c).maybe_one(&User::ID.eq(&user.id))?;
    match (user, session) {
        (Some(user), Some(session)) if session.ended != Some(true) => Ok(user),
        _ => Err(unauthorized_error(
            "Auth token is not valid.",
            ErrorOptions::code("auth.token_invalid"),
        )),
    }
}

/// [`recheck_user`] for writes only admins may make.
pub fn recheck_admin(c: &Connection, user: &User, session: &Session) -> AppResult<User> {
    let user = recheck_user(c, user, session)?;
    if user.admin != Some(true) {
        return Err(admin_required());
    }
    Ok(user)
}

/// `requireTeam(user, teamId)`: the team and the user's confirmed membership.
pub async fn require_team(db: &Db, user_id: &str, team_id: &str) -> AppResult<(Team, Member)> {
    let (user_id, team_id) = (user_id.to_string(), team_id.to_string());
    db.call(move |c| require_team_tx(c, &user_id, &team_id))
        .await
}

/// [`require_team`] on an open connection.
pub fn require_team_tx(c: &Connection, user_id: &str, team_id: &str) -> AppResult<(Team, Member)> {
    let team = TEAM.tx(c).get_one(&Team::ID.eq(team_id))?;
    let member = MEMBER.tx(c).maybe_one(
        &Member::TEAM_ID
            .eq(&team.id)
            .and_also(Member::USER_ID.eq(user_id))
            .and_also(Member::PENDING.eq(false)),
    )?;
    match member {
        Some(member) => Ok((team, member)),
        None => Err(forbidden_error(
            "User does not have sufficient access privileges.",
            ErrorOptions::code("team.access_forbidden"),
        )),
    }
}

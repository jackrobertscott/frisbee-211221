//! Port of `server/src/endpoints/Member.ts` — endpoints for
//! `shared/src/endpoints/MemberDef.ts` (`crate::shared::contract::member`).

use crate::auth::require::{recheck_user, require_team};
use crate::db::{Patch, Query};
use crate::http::endpoint::{Ctx, Endpoint};
use crate::js;
use crate::services::memberships::take_season_memberships;
use crate::services::team_captaincy::require_captain_or_admin;
use crate::services::user_email;
use crate::services::user_fields::select_public_user_fields;
use crate::shared::contract::member::{
    MEMBER_ACCEPT_OR_DECLINE, MEMBER_CREATE, MEMBER_LIST_OF_TEAM, MEMBER_LOOKUP_BY_EMAIL,
    MEMBER_REMOVE, MEMBER_REQUEST_CREATE, MEMBER_SET_CAPTAIN,
};
use crate::shared::errors::{AppResult, ErrorOptions, bad_request_error, conflict_error};
use crate::shared::schemas::{GenderMatching, Member, Team, User, UserPublic};
use crate::tables::{MEMBER, TEAM, USER};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::json;

const ADD_MEMBERS_MESSAGE: &str = "Failed: only the team captain can add members.";

#[derive(Serialize)]
struct ListOfTeamResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    current: Option<Member>,
    members: Vec<Member>,
    users: Vec<UserPublic>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LookupPayload {
    team_id: String,
    email: String,
}

#[derive(Serialize)]
struct LookupResult {
    exists: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    user: Option<UserPublic>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreatePayload {
    team_id: String,
    email: String,
    first_name: Option<String>,
    last_name: Option<String>,
    gender_matching: Option<GenderMatching>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AcceptOrDeclinePayload {
    member_id: String,
    accept: bool,
}

async fn list_of_team(team_id: String, ctx: Ctx) -> AppResult<ListOfTeamResult> {
    let (user, _) = ctx.require_access().await?;
    let db = ctx.db();
    let current = if user.admin != Some(true) {
        Some(require_team(db, &user.id, &team_id).await?.1)
    } else {
        MEMBER
            .maybe_one(
                db,
                Member::USER_ID
                    .eq(&user.id)
                    .and_also(Member::TEAM_ID.eq(&team_id)),
            )
            .await?
    };
    // pending and non-pending
    let members = MEMBER
        .get_many(db, Member::TEAM_ID.eq(&team_id), Query::new())
        .await?;
    let user_ids: Vec<String> = members.iter().map(|m| m.user_id.clone()).collect();
    let users = USER
        .get_many(db, User::ID.is_in(user_ids), Query::new())
        .await?;
    Ok(ListOfTeamResult {
        current,
        members,
        users: users.iter().map(select_public_user_fields).collect(),
    })
}

async fn lookup_by_email(payload: LookupPayload, ctx: Ctx) -> AppResult<LookupResult> {
    let (current, _) = ctx.require_access().await?;
    let user = ctx
        .db()
        .call(move |c| {
            require_captain_or_admin(c, &current, &payload.team_id, ADD_MEMBERS_MESSAGE, None)?;
            user_email::maybe_user_tx(c, &payload.email)
        })
        .await?;
    Ok(LookupResult {
        exists: user.is_some(),
        user: user.as_ref().map(select_public_user_fields),
    })
}

async fn create(payload: CreatePayload, ctx: Ctx) -> AppResult<Member> {
    let (current, session) = ctx.require_access().await?;
    let jwt_secret = ctx.config().jwt_secret.clone();
    ctx.db()
        .transaction(move |c| {
            let current = recheck_user(c, &current, &session)?;
            require_captain_or_admin(c, &current, &payload.team_id, ADD_MEMBERS_MESSAGE, None)?;
            let team = TEAM.tx(c).get_one(&Team::ID.eq(&payload.team_id))?;
            let user = match user_email::maybe_user_tx(c, &payload.email)? {
                Some(user) => user,
                None => create_member_user(c, &jwt_secret, payload)?,
            };
            let members = take_season_memberships(c, &user.id, &team.season_id)?;
            let (on_team, elsewhere): (Vec<_>, Vec<_>) = members
                .into_iter()
                .partition(|member| member.team_id == team.id);
            // merged accounts can hold memberships of several teams
            let allowed = match on_team.first() {
                Some(member) => !member.pending || elsewhere.iter().all(|other| other.pending),
                None => elsewhere.is_empty(),
            };
            if !allowed {
                return Err(conflict_error(
                    "User is already a member of another team.",
                    ErrorOptions::code("member.already_on_other_team"),
                ));
            }
            if let Some(member) = on_team.first() {
                return MEMBER.tx(c).update_one(
                    &Member::ID.eq(&member.id),
                    &Patch::new()
                        .set(Member::PENDING, false)
                        .set(Member::UPDATED_ON, js::date::now_iso()),
                );
            }
            MEMBER.tx(c).create_one(json!({
                "userId": user.id,
                "seasonId": team.season_id,
                "teamId": team.id,
                "pending": false,
            }))
        })
        .await
}

/// The new account for a member added by an email nobody uses yet.
fn create_member_user(c: &Connection, jwt_secret: &str, payload: CreatePayload) -> AppResult<User> {
    let first_name = payload.first_name.filter(|v| !js::trim(v).is_empty());
    let last_name = payload.last_name.filter(|v| !js::trim(v).is_empty());
    let (Some(first_name), Some(last_name), Some(gender_matching)) =
        (first_name, last_name, payload.gender_matching)
    else {
        return Err(bad_request_error(
            "First name, last name, and gender matching are required for a new user.",
            ErrorOptions::code("member.user_details_required"),
        ));
    };
    let emails = [user_email::create(jwt_secret, &payload.email, true, None)?];
    USER.tx(c).create_one(json!({
        "firstName": first_name,
        "lastName": last_name,
        "genderMatching": gender_matching,
        "termsAccepted": false,
        "emails": emails,
    }))
}

async fn remove(member_id: String, ctx: Ctx) -> AppResult<()> {
    let (user, session) = ctx.require_access().await?;
    ctx.db()
        .transaction(move |c| {
            let user = recheck_user(c, &user, &session)?;
            let Some(removed) = MEMBER.tx(c).maybe_one(&Member::ID.eq(&member_id))? else {
                return Ok(());
            };
            // members may leave
            let is_self = |member: &Member| member.id == removed.id;
            require_captain_or_admin(
                c,
                &user,
                &removed.team_id,
                "Failed: only the team captain can delete members.",
                Some(&is_self),
            )?;
            MEMBER.tx(c).delete_one(&Member::ID.eq(&removed.id))?;
            if removed.captain == Some(true) {
                promote_successor(c, &removed.team_id)?;
            }
            Ok(())
        })
        .await
}

/// Makes the longest-standing confirmed member captain when the team has none.
fn promote_successor(c: &Connection, team_id: &str) -> AppResult<()> {
    let confirmed = Member::TEAM_ID
        .eq(team_id)
        .and_also(Member::PENDING.eq(false));
    let captains = MEMBER
        .tx(c)
        .count(&confirmed.clone().and_also(Member::CAPTAIN.eq(true)))?;
    if captains > 0 {
        return Ok(());
    }
    let successor = MEMBER
        .tx(c)
        .maybe_one_sorted(&confirmed, &Query::new().sort([Member::CREATED_ON.asc()]))?;
    if let Some(successor) = successor {
        MEMBER.tx(c).update_one(
            &Member::ID.eq(&successor.id),
            &Patch::new().set(Member::CAPTAIN, true),
        )?;
    }
    Ok(())
}

async fn request_create(team_id: String, ctx: Ctx) -> AppResult<Member> {
    let (user, session) = ctx.require_access().await?;
    ctx.db()
        .transaction(move |c| {
            let user = recheck_user(c, &user, &session)?;
            let team = TEAM.tx(c).get_one(&Team::ID.eq(&team_id))?;
            let members = take_season_memberships(c, &user.id, &team.season_id)?;
            if members.iter().any(|member| member.team_id == team.id) {
                return Err(conflict_error(
                    "You have already requested membership to this team.",
                    ErrorOptions::code("member.request_exists"),
                ));
            }
            if !members.is_empty() {
                return Err(conflict_error(
                    "You have already requested membership to another team.",
                    ErrorOptions::code("member.request_exists"),
                ));
            }
            MEMBER.tx(c).create_one(json!({
                "seasonId": team.season_id,
                "teamId": team.id,
                "userId": user.id,
                "pending": true,
            }))
        })
        .await
}

async fn accept_or_decline(payload: AcceptOrDeclinePayload, ctx: Ctx) -> AppResult<()> {
    let (user, session) = ctx.require_access().await?;
    ctx.db()
        .transaction(move |c| {
            let user = recheck_user(c, &user, &session)?;
            let member = MEMBER.tx(c).get_one(&Member::ID.eq(&payload.member_id))?;
            require_captain_or_admin(
                c,
                &user,
                &member.team_id,
                "Failed: only the team captain can accept or deny members.",
                None,
            )?;
            if payload.accept {
                // merged accounts can hold memberships of several teams
                let elsewhere = take_season_memberships(c, &member.user_id, &member.season_id)?
                    .iter()
                    .any(|other| other.team_id != member.team_id && !other.pending);
                if member.pending && elsewhere {
                    return Err(conflict_error(
                        "User is already a member of another team.",
                        ErrorOptions::code("member.already_on_other_team"),
                    ));
                }
                MEMBER.tx(c).update_one(
                    &Member::ID.eq(&member.id),
                    &Patch::new().set(Member::PENDING, false),
                )?;
                return Ok(());
            }
            // someone else accepted the request first
            if !member.pending {
                return Err(conflict_error(
                    "This member has already been accepted.",
                    ErrorOptions::code("member.already_accepted"),
                ));
            }
            MEMBER.tx(c).delete_one(&Member::ID.eq(&member.id))?;
            Ok(())
        })
        .await
}

async fn set_captain(member_id: String, ctx: Ctx) -> AppResult<Member> {
    let (user, session) = ctx.require_access().await?;
    ctx.db()
        .transaction(move |c| {
            let user = recheck_user(c, &user, &session)?;
            let member = MEMBER.tx(c).get_one(&Member::ID.eq(&member_id))?;
            if member.captain == Some(true) {
                return Err(conflict_error(
                    "This member is already the captain of the team.",
                    ErrorOptions::code("member.already_captain"),
                ));
            }
            require_captain_or_admin(
                c,
                &user,
                &member.team_id,
                "Failed: only the team captain can perform this action.",
                None,
            )?;
            MEMBER.tx(c).update_many(
                &Member::TEAM_ID
                    .eq(&member.team_id)
                    .and_also(Member::CAPTAIN.eq(true)),
                &Patch::new().set(Member::CAPTAIN, false),
            )?;
            MEMBER.tx(c).update_one(
                &Member::ID.eq(&member.id),
                &Patch::new()
                    .set(Member::CAPTAIN, true)
                    .set(Member::PENDING, false),
            )
        })
        .await
}

/// The Member endpoints.
pub fn routes() -> Vec<Endpoint> {
    vec![
        Endpoint::new(&MEMBER_LIST_OF_TEAM, list_of_team),
        Endpoint::new(&MEMBER_LOOKUP_BY_EMAIL, lookup_by_email),
        Endpoint::new(&MEMBER_CREATE, create),
        Endpoint::new(&MEMBER_REMOVE, remove),
        Endpoint::new(&MEMBER_REQUEST_CREATE, request_create),
        Endpoint::new(&MEMBER_ACCEPT_OR_DECLINE, accept_or_decline),
        Endpoint::new(&MEMBER_SET_CAPTAIN, set_captain),
    ]
}

//! Port of `server/src/endpoints/Team.ts` — endpoints for
//! `shared/src/endpoints/TeamDef.ts` (`crate::shared::contract::team`).

use crate::auth::require::{recheck_admin, recheck_user, require_team_tx};
use crate::db::Patch;
use crate::http::endpoint::{Ctx, Endpoint};
use crate::services::memberships::take_season_memberships;
use crate::shared::contract::team::{
    TEAM_CREATE, TEAM_CURRENT_CREATE, TEAM_CURRENT_UPDATE, TEAM_DELETE, TEAM_UPDATE,
};
use crate::shared::errors::{
    AppResult, ErrorOptions, bad_request_error, conflict_error, forbidden_error,
};
use crate::shared::schemas::{Member, Season, Team, User};
use crate::tables::{MEMBER, SEASON, TEAM, USER};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

#[derive(Serialize)]
struct CurrentCreateResult {
    team: Team,
    member: Member,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TeamIdPayload {
    team_id: String,
}

/// The string field `key` of a validated payload object.
fn string_field(payload: &Map<String, Value>, key: &str) -> String {
    payload
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Splits `teamId` off an update payload, leaving the fields to set.
fn take_team_id(payload: &mut Map<String, Value>) -> String {
    match payload.remove("teamId") {
        Some(Value::String(id)) => id,
        _ => String::new(),
    }
}

async fn current_create(payload: Map<String, Value>, ctx: Ctx) -> AppResult<CurrentCreateResult> {
    let (user, session) = ctx.require_access().await?;
    ctx.db()
        .transaction(move |c| {
            let user = recheck_user(c, &user, &session)?;
            let season = SEASON
                .tx(c)
                .get_one(&Season::ID.eq(string_field(&payload, "seasonId")))?;
            if !season.sign_up_open {
                return Err(bad_request_error(
                    "Season is not currently open for new team sign ups.",
                    ErrorOptions::code("team.signup_closed"),
                ));
            }
            if !take_season_memberships(c, &user.id, &season.id)?.is_empty() {
                return Err(conflict_error(
                    "User is already a member of another team.",
                    ErrorOptions::code("member.already_on_other_team"),
                ));
            }
            let team = TEAM.tx(c).create_one(payload)?;
            let member = MEMBER.tx(c).create_one(json!({
                "userId": user.id,
                "seasonId": team.season_id,
                "teamId": team.id,
                "captain": true,
                "pending": false,
            }))?;
            USER.tx(c).update_one(
                &User::ID.eq(&user.id),
                &Patch::new().set(User::LAST_SEASON_ID, season.id),
            )?;
            Ok(CurrentCreateResult { team, member })
        })
        .await
}

async fn current_update(mut payload: Map<String, Value>, ctx: Ctx) -> AppResult<Team> {
    let (user, session) = ctx.require_access().await?;
    let team_id = take_team_id(&mut payload);
    ctx.db()
        .transaction(move |c| {
            let user = recheck_user(c, &user, &session)?;
            // only matches confirmed members, so pending requests fail here
            let (team, member) = require_team_tx(c, &user.id, &team_id)?;
            if member.captain != Some(true) {
                return Err(forbidden_error(
                    "Only the team captain can update team information.",
                    ErrorOptions::code("team.captain_required"),
                ));
            }
            TEAM.tx(c).update_one(
                &Team::ID.eq(&team.id),
                &Patch::from_object(payload).set(Team::UPDATED_ON, crate::js::date::now_iso()),
            )
        })
        .await
}

async fn create(payload: Map<String, Value>, ctx: Ctx) -> AppResult<Team> {
    let (user, session) = ctx.require_access().await?;
    ctx.db()
        .transaction(move |c| {
            recheck_admin(c, &user, &session)?;
            SEASON
                .tx(c)
                .get_one(&Season::ID.eq(string_field(&payload, "seasonId")))?;
            TEAM.tx(c).create_one(payload)
        })
        .await
}

async fn update(mut payload: Map<String, Value>, ctx: Ctx) -> AppResult<Team> {
    ctx.require_access().await?;
    let team_id = take_team_id(&mut payload);
    let team = TEAM.get_one(ctx.db(), Team::ID.eq(team_id)).await?;
    TEAM.update_one(
        ctx.db(),
        Team::ID.eq(&team.id),
        Patch::from_object(payload).set(Team::UPDATED_ON, crate::js::date::now_iso()),
    )
    .await
}

async fn delete(payload: TeamIdPayload, ctx: Ctx) -> AppResult<()> {
    ctx.require_access().await?;
    ctx.db()
        .transaction(move |c| {
            MEMBER
                .tx(c)
                .delete_many(&Member::TEAM_ID.eq(&payload.team_id))?;
            TEAM.tx(c).delete_one(&Team::ID.eq(&payload.team_id))?;
            Ok(())
        })
        .await
}

/// The Team endpoints.
pub fn routes() -> Vec<Endpoint> {
    vec![
        Endpoint::new(&TEAM_CURRENT_CREATE, current_create),
        Endpoint::new(&TEAM_CURRENT_UPDATE, current_update),
        Endpoint::new(&TEAM_CREATE, create),
        Endpoint::new(&TEAM_UPDATE, update),
        Endpoint::new(&TEAM_DELETE, delete),
    ]
}

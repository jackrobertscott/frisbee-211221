//! Port of `server/src/endpoints/Fixture.ts` — endpoints for
//! `shared/src/endpoints/FixtureDef.ts` (`crate::shared::contract::fixture`).

use crate::auth::require::recheck_admin;
use crate::db::{Patch, Query};
use crate::http::endpoint::{Ctx, Endpoint};
use crate::js;
use crate::services::fixture_schedule::{
    DateAdjustment, DateDirection, DateUnit, FixtureSlot, RoundPlanInput,
    assert_teams_can_be_scheduled, plan_fixture_rounds, shift_fixture_date,
};
use crate::shared::contract::fixture::{
    FIXTURE_ADJUST_MULTIPLE, FIXTURE_CREATE, FIXTURE_DELETE, FIXTURE_GENERATE, FIXTURE_UPDATE,
};
use crate::shared::errors::AppResult;
use crate::shared::schemas::{Fixture, Season, Team};
use crate::tables::{FIXTURE, SEASON, TEAM};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeletePayload {
    fixture_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AdjustMultiplePayload {
    season_id: String,
    reference_fixture_id: String,
    amount: f64,
    unit: DateUnit,
    direction: DateDirection,
}

#[derive(Serialize)]
struct CountResult {
    count: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeneratePayload {
    season_id: String,
    starting_date: String,
    round_count: f64,
    slots: Vec<FixtureSlot>,
}

async fn create(mut payload: Map<String, Value>, ctx: Ctx) -> AppResult<Fixture> {
    let (user, session) = ctx.require_access().await?;
    let season_id = payload
        .get("seasonId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    ctx.db()
        .transaction(move |c| {
            let user = recheck_admin(c, &user, &session)?;
            SEASON.tx(c).get_one(&Season::ID.eq(season_id))?;
            payload.insert("userId".into(), Value::String(user.id));
            FIXTURE.tx(c).create_one(payload)
        })
        .await
}

async fn update(mut payload: Map<String, Value>, ctx: Ctx) -> AppResult<Fixture> {
    ctx.require_access().await?;
    let fixture_id = match payload.remove("fixtureId") {
        Some(Value::String(id)) => id,
        _ => String::new(),
    };
    FIXTURE
        .update_one(
            ctx.db(),
            Fixture::ID.eq(fixture_id),
            Patch::from_object(payload).set(Fixture::UPDATED_ON, js::date::now_iso()),
        )
        .await
}

async fn delete(payload: DeletePayload, ctx: Ctx) -> AppResult<()> {
    ctx.require_access().await?;
    FIXTURE
        .delete_one(ctx.db(), Fixture::ID.eq(payload.fixture_id))
        .await?;
    Ok(())
}

async fn adjust_multiple(payload: AdjustMultiplePayload, ctx: Ctx) -> AppResult<CountResult> {
    let (user, session) = ctx.require_access().await?;
    let adjustment = DateAdjustment {
        amount: payload.amount as i64,
        unit: payload.unit,
        direction: payload.direction,
    };
    ctx.db()
        .transaction(move |c| {
            recheck_admin(c, &user, &session)?;
            let reference = FIXTURE.tx(c).get_one(
                &Fixture::ID
                    .eq(&payload.reference_fixture_id)
                    .and_also(Fixture::SEASON_ID.eq(&payload.season_id)),
            )?;
            let from = js::date::normalize(&reference.date).unwrap_or(reference.date);
            let fixtures = FIXTURE.tx(c).get_many(
                &Fixture::SEASON_ID
                    .eq(&payload.season_id)
                    .and_also(Fixture::DATE.gte(from)),
                &Query::new().sort([Fixture::DATE.asc()]),
            )?;
            for fixture in &fixtures {
                FIXTURE.tx(c).update_one(
                    &Fixture::ID.eq(&fixture.id),
                    &Patch::new()
                        .set(
                            Fixture::DATE,
                            shift_fixture_date(&fixture.date, &adjustment),
                        )
                        .set(Fixture::UPDATED_ON, js::date::now_iso()),
                )?;
            }
            Ok(CountResult {
                count: fixtures.len(),
            })
        })
        .await
}

async fn generate(payload: GeneratePayload, ctx: Ctx) -> AppResult<()> {
    let (user, session) = ctx.require_access().await?;
    ctx.db()
        .transaction(move |c| {
            let user = recheck_admin(c, &user, &session)?;
            let season = SEASON.tx(c).get_one(&Season::ID.eq(&payload.season_id))?;
            let teams = TEAM
                .tx(c)
                .get_many(&Team::SEASON_ID.eq(&season.id), &Query::new())?;
            let divisions: Vec<Option<f64>> = teams.iter().map(|team| team.division).collect();
            assert_teams_can_be_scheduled(&divisions, payload.slots.len())?;
            let existing_fixtures = FIXTURE.tx(c).get_many(
                &Fixture::SEASON_ID.eq(&season.id),
                &Query::new().sort([Fixture::DATE.asc()]),
            )?;
            let new_fixtures = plan_fixture_rounds(&RoundPlanInput {
                season_id: &season.id,
                user_id: &user.id,
                starting_date: &payload.starting_date,
                round_count: payload.round_count as usize,
                slots: &payload.slots,
                teams: &teams,
                existing_fixtures: &existing_fixtures,
            })?;
            if !new_fixtures.is_empty() {
                FIXTURE.tx(c).create_many(&new_fixtures)?;
            }
            Ok(())
        })
        .await
}

/// The Fixture endpoints.
pub fn routes() -> Vec<Endpoint> {
    vec![
        Endpoint::new(&FIXTURE_CREATE, create),
        Endpoint::new(&FIXTURE_UPDATE, update),
        Endpoint::new(&FIXTURE_DELETE, delete),
        Endpoint::new(&FIXTURE_ADJUST_MULTIPLE, adjust_multiple),
        Endpoint::new(&FIXTURE_GENERATE, generate),
    ]
}

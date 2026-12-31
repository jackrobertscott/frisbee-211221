//! A player's memberships within one season.

use crate::db::Query;
use crate::shared::errors::AppResult;
use crate::shared::schemas::{Member, Team};
use crate::tables::{MEMBER, TEAM};
use rusqlite::Connection;

/// The user's memberships (pending or confirmed) of teams in the season.
/// Memberships left behind by a deleted team are removed along the way, so
/// they can't stop the user from joining another team.
pub fn take_season_memberships(
    c: &Connection,
    user_id: &str,
    season_id: &str,
) -> AppResult<Vec<Member>> {
    let mut members = Vec::new();
    for member in MEMBER.tx(c).get_many(
        &Member::USER_ID
            .eq(user_id)
            .and_also(Member::SEASON_ID.eq(season_id)),
        &Query::new(),
    )? {
        if TEAM.tx(c).count(&Team::ID.eq(&member.team_id))? > 0 {
            members.push(member);
        } else {
            MEMBER.tx(c).delete_one(&Member::ID.eq(&member.id))?;
        }
    }
    Ok(members)
}

//! Port of `server/src/services/userEmail.ts`: email address management and
//! security codes (sent by SES in production, logged in development).

use crate::app::{AppState, SentCode};
use crate::auth::{attempt_limit, hash};
use crate::db::{Db, Patch};
use crate::js;
use crate::log;
use crate::shared::errors::{
    AppError, AppResult, ErrorOptions, bad_request_error, conflict_error, not_found_error,
};
use crate::shared::schemas::{AttemptKind, Member, User, UserEmail};
use crate::shared::utils::regex as shared_regex;
use crate::tables::{MEMBER, USER};
use crate::utils::html;
use crate::utils::mail::MailMessage;
use crate::utils::random::random_string;
use rusqlite::Connection;
use serde_json::{Map, Value};

const CODE_EXPIRED_MESSAGE: &str = "Your code has expired. A new code has been sent to your email.";
const CODE_TTL_MS: i64 = 10 * 60 * 1000;

/// Removes dashes and spaces, trims and upper-cases a code.
pub fn normalize_code(value: &str) -> String {
    let joined: String = value
        .split('-')
        .collect::<Vec<_>>()
        .join("")
        .split(' ')
        .collect::<Vec<_>>()
        .join("");
    js::trim(&joined).to_uppercase()
}

fn is_hashed_code(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The index of `email` on `user`, or `user.email_not_found` (404).
pub fn require_email_index(user: &User, email: &str) -> AppResult<usize> {
    user.emails
        .iter()
        .position(|item| shared_regex::equals_ci(email, &item.value))
        .ok_or_else(|| {
            not_found_error(
                "Email does not exist on user.",
                ErrorOptions::code("user.email_not_found"),
            )
        })
}

/// `userEmail.isValueValid(email)`.
pub fn is_value_valid(email: &str) -> bool {
    shared_regex::email().is_match(js::trim(email))
}

/// `userEmail.sanitizeValue(email)`: the trimmed email when valid.
pub fn sanitize_value(email: &str) -> Option<String> {
    let value = js::trim(email);
    (!value.is_empty() && is_value_valid(value)).then(|| value.to_string())
}

/// `userEmail.assertValueValid(email)`.
pub fn assert_value_valid(email: &str) -> AppResult<String> {
    sanitize_value(email).ok_or_else(|| {
        bad_request_error(
            "Email must be a valid email address.",
            ErrorOptions::code("user.email_invalid"),
        )
    })
}

/// `userEmail.sanitize(emails)`: drops invalid entries, trims values and makes
/// the first email primary when none is.
pub fn sanitize(emails: Option<&Value>) -> Vec<Value> {
    let Some(Value::Array(items)) = emails else {
        return Vec::new();
    };
    let mut sanitized: Vec<Map<String, Value>> = Vec::new();
    for item in items {
        let Value::Object(email) = item else { continue };
        let value = email
            .get("value")
            .and_then(Value::as_str)
            .map(js::trim)
            .unwrap_or("");
        if value.is_empty() || !is_value_valid(value) {
            continue;
        }
        let mut entry = email.clone();
        entry.insert("value".into(), Value::String(value.to_string()));
        sanitized.push(entry);
    }
    let has_primary = sanitized
        .iter()
        .any(|e| e.get("primary").is_some_and(|p| p.as_bool() == Some(true)));
    if !has_primary && let Some(first) = sanitized.first_mut() {
        first.insert("primary".into(), Value::Bool(true));
    }
    sanitized.into_iter().map(Value::Object).collect()
}

/// `userEmail.maybeUser(email)`: the user with this email (case-insensitive).
pub async fn maybe_user(db: &Db, email: &str) -> AppResult<Option<User>> {
    let email = email.to_string();
    db.call(move |c| maybe_user_tx(c, &email)).await
}

/// [`maybe_user`] on an open connection. Inserting an email checks for its
/// owner in the same transaction, so two accounts can't both take it.
pub fn maybe_user_tx(c: &Connection, email: &str) -> AppResult<Option<User>> {
    let value = js::trim(email).to_string();
    USER.tx(c)
        .maybe_one(&User::EMAILS.any(UserEmail::VALUE.eq_ci(value)))
}

/// The conflict for a new account whose email is taken.
pub fn already_exists(email: &str) -> AppError {
    conflict_error(
        format!("User already exists with email \"{email}\"."),
        ErrorOptions::code("user.email_exists"),
    )
}

/// Creates a user from a validated `body`, unless `email` is already in use.
pub async fn create_user(db: &Db, email: String, body: Value) -> AppResult<User> {
    db.transaction(move |c| {
        if maybe_user_tx(c, &email)?.is_some() {
            return Err(already_exists(&email));
        }
        USER.tx(c).create_one(body)
    })
    .await
}

/// Takes back an account whose first code could not be sent, so the person can
/// sign up again. Keeps it when it has been used in the meantime.
pub async fn undo_create_user(db: &Db, created: &User) -> AppResult<()> {
    let user_id = created.id.clone();
    let codes: Vec<String> = created.emails.iter().map(|e| e.code.clone()).collect();
    db.transaction(move |c| {
        let Some(user) = USER.tx(c).maybe_one(&User::ID.eq(&user_id))? else {
            return Ok(());
        };
        let untouched = user.password.is_none()
            && user.emails.iter().map(|e| &e.code).eq(codes.iter())
            && user.emails.iter().all(|e| !e.verified)
            && MEMBER.tx(c).count(&Member::USER_ID.eq(&user_id))? == 0;
        if untouched {
            USER.tx(c).delete_one(&User::ID.eq(&user_id))?;
        }
        Ok(())
    })
    .await
}

/// `userEmail.create(email, primary, code)`: a new unverified email whose
/// code (random unless given) is stored as an HMAC digest.
pub fn create(
    secret: &str,
    email: &str,
    primary: bool,
    code: Option<&str>,
) -> AppResult<UserEmail> {
    let value = assert_value_valid(email)?;
    let raw_code = normalize_code(&code.map(str::to_string).unwrap_or_else(|| random_string(8)));
    Ok(UserEmail {
        value,
        verified: false,
        code: hash::digest(secret, &raw_code),
        created_on: js::date::now_iso(),
        primary,
    })
}

/// `userEmail.primary(user)`: the primary email, or the first one.
pub fn primary(user: &User) -> Option<&UserEmail> {
    user.emails
        .iter()
        .find(|email| email.primary)
        .or_else(|| user.emails.first())
}

/// `userEmail.get(user, email)`.
pub fn get<'a>(user: &'a User, email: &str) -> Option<&'a UserEmail> {
    user.emails
        .iter()
        .find(|item| shared_regex::equals_ci(email, &item.value))
}

/// Replaces the user's emails with `edit`'s result. The whole list is stored
/// at once, so `edit` works on the latest user, read in the same transaction.
async fn edit_emails(
    db: &Db,
    user: &User,
    edit: impl FnOnce(&Connection, &User) -> AppResult<Vec<UserEmail>> + Send + 'static,
) -> AppResult<User> {
    let user_id = user.id.clone();
    db.transaction(move |c| {
        let user = USER.tx(c).get_one(&User::ID.eq(&user_id))?;
        let emails = edit(c, &user)?;
        USER.tx(c).update_one(
            &User::ID.eq(&user_id),
            &Patch::new().set_list(&User::EMAILS, &emails),
        )
    })
    .await
}

/// Fails when this user or another one already has the email.
fn assert_email_unused(c: &Connection, user: &User, email: &str) -> AppResult<()> {
    let message = if get(user, email).is_some() {
        "Email already exists on this user."
    } else if maybe_user_tx(c, email)?.is_some() {
        "Another account already has this email."
    } else {
        return Ok(());
    };
    Err(conflict_error(
        message,
        ErrorOptions::code("user.email_exists"),
    ))
}

/// `userEmail.add(user, email)`: adds an unverified email and sends its code.
/// `authorize` runs in the transaction that adds it. The email is added before
/// the code is sent, so a request that loses the email to another one never
/// sends a code that can't work.
pub async fn add(
    state: &AppState,
    user: &User,
    email: &str,
    authorize: impl FnOnce(&Connection) -> AppResult<()> + Send + 'static,
) -> AppResult<User> {
    let value = assert_value_valid(email)?;
    let code = new_code();
    let item = create(&state.config.jwt_secret, &value, false, Some(&code))?;
    let added = item.clone();
    let next = edit_emails(&state.db, user, move |c, user| {
        authorize(c)?;
        assert_email_unused(c, user, &added.value)?;
        let mut emails = user.emails.clone();
        emails.push(added);
        Ok(emails)
    })
    .await?;
    if let Err(error) = deliver_code(state, &value, &user.first_name, "Verify Email", &code).await {
        // take it back so adding it can be retried, unless it is in use by now
        edit_emails(&state.db, user, move |_, user| {
            let mut emails = user.emails.clone();
            if emails.len() > 1 {
                emails.retain(|email| email.verified || email.code != item.code);
            }
            if !emails.iter().any(|email| email.primary)
                && let Some(first) = emails.first_mut()
            {
                first.primary = true;
            }
            Ok(emails)
        })
        .await?;
        return Err(error);
    }
    Ok(next)
}

/// `userEmail.remove(user, email)`: keeps at least one email and moves
/// primary to the next one when the primary is removed.
pub async fn remove(db: &Db, user: &User, email: &str) -> AppResult<User> {
    let email = email.to_string();
    edit_emails(db, user, move |_, user| {
        let mut emails = user.emails.clone();
        let index = require_email_index(user, &email)?;
        if emails.len() <= 1 {
            return Err(bad_request_error(
                "User must retain at least one email.",
                ErrorOptions::code("user.email_required"),
            ));
        }
        let was_primary = emails[index].primary;
        emails.remove(index);
        if was_primary && !emails.iter().any(|e| e.primary) {
            emails[0].primary = true;
        }
        Ok(emails)
    })
    .await
}

/// `userEmail.verify(user, email)`: marks it verified and replaces the used
/// code so it cannot be replayed within its expiry window. `user` is the
/// record the submitted code was checked against: when the code was used or
/// replaced since, this fails and changes nothing. Also stores `password`, an
/// already hashed new password, when given.
pub async fn verify(
    state: &AppState,
    user: &User,
    email: &str,
    password: Option<String>,
) -> AppResult<User> {
    let email = email.to_string();
    let checked_code = user.emails[require_email_index(user, &email)?].code.clone();
    let used_code = hash::digest(&state.config.jwt_secret, &random_string(32));
    let user_id = user.id.clone();
    state
        .db
        .transaction(move |c| {
            let user = USER.tx(c).get_one(&User::ID.eq(&user_id))?;
            let mut emails = user.emails.clone();
            let index = require_email_index(&user, &email)?;
            if emails[index].code != checked_code {
                return Err(code_invalid());
            }
            emails[index].verified = true;
            emails[index].code = used_code;
            let mut patch = Patch::new().set_list(&User::EMAILS, &emails);
            if let Some(password) = password {
                patch = patch.set(User::PASSWORD, password);
            }
            USER.tx(c).update_one(&User::ID.eq(&user_id), &patch)
        })
        .await
}

/// `userEmail.verifiedSet(user, email, verified)`.
pub async fn verified_set(db: &Db, user: &User, email: &str, verified: bool) -> AppResult<User> {
    let email = email.to_string();
    edit_emails(db, user, move |_, user| {
        let mut emails = user.emails.clone();
        emails[require_email_index(user, &email)?].verified = verified;
        Ok(emails)
    })
    .await
}

/// `userEmail.primarySet(user, email)`.
pub async fn primary_set(db: &Db, user: &User, email: &str) -> AppResult<User> {
    let email = email.to_string();
    edit_emails(db, user, move |_, user| {
        let index = require_email_index(user, &email)?;
        let mut emails = user.emails.clone();
        for (i, item) in emails.iter_mut().enumerate() {
            item.primary = i == index;
        }
        Ok(emails)
    })
    .await
}

/// `userEmail.codeSendSave(user, email, subject)`.
pub async fn code_send_save(
    state: &AppState,
    user: &User,
    email: &str,
    subject: &str,
) -> AppResult<User> {
    let code = code_send(state, email, &user.first_name, subject).await?;
    code_save(state, user, email, &code).await
}

/// The HTML body of a security code email.
pub fn code_email_html(first_name: &str, code_sliced: &str) -> String {
    let template = format!(
        "\n        Hey {},<br/><br/>\n        Your code is:<br/><br/>\n        <strong>{code_sliced}</strong><br/><br/>\n        The code will expire in 10 minutes.<br/><br/>\n        Have a nice day.\n      ",
        html::escape(first_name)
    );
    let lines: Vec<&str> = template.split('\n').map(js::trim).collect();
    js::trim(&lines.join("\n")).to_string()
}

/// `userEmail.codeSend(email, firstName, subject)`: a new code, emailed in
/// production and logged (and recorded for tests) in development.
pub async fn code_send(
    state: &AppState,
    email: &str,
    first_name: &str,
    subject: &str,
) -> AppResult<String> {
    let code = new_code();
    deliver_code(state, email, first_name, subject, &code).await?;
    Ok(code)
}

/// A random security code.
pub fn new_code() -> String {
    normalize_code(&random_string(8))
}

/// Sends `code` the way [`code_send`] does.
pub async fn deliver_code(
    state: &AppState,
    email: &str,
    first_name: &str,
    subject: &str,
    code: &str,
) -> AppResult<()> {
    let code_sliced = format!("{}-{}", &code[..4], &code[4..8]);
    if !state.config.is_production {
        log::log(format!(
            "[security-code] {subject} {email} {code_sliced} (email delivery skipped in development)"
        ));
        state.security_codes.record(SentCode {
            subject: subject.into(),
            email: email.into(),
            code: code_sliced,
        });
        return Ok(());
    }
    state
        .mailer
        .send(MailMessage {
            to: vec![email.to_string()],
            subject: subject.to_string(),
            html: Some(code_email_html(first_name, &code_sliced)),
            ..Default::default()
        })
        .await
        .map(|_| ())
}

/// `userEmail.codeSave(user, email, code)`.
pub async fn code_save(state: &AppState, user: &User, email: &str, code: &str) -> AppResult<User> {
    let email = email.to_string();
    let code = hash::digest(&state.config.jwt_secret, &normalize_code(code));
    edit_emails(&state.db, user, move |_, user| {
        let index = require_email_index(user, &email)?;
        let mut emails = user.emails.clone();
        emails[index].code = code;
        emails[index].created_on = js::date::now_iso();
        Ok(emails)
    })
    .await
}

fn code_invalid() -> AppError {
    bad_request_error(
        "Code is incorrect.",
        ErrorOptions::code("user.code_invalid"),
    )
}

/// `userEmail.isCodeEqual(user, email, code)`: hashed codes compare by
/// digest; legacy plain-text codes directly.
pub fn is_code_equal(secret: &str, user: &User, email: &str, code: &str) -> AppResult<bool> {
    let data = &user.emails[require_email_index(user, email)?];
    let normalized = normalize_code(code);
    Ok(if is_hashed_code(&data.code) {
        hash::equals(secret, &normalized, &data.code)
    } else {
        data.code == normalized
    })
}

/// `userEmail.isCodeExpired(user, email)`: older than 10 minutes.
pub fn is_code_expired(user: &User, email: &str) -> AppResult<bool> {
    let data = &user.emails[require_email_index(user, email)?];
    Ok(js::date::parse(&data.created_on)
        .is_some_and(|created| js::date::now_ms() > created + CODE_TTL_MS))
}

/// Replaces and sends the expired code on `user`. Does nothing when another
/// request already replaced it, so the code that one sent keeps working.
async fn replace_expired_code(
    state: &AppState,
    user: &User,
    email: &str,
    subject: &str,
) -> AppResult<()> {
    let expired = user.emails[require_email_index(user, email)?].clone();
    let code = new_code();
    let mut replacement = expired.clone();
    replacement.code = hash::digest(&state.config.jwt_secret, &code);
    replacement.created_on = js::date::now_iso();
    if !swap_code(state, user, &expired, &replacement).await? {
        return Ok(());
    }
    if let Err(error) = deliver_code(state, email, &user.first_name, subject, &code).await {
        // the expired code can then be used again to ask for another
        swap_code(state, user, &replacement, &expired).await?;
        return Err(error);
    }
    Ok(())
}

/// Replaces `from`'s code with `to`'s and returns true, or does nothing when
/// the stored code is no longer `from`'s.
async fn swap_code(
    state: &AppState,
    user: &User,
    from: &UserEmail,
    to: &UserEmail,
) -> AppResult<bool> {
    let (user_id, from, to) = (user.id.clone(), from.clone(), to.clone());
    state
        .db
        .transaction(move |c| {
            let user = USER.tx(c).get_one(&User::ID.eq(&user_id))?;
            let mut emails = user.emails;
            let Some(item) = emails.iter_mut().find(|item| item.code == from.code) else {
                return Ok(false);
            };
            item.code = to.code;
            item.created_on = to.created_on;
            USER.tx(c).update_one(
                &User::ID.eq(&user_id),
                &Patch::new().set_list(&User::EMAILS, &emails),
            )?;
            Ok(true)
        })
        .await
}

/// `userEmail.assertCodeValid(...)`: checks a submitted code. An expired code
/// costs a delivery attempt and is replaced by a fresh one sent with
/// `expired_subject`.
pub async fn assert_code_valid(
    state: &AppState,
    user: &User,
    email: &str,
    code: &str,
    ip: &str,
    expired_subject: &str,
) -> AppResult<()> {
    if !is_code_equal(&state.config.jwt_secret, user, email, code)? {
        return Err(code_invalid());
    }
    if is_code_expired(user, email)? {
        attempt_limit::consume(&state.db, AttemptKind::Delivery, email, ip).await?;
        replace_expired_code(state, user, email, expired_subject).await?;
        return Err(bad_request_error(
            CODE_EXPIRED_MESSAGE,
            ErrorOptions::code("user.code_expired"),
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "user_email_tests.rs"]
mod tests;

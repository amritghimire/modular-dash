use axum::{
    extract::State,
    http::HeaderMap,
    response::{IntoResponse, Redirect, Response},
};

use crate::{
    auth::{Identity, MaybeUser, Status},
    AppState,
};

#[derive(Debug, PartialEq, Eq)]
enum HomeDestination {
    Guest,
    Dashboard,
    Account,
}

fn home_destination(user: Option<&Identity>) -> HomeDestination {
    match user {
        None => HomeDestination::Guest,
        Some(user) if user.status == Status::Active && !user.must_change_password => {
            HomeDestination::Dashboard
        }
        Some(_) => HomeDestination::Account,
    }
}

/// `/`: the Paper for a visitor with no account, Today for a member.
pub async fn home_handler(
    State(state): State<AppState>,
    MaybeUser(user): MaybeUser,
    headers: HeaderMap,
) -> Response {
    let mut response = match home_destination(user.as_ref()) {
        HomeDestination::Guest => return crate::paper::front(&state, false, "/", &headers).await,
        HomeDestination::Dashboard => {
            crate::today::page(state, user.expect("active user"), &headers).await
        }
        HomeDestination::Account => Redirect::to("/account").into_response(),
    };
    response
        .headers_mut()
        .insert(axum::http::header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Role;

    fn user(status: Status, must_change_password: bool) -> Identity {
        Identity {
            id: 1,
            email: "user@example.com".into(),
            display_name: None,
            role: Role::User,
            status,
            must_change_password,
            session_hash: "session".into(),
        }
    }

    #[test]
    fn home_routes_by_identity() {
        assert_eq!(home_destination(None), HomeDestination::Guest);
        assert_eq!(
            home_destination(Some(&user(Status::Active, false))),
            HomeDestination::Dashboard
        );
        assert_eq!(
            home_destination(Some(&user(Status::Pending, false))),
            HomeDestination::Account
        );
        assert_eq!(
            home_destination(Some(&user(Status::Active, true))),
            HomeDestination::Account
        );
        assert_eq!(
            home_destination(Some(&user(Status::Suspended, false))),
            HomeDestination::Account
        );
    }
}

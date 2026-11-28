use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Form, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, HOST, ORIGIN, REFERRER_POLICY, X_FRAME_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rand::distr::{Alphanumeric, SampleString};
use serde::Deserialize;
use zeroize::Zeroizing;

use crate::custody::{ImportRequest, SecretCustody};
use crate::policy::{CapabilityState, Policy};

const BODY_LIMIT: usize = 16 * 1024;

struct IntakeState<C> {
    custody: Arc<C>,
    policy: Arc<Policy>,
    authority: String,
    session_path: String,
}

impl<C> Clone for IntakeState<C> {
    fn clone(&self) -> Self {
        Self {
            custody: Arc::clone(&self.custody),
            policy: Arc::clone(&self.policy),
            authority: self.authority.clone(),
            session_path: self.session_path.clone(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IntakePayload {
    handle: String,
    #[serde(deserialize_with = "deserialize_secret")]
    secret: Zeroizing<String>,
}

fn deserialize_secret<'de, D>(deserializer: D) -> Result<Zeroizing<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    String::deserialize(deserializer).map(Zeroizing::new)
}

pub struct IntakeServer {
    pub router: Router,
    pub session_path: String,
}

pub fn build<C: SecretCustody + 'static>(
    custody: Arc<C>,
    policy: Arc<Policy>,
    authority: String,
) -> IntakeServer {
    let token = Alphanumeric.sample_string(&mut rand::rng(), 32);
    let session_path = format!("/{token}");
    let state = IntakeState {
        custody,
        policy,
        authority,
        session_path: session_path.clone(),
    };
    let router = Router::new()
        .route(&session_path, get(ui::<C>))
        .route(&format!("{session_path}/import"), post(import::<C>))
        .route(&format!("{session_path}/submit"), post(import_form::<C>))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(middleware::from_fn(security_headers))
        .with_state(state);
    IntakeServer {
        router,
        session_path,
    }
}

pub async fn serve<C: SecretCustody + 'static>(
    address: SocketAddr,
    custody: Arc<C>,
    policy: Arc<Policy>,
) -> Result<String, std::io::Error> {
    let listener = tokio::net::TcpListener::bind(address).await?;
    let local_address = listener.local_addr()?;
    let server = build(custody, policy, local_address.to_string());
    let path = server.session_path.clone();
    tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, server.router).await {
            eprintln!("intake server stopped: {error}");
        }
    });
    Ok(format!("http://{local_address}{path}"))
}

async fn ui<C: SecretCustody>(State(state): State<IntakeState<C>>, headers: HeaderMap) -> Response {
    if !valid_navigation(&headers, &state.authority) {
        return (StatusCode::FORBIDDEN, "refused").into_response();
    }
    Html(format!(
        r#"<!doctype html><meta charset="utf-8"><title>Blind Librarian</title>
<form method="post" action="{}/submit"><label>Handle <input name="handle" autocomplete="off"></label>
<label>Secret <input name="secret" type="password" autocomplete="off"></label>
<button type="submit">Place in custody</button></form>"#,
        state.session_path
    ))
    .into_response()
}

async fn import<C: SecretCustody>(
    State(state): State<IntakeState<C>>,
    headers: HeaderMap,
    Json(payload): Json<IntakePayload>,
) -> Response {
    if !valid_source(&headers, &state.authority) {
        return (StatusCode::FORBIDDEN, "refused").into_response();
    }
    import_payload(&state, payload).await
}

async fn import_form<C: SecretCustody>(
    State(state): State<IntakeState<C>>,
    headers: HeaderMap,
    Form(payload): Form<IntakePayload>,
) -> Response {
    if !valid_source(&headers, &state.authority) {
        return (StatusCode::FORBIDDEN, "refused").into_response();
    }
    import_payload(&state, payload).await
}

async fn import_payload<C: SecretCustody>(
    state: &IntakeState<C>,
    payload: IntakePayload,
) -> Response {
    if payload.secret.is_empty() {
        return (StatusCode::BAD_REQUEST, "invalid secret").into_response();
    }
    let Some(handle_policy) = state.policy.handle(&payload.handle) else {
        return (StatusCode::BAD_REQUEST, "invalid handle").into_response();
    };
    if handle_policy.state != CapabilityState::Null {
        return (StatusCode::CONFLICT, "handle must be null before import").into_response();
    }
    let request = ImportRequest {
        handle: payload.handle,
        secret: payload.secret,
        provider: handle_policy.provider.clone(),
    };
    match state.custody.import(request).await {
        Ok(()) => (StatusCode::NO_CONTENT, "").into_response(),
        Err(_) => (StatusCode::SERVICE_UNAVAILABLE, "custody unavailable").into_response(),
    }
}

fn valid_source(headers: &HeaderMap, authority: &str) -> bool {
    valid_navigation(headers, authority)
        && headers
            .get(ORIGIN)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|origin| origin == format!("http://{authority}"))
}

fn valid_navigation(headers: &HeaderMap, authority: &str) -> bool {
    let host_ok = headers
        .get(HOST)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|host| host == authority);
    let expected_origin = format!("http://{authority}");
    let origin_ok = headers
        .get(ORIGIN)
        .and_then(|value| value.to_str().ok())
        .is_none_or(|origin| origin == expected_origin);
    host_ok && origin_ok
}

async fn security_headers(request: Request<axum::body::Body>, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; form-action 'self'; style-src 'unsafe-inline'",
        ),
    );
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    response
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use axum::body::{Body, to_bytes};
    use tower::ServiceExt;

    use super::*;
    use crate::custody::{
        CustodyError, CustodyFuture, ProviderRequest, ProviderResponse, SecretCustody,
    };

    #[derive(Default)]
    struct CaptureCustody {
        secret: Mutex<Option<Zeroizing<String>>>,
    }

    impl SecretCustody for CaptureCustody {
        fn import(&self, request: ImportRequest) -> CustodyFuture<'_, ()> {
            Box::pin(async move {
                let mut value = self.secret.lock().map_err(|_| CustodyError::Unavailable)?;
                *value = Some(request.secret);
                Ok(())
            })
        }

        fn send(
            &self,
            _handle: String,
            _request: ProviderRequest,
        ) -> CustodyFuture<'_, ProviderResponse> {
            Box::pin(async { Err(CustodyError::Unavailable) })
        }
    }

    fn policy() -> Arc<Policy> {
        Arc::new(
            Policy::parse(
                r#"
# gaia-capability-policy/v1
schema = "gaia.capability-policy/v1"
[[handles]]
handle = "cf"
state = "null"
principals = []
operations = ["cloudflare.token.verify"]
[handles.provider]
host = "api.cloudflare.com"
methods = ["GET"]
paths = ["/client/v4/user/tokens/verify"]
[handles.approvals]
required = false
[handles.budget]
max_spend_usd = 0
"#,
            )
            .unwrap_or_else(|error| panic!("{error}")),
        )
    }

    #[tokio::test]
    async fn intake_checks_source_and_never_returns_secret() {
        let custody = Arc::new(CaptureCustody::default());
        let server = build(custody.clone(), policy(), "127.0.0.1:9876".to_owned());
        let uri = format!("{}/import", server.session_path);
        let request = Request::builder()
            .method("POST")
            .uri(uri)
            .header(HOST, "127.0.0.1:9876")
            .header(ORIGIN, "http://127.0.0.1:9876")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"handle":"cf","secret":"top-secret"}"#))
            .unwrap_or_else(|error| panic!("{error}"));
        let response = server
            .router
            .oneshot(request)
            .await
            .unwrap_or_else(|error| match error {});
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_eq!(response.headers()[CACHE_CONTROL], "no-store");
        let body = to_bytes(response.into_body(), BODY_LIMIT)
            .await
            .unwrap_or_else(|error| panic!("{error}"));
        assert!(!String::from_utf8_lossy(&body).contains("top-secret"));
        let captured = custody
            .secret
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(
            captured.as_ref().map(|value| value.as_str()),
            Some("top-secret")
        );
    }

    #[tokio::test]
    async fn intake_refuses_wrong_origin() {
        let server = build(
            Arc::new(CaptureCustody::default()),
            policy(),
            "127.0.0.1:9876".to_owned(),
        );
        let request = Request::builder()
            .method("POST")
            .uri(format!("{}/import", server.session_path))
            .header(HOST, "127.0.0.1:9876")
            .header(ORIGIN, "http://evil.invalid")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"handle":"cf","secret":"secret"}"#))
            .unwrap_or_else(|error| panic!("{error}"));
        let response = server
            .router
            .oneshot(request)
            .await
            .unwrap_or_else(|error| match error {});
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn intake_refuses_wrong_host_and_missing_origin() {
        let server = build(
            Arc::new(CaptureCustody::default()),
            policy(),
            "127.0.0.1:9876".to_owned(),
        );
        for (host, origin) in [
            ("evil.invalid", Some("http://127.0.0.1:9876")),
            ("127.0.0.1:9876", None),
        ] {
            let mut request = Request::builder()
                .method("POST")
                .uri(format!("{}/import", server.session_path))
                .header(HOST, host)
                .header("content-type", "application/json");
            if let Some(origin) = origin {
                request = request.header(ORIGIN, origin);
            }
            let response = server
                .router
                .clone()
                .oneshot(
                    request
                        .body(Body::from(r#"{"handle":"cf","secret":"secret"}"#))
                        .unwrap_or_else(|error| panic!("{error}")),
                )
                .await
                .unwrap_or_else(|error| match error {});
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
        }
    }

    #[tokio::test]
    async fn form_intake_checks_source_and_never_returns_secret() {
        let custody = Arc::new(CaptureCustody::default());
        let server = build(custody.clone(), policy(), "127.0.0.1:9876".to_owned());
        let request = Request::builder()
            .method("POST")
            .uri(format!("{}/submit", server.session_path))
            .header(HOST, "127.0.0.1:9876")
            .header(ORIGIN, "http://127.0.0.1:9876")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from("handle=cf&secret=form-secret"))
            .unwrap_or_else(|error| panic!("{error}"));
        let response = server
            .router
            .oneshot(request)
            .await
            .unwrap_or_else(|error| match error {});
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let body = to_bytes(response.into_body(), BODY_LIMIT)
            .await
            .unwrap_or_else(|error| panic!("{error}"));
        assert!(!String::from_utf8_lossy(&body).contains("form-secret"));
        let captured = custody
            .secret
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(
            captured.as_ref().map(|value| value.as_str()),
            Some("form-secret")
        );
    }

    #[tokio::test]
    async fn navigation_requires_host_and_rejects_foreign_origin() {
        let server = build(
            Arc::new(CaptureCustody::default()),
            policy(),
            "127.0.0.1:9876".to_owned(),
        );
        for (host, origin, expected) in [
            ("127.0.0.1:9876", None, StatusCode::OK),
            ("evil.invalid", None, StatusCode::FORBIDDEN),
            (
                "127.0.0.1:9876",
                Some("http://evil.invalid"),
                StatusCode::FORBIDDEN,
            ),
        ] {
            let mut request = Request::builder()
                .method("GET")
                .uri(&server.session_path)
                .header(HOST, host);
            if let Some(origin) = origin {
                request = request.header(ORIGIN, origin);
            }
            let response = server
                .router
                .clone()
                .oneshot(
                    request
                        .body(Body::empty())
                        .unwrap_or_else(|error| panic!("{error}")),
                )
                .await
                .unwrap_or_else(|error| match error {});
            assert_eq!(response.status(), expected);
        }
    }
}

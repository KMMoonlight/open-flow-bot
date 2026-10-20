use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

pub async fn spec() -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json")],
        include_str!("../../openapi.json"),
    )
        .into_response()
}

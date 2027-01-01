use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
    response::{IntoResponse, Response},
};

pub fn fixture(url: String, token: String) -> (Router, String) {
    let endpoint = reqwest::Url::parse(&url).unwrap();
    assert_eq!(endpoint.scheme(), "http");
    assert!(matches!(
        endpoint.host_str(),
        Some("127.0.0.1" | "localhost" | "[::1]")
    ));
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let router = Router::new().fallback(move |req: Request<Body>| {
        let client = client.clone();
        let target = format!("{}{}", url.trim_end_matches('/'), req.uri());
        async move {
            let (parts, body) = req.into_parts();
            let data = to_bytes(body, 64 * 1024 * 1024).await.unwrap();
            let Ok(reply) = client
                .request(parts.method, target)
                .headers(parts.headers)
                .body(data)
                .send()
                .await
            else {
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    axum::Json(serde_json::json!({"detail":"fixture unavailable"})),
                )
                    .into_response();
            };
            let mut response = Response::builder().status(reply.status());
            *response.headers_mut().unwrap() = reply.headers().clone();
            response
                .body(Body::from(reply.bytes().await.unwrap()))
                .unwrap()
        }
    });
    (router, token)
}

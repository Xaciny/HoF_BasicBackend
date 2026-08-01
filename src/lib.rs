pub mod api;
pub mod error;
pub mod model;

use axum::{
    Router,
    http::{HeaderValue, Method},
    routing::get,
};
use sqlx::PgPool;
use tower_http::{cors::CorsLayer, trace::TraceLayer};

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub jwt_secret: String,
}

pub fn app(db: PgPool, jwt_secret: String) -> Router {
    let origin = std::env::var("CORS_ORIGIN")
        .unwrap_or_else(|_| "http://localhost:3001".into())
        .parse::<HeaderValue>()
        .expect("CORS_ORIGIN must be a valid HTTP header value");

    Router::new()
        .route("/health", get(api::health))
        .nest("/api/v1", api::router())
        .layer(
            CorsLayer::new()
                .allow_origin(origin)
                .allow_headers([
                    axum::http::header::AUTHORIZATION,
                    axum::http::header::CONTENT_TYPE,
                ])
                .allow_methods([Method::GET, Method::POST]),
        )
        .layer(TraceLayer::new_for_http())
        .with_state(AppState { db, jwt_secret })
}

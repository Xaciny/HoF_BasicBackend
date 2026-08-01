use std::{env, net::SocketAddr};

use anyhow::Context;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use jsonwebtoken::{DecodingKey, Validation, decode};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, postgres::PgPoolOptions};
use tower_http::{cors::CorsLayer, trace::TraceLayer};
use uuid::Uuid;

#[derive(Clone)]
struct AppState {
    db: PgPool,
    secret: String,
    family_service_url: String,
    http: reqwest::Client,
}
#[derive(Deserialize)]
struct Claims {
    sub: Uuid,
    exp: usize,
}

#[derive(Debug, Serialize, FromRow)]
struct MediaAsset {
    id: Uuid,
    family_id: Uuid,
    person_id: Option<Uuid>,
    uploaded_by: Uuid,
    kind: String,
    status: String,
    file_name: String,
    content_type: String,
    object_key: String,
    caption: Option<String>,
    created_at: DateTime<Utc>,
}

#[derive(Deserialize)]
struct CreateMedia {
    person_id: Option<Uuid>,
    kind: String,
    file_name: String,
    content_type: String,
    caption: Option<String>,
}
#[derive(Serialize)]
struct UploadPreparation {
    asset: MediaAsset,
    upload_url: String,
    note: &'static str,
}
#[derive(Debug)]
struct ApiError(StatusCode, String);
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({"message":self.1}))).into_response()
    }
}
impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        tracing::error!(?error);
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Внутренняя ошибка".into(),
        )
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let db = PgPoolOptions::new()
        .connect(&env::var("DATABASE_URL").context("DATABASE_URL must be set")?)
        .await?;
    sqlx::migrate!().set_ignore_missing(true).run(&db).await?;
    let state = AppState {
        db,
        secret: env::var("JWT_SECRET").context("JWT_SECRET must be set")?,
        family_service_url: env::var("FAMILY_SERVICE_URL")
            .unwrap_or_else(|_| "http://localhost:3002/api/v1".into()),
        http: reqwest::Client::new(),
    };
    let origin: HeaderValue = env::var("CORS_ORIGIN")
        .unwrap_or_else(|_| "http://localhost:3001".into())
        .parse()?;
    let app = Router::new()
        .route("/health", get(|| async { StatusCode::NO_CONTENT }))
        .route(
            "/api/v1/families/{family_id}/media",
            post(create_media).get(list_media),
        )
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
        .with_state(state);
    let address: SocketAddr = format!(
        "0.0.0.0:{}",
        env::var("MEDIA_SERVICE_PORT").unwrap_or_else(|_| "3003".into())
    )
    .parse()?;
    tracing::info!(%address,"media service started");
    axum::serve(tokio::net::TcpListener::bind(address).await?, app).await?;
    Ok(())
}

async fn create_media(
    State(state): State<AppState>,
    Path(family_id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<CreateMedia>,
) -> Result<(StatusCode, Json<UploadPreparation>), ApiError> {
    let user_id = authenticate(&state, &headers)?;
    verify_membership(&state, family_id, &headers).await?;
    if !matches!(input.kind.as_str(), "photo" | "video" | "document") {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "kind должен быть photo, video или document".into(),
        ));
    }
    if input.file_name.trim().is_empty() || input.content_type.trim().is_empty() {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Укажите имя и тип файла".into(),
        ));
    }
    let id = Uuid::new_v4();
    let object_key = format!("families/{family_id}/{id}/{}", input.file_name.trim());
    let asset=sqlx::query_as::<_,MediaAsset>("INSERT INTO media_assets(id,family_id,person_id,uploaded_by,kind,file_name,content_type,object_key,caption) VALUES($1,$2,$3,$4,$5::media_kind,$6,$7,$8,$9) RETURNING id,family_id,person_id,uploaded_by,kind::text,status::text,file_name,content_type,object_key,caption,created_at")
        .bind(id).bind(family_id).bind(input.person_id).bind(user_id).bind(input.kind).bind(input.file_name.trim()).bind(input.content_type.trim()).bind(object_key).bind(input.caption).fetch_one(&state.db).await?;
    Ok((
        StatusCode::CREATED,
        Json(UploadPreparation {
            upload_url: format!("s3://pending/{}", asset.object_key),
            asset,
            note: "В MVP возвращается object key; presigned S3 URL подключается следующим шагом",
        }),
    ))
}

async fn list_media(
    State(state): State<AppState>,
    Path(family_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<Vec<MediaAsset>>, ApiError> {
    authenticate(&state, &headers)?;
    verify_membership(&state, family_id, &headers).await?;
    let rows=sqlx::query_as::<_,MediaAsset>("SELECT id,family_id,person_id,uploaded_by,kind::text,status::text,file_name,content_type,object_key,caption,created_at FROM media_assets WHERE family_id=$1 ORDER BY created_at DESC").bind(family_id).fetch_all(&state.db).await?;
    Ok(Json(rows))
}

fn authenticate(state: &AppState, headers: &HeaderMap) -> Result<Uuid, ApiError> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(|| ApiError(StatusCode::UNAUTHORIZED, "Требуется авторизация".into()))?;
    let claims = decode::<Claims>(
        token,
        &DecodingKey::from_secret(state.secret.as_bytes()),
        &Validation::default(),
    )
    .map_err(|_| ApiError(StatusCode::UNAUTHORIZED, "Сессия недействительна".into()))?
    .claims;
    let _ = claims.exp;
    Ok(claims.sub)
}

async fn verify_membership(
    state: &AppState,
    family_id: Uuid,
    headers: &HeaderMap,
) -> Result<(), ApiError> {
    let authorization = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| ApiError(StatusCode::UNAUTHORIZED, "Требуется авторизация".into()))?;
    let response = state
        .http
        .get(format!(
            "{}/families/{family_id}/access",
            state.family_service_url
        ))
        .header(reqwest::header::AUTHORIZATION, authorization)
        .send()
        .await
        .map_err(|error| {
            tracing::error!(?error, "family service unavailable");
            ApiError(
                StatusCode::SERVICE_UNAVAILABLE,
                "Сервис семьи временно недоступен".into(),
            )
        })?;
    if response.status().is_success() {
        Ok(())
    } else {
        Err(ApiError(
            StatusCode::FORBIDDEN,
            "Нет доступа к этой семье".into(),
        ))
    }
}

use std::{env, net::SocketAddr};

use anyhow::Context;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, Duration, Utc};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use password_hash::{SaltString, rand_core::OsRng};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, postgres::PgPoolOptions};
use tower_http::{cors::CorsLayer, trace::TraceLayer};
use uuid::Uuid;

#[derive(Clone)]
struct AppState {
    db: PgPool,
    secret: String,
}

#[derive(Debug, Serialize, FromRow)]
struct User {
    id: Uuid,
    login: String,
    display_name: String,
    created_at: DateTime<Utc>,
}

#[derive(Deserialize)]
struct RegisterInput {
    login: String,
    password: String,
    display_name: String,
}

#[derive(Deserialize)]
struct LoginInput {
    login: String,
    password: String,
}

#[derive(Serialize)]
struct AuthResponse {
    token: String,
    user: User,
}

#[derive(Serialize, Deserialize)]
struct Claims {
    sub: Uuid,
    login: String,
    exp: usize,
}

#[derive(Debug)]
struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "message": self.1 }))).into_response()
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        if error
            .as_database_error()
            .is_some_and(|item| item.is_unique_violation())
        {
            Self(
                StatusCode::CONFLICT,
                "Пользователь с таким логином уже существует".into(),
            )
        } else {
            tracing::error!(?error, "database error");
            Self(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Внутренняя ошибка".into(),
            )
        }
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
        .max_connections(10)
        .connect(&env::var("DATABASE_URL").context("DATABASE_URL must be set")?)
        .await?;
    sqlx::migrate!().set_ignore_missing(true).run(&db).await?;
    let state = AppState {
        db,
        secret: env::var("JWT_SECRET").context("JWT_SECRET must be set")?,
    };
    let origin: HeaderValue = env::var("CORS_ORIGIN")
        .unwrap_or_else(|_| "http://localhost:3001".into())
        .parse()?;
    let app = Router::new()
        .route("/health", get(|| async { StatusCode::NO_CONTENT }))
        .route("/api/v1/auth/register", post(register))
        .route("/api/v1/auth/login", post(login))
        .route("/api/v1/users/me", get(me))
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
        env::var("USER_SERVICE_PORT").unwrap_or_else(|_| "3000".into())
    )
    .parse()?;
    tracing::info!(%address, "user service started");
    axum::serve(tokio::net::TcpListener::bind(address).await?, app).await?;
    Ok(())
}

async fn register(
    State(state): State<AppState>,
    Json(input): Json<RegisterInput>,
) -> Result<(StatusCode, Json<AuthResponse>), ApiError> {
    let login = validate_login(&input.login)?;
    if input.password.len() < 8 {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Пароль должен содержать минимум 8 символов".into(),
        ));
    }
    let display_name = input.display_name.trim();
    if display_name.is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "Укажите имя".into()));
    }
    let salt = SaltString::generate(&mut OsRng);
    let hash = Argon2::default()
        .hash_password(input.password.as_bytes(), &salt)
        .map_err(|_| {
            ApiError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Не удалось обработать пароль".into(),
            )
        })?
        .to_string();
    let user = sqlx::query_as::<_, User>("INSERT INTO users(id, login, display_name, password_hash) VALUES($1,$2,$3,$4) RETURNING id,login,display_name,created_at")
        .bind(Uuid::new_v4()).bind(login).bind(display_name).bind(hash).fetch_one(&state.db).await?;
    let token = issue_token(&state, &user)?;
    Ok((StatusCode::CREATED, Json(AuthResponse { token, user })))
}

async fn login(
    State(state): State<AppState>,
    Json(input): Json<LoginInput>,
) -> Result<Json<AuthResponse>, ApiError> {
    let row: Option<(Uuid,String,String,String,DateTime<Utc>)> = sqlx::query_as("SELECT id,login,display_name,password_hash,created_at FROM users WHERE lower(login)=lower($1)")
        .bind(input.login.trim()).fetch_optional(&state.db).await?;
    let (id, login, display_name, hash, created_at) = row.ok_or_else(unauthorized)?;
    let parsed = PasswordHash::new(&hash).map_err(|_| unauthorized())?;
    Argon2::default()
        .verify_password(input.password.as_bytes(), &parsed)
        .map_err(|_| unauthorized())?;
    let user = User {
        id,
        login,
        display_name,
        created_at,
    };
    Ok(Json(AuthResponse {
        token: issue_token(&state, &user)?,
        user,
    }))
}

async fn me(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<User>, ApiError> {
    let claims = claims(&state, &headers)?;
    let user =
        sqlx::query_as::<_, User>("SELECT id,login,display_name,created_at FROM users WHERE id=$1")
            .bind(claims.sub)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(unauthorized)?;
    Ok(Json(user))
}

fn issue_token(state: &AppState, user: &User) -> Result<String, ApiError> {
    let claims = Claims {
        sub: user.id,
        login: user.login.clone(),
        exp: (Utc::now() + Duration::hours(12)).timestamp() as usize,
    };
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(state.secret.as_bytes()),
    )
    .map_err(|_| {
        ApiError(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Не удалось создать сессию".into(),
        )
    })
}

fn claims(state: &AppState, headers: &HeaderMap) -> Result<Claims, ApiError> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or_else(unauthorized)?;
    decode::<Claims>(
        token,
        &DecodingKey::from_secret(state.secret.as_bytes()),
        &Validation::default(),
    )
    .map(|data| data.claims)
    .map_err(|_| unauthorized())
}

fn validate_login(value: &str) -> Result<String, ApiError> {
    let value = value.trim().to_lowercase();
    if value.len() < 3
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        Err(ApiError(
            StatusCode::BAD_REQUEST,
            "Логин: минимум 3 символа, латиница, цифры, точка, _ или -".into(),
        ))
    } else {
        Ok(value)
    }
}

fn unauthorized() -> ApiError {
    ApiError(
        StatusCode::UNAUTHORIZED,
        "Неверный логин, пароль или сессия".into(),
    )
}

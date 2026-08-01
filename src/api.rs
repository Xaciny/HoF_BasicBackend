use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use jsonwebtoken::{DecodingKey, Validation, decode};
use serde::Deserialize;
use uuid::Uuid;

use crate::{AppState, error::ApiError, model::*};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/families", post(create_family))
        .route("/me/families", get(my_families))
        .route("/families/join", post(join_family))
        .route("/families/{family_id}/people", post(create_person))
        .route(
            "/families/{family_id}/relationships",
            post(create_relationship),
        )
        .route("/families/{family_id}/tree", get(get_tree))
        .route("/families/{family_id}/access", get(check_access))
        .route("/families/{family_id}/link-self", post(link_self))
        .route(
            "/families/{family_id}/people/{person_id}/memories",
            post(create_memory),
        )
        .route(
            "/families/{family_id}/people/{person_id}/relationships",
            get(person_relationships),
        )
}

pub async fn health() -> StatusCode {
    StatusCode::NO_CONTENT
}

async fn create_family(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CreateFamily>,
) -> Result<(StatusCode, Json<Family>), ApiError> {
    let user_id = authenticate(&state, &headers)?;
    let name = required_text(input.name, "name")?;
    let mut transaction = state.db.begin().await?;
    let id = Uuid::new_v4();
    let invite_code = Uuid::new_v4().simple().to_string()[..10].to_uppercase();
    let family = sqlx::query_as::<_, Family>(
        "INSERT INTO families (id, name, invite_code) VALUES ($1, $2, $3) RETURNING id, name, invite_code, created_at",
    )
    .bind(id)
    .bind(name)
    .bind(invite_code)
    .fetch_one(&mut *transaction)
    .await?;
    sqlx::query("INSERT INTO family_memberships(family_id,user_id,role) VALUES($1,$2,'admin')")
        .bind(id)
        .bind(user_id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok((StatusCode::CREATED, Json(family)))
}

async fn create_person(
    State(state): State<AppState>,
    Path(family_id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<CreatePerson>,
) -> Result<(StatusCode, Json<Person>), ApiError> {
    let user_id = authenticate(&state, &headers)?;
    ensure_member(&state, family_id, user_id).await?;
    let first_name = required_text(input.first_name, "first_name")?;
    let last_name = optional_text(input.last_name, "last_name")?;
    if input
        .birth_date
        .zip(input.death_date)
        .is_some_and(|(birth, death)| death < birth)
    {
        return Err(ApiError::BadRequest(
            "death_date cannot precede birth_date".into(),
        ));
    }
    let person = sqlx::query_as::<_, Person>(
        "INSERT INTO people (id, family_id, first_name, last_name, birth_date, death_date) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         RETURNING id, family_id, first_name, last_name, birth_date, death_date, created_at",
    )
    .bind(Uuid::new_v4())
    .bind(family_id)
    .bind(first_name)
    .bind(last_name)
    .bind(input.birth_date)
    .bind(input.death_date)
    .fetch_one(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(person)))
}

async fn create_relationship(
    State(state): State<AppState>,
    Path(family_id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<CreateRelationship>,
) -> Result<(StatusCode, Json<Relationship>), ApiError> {
    let user_id = authenticate(&state, &headers)?;
    ensure_member(&state, family_id, user_id).await?;
    if input.person_a_id == input.person_b_id {
        return Err(ApiError::BadRequest(
            "a person cannot be related to themselves".into(),
        ));
    }
    ensure_people(&state, family_id, input.person_a_id, input.person_b_id).await?;

    let (person_a_id, person_b_id) =
        normalize_pair(input.kind, input.person_a_id, input.person_b_id);
    if input.kind == RelationshipKind::ParentChild
        && creates_ancestry_cycle(&state, family_id, person_a_id, person_b_id).await?
    {
        return Err(ApiError::Conflict(
            "parent-child relationship would create an ancestry cycle".into(),
        ));
    }
    let relationship = sqlx::query_as::<_, Relationship>(
        "INSERT INTO relationships (id, family_id, kind, person_a_id, person_b_id) \
         VALUES ($1, $2, $3, $4, $5) \
         RETURNING id, family_id, kind, person_a_id, person_b_id, created_at",
    )
    .bind(Uuid::new_v4())
    .bind(family_id)
    .bind(input.kind)
    .bind(person_a_id)
    .bind(person_b_id)
    .fetch_one(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(relationship)))
}

async fn get_tree(
    State(state): State<AppState>,
    Path(family_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<FamilyTree>, ApiError> {
    let user_id = authenticate(&state, &headers)?;
    ensure_member(&state, family_id, user_id).await?;
    let family = ensure_family(&state, family_id).await?;
    let people = sqlx::query_as::<_, Person>(
        "SELECT id, family_id, first_name, last_name, birth_date, death_date, created_at \
         FROM people WHERE family_id = $1 ORDER BY created_at, id",
    )
    .bind(family_id)
    .fetch_all(&state.db)
    .await?;
    let relationships = sqlx::query_as::<_, Relationship>(
        "SELECT id, family_id, kind, person_a_id, person_b_id, created_at \
         FROM relationships WHERE family_id = $1 ORDER BY created_at, id",
    )
    .bind(family_id)
    .fetch_all(&state.db)
    .await?;
    let memories = sqlx::query_as::<_, Memory>(
        "SELECT id,family_id,person_id,author_user_id,body,occurred_on,created_at FROM memories WHERE family_id=$1 ORDER BY created_at DESC",
    ).bind(family_id).fetch_all(&state.db).await?;
    Ok(Json(FamilyTree {
        family,
        people,
        relationships,
        memories,
    }))
}

async fn ensure_family(state: &AppState, family_id: Uuid) -> Result<Family, ApiError> {
    sqlx::query_as::<_, Family>(
        "SELECT id, name, invite_code, created_at FROM families WHERE id = $1",
    )
    .bind(family_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::NotFound("family not found".into()))
}

async fn my_families(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<Membership>>, ApiError> {
    let user_id = authenticate(&state, &headers)?;
    let rows = sqlx::query_as::<_, Membership>(
        "SELECT m.family_id,f.name AS family_name,f.invite_code,m.role::text AS role,m.person_id FROM family_memberships m JOIN families f ON f.id=m.family_id WHERE m.user_id=$1 ORDER BY m.joined_at",
    ).bind(user_id).fetch_all(&state.db).await?;
    Ok(Json(rows))
}

async fn check_access(
    State(state): State<AppState>,
    Path(family_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let user_id = authenticate(&state, &headers)?;
    ensure_member(&state, family_id, user_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn join_family(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<JoinFamily>,
) -> Result<(StatusCode, Json<Membership>), ApiError> {
    let user_id = authenticate(&state, &headers)?;
    let family = sqlx::query_as::<_, Family>(
        "SELECT id,name,invite_code,created_at FROM families WHERE upper(invite_code)=upper($1)",
    )
    .bind(input.invite_code.trim())
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| ApiError::NotFound("Семья с таким кодом не найдена".into()))?;
    sqlx::query("INSERT INTO family_memberships(family_id,user_id,role) VALUES($1,$2,'member') ON CONFLICT DO NOTHING")
        .bind(family.id).bind(user_id).execute(&state.db).await?;
    Ok((
        StatusCode::CREATED,
        Json(Membership {
            family_id: family.id,
            family_name: family.name,
            invite_code: family.invite_code,
            role: "member".into(),
            person_id: None,
        }),
    ))
}

async fn link_self(
    State(state): State<AppState>,
    Path(family_id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<LinkSelf>,
) -> Result<StatusCode, ApiError> {
    let user_id = authenticate(&state, &headers)?;
    ensure_member(&state, family_id, user_id).await?;
    let changed = sqlx::query("UPDATE family_memberships SET person_id=$1 WHERE family_id=$2 AND user_id=$3 AND EXISTS(SELECT 1 FROM people WHERE id=$1 AND family_id=$2)")
        .bind(input.person_id).bind(family_id).bind(user_id).execute(&state.db).await?.rows_affected();
    if changed == 0 {
        return Err(ApiError::NotFound("Человек не найден в семье".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn create_memory(
    State(state): State<AppState>,
    Path((family_id, person_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    Json(input): Json<CreateMemory>,
) -> Result<(StatusCode, Json<Memory>), ApiError> {
    let user_id = authenticate(&state, &headers)?;
    ensure_member(&state, family_id, user_id).await?;
    let body = required_text(input.body, "body")?;
    let memory=sqlx::query_as::<_,Memory>("INSERT INTO memories(id,family_id,person_id,author_user_id,body,occurred_on) SELECT $1,$2,$3,$4,$5,$6 WHERE EXISTS(SELECT 1 FROM people WHERE id=$3 AND family_id=$2) RETURNING id,family_id,person_id,author_user_id,body,occurred_on,created_at")
        .bind(Uuid::new_v4()).bind(family_id).bind(person_id).bind(user_id).bind(body).bind(input.occurred_on).fetch_optional(&state.db).await?.ok_or_else(||ApiError::NotFound("Человек не найден".into()))?;
    Ok((StatusCode::CREATED, Json(memory)))
}

async fn person_relationships(
    State(state): State<AppState>,
    Path((family_id, person_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<Json<Vec<Relationship>>, ApiError> {
    let user_id = authenticate(&state, &headers)?;
    ensure_member(&state, family_id, user_id).await?;
    let rows=sqlx::query_as::<_,Relationship>("SELECT id,family_id,kind,person_a_id,person_b_id,created_at FROM relationships WHERE family_id=$1 AND (person_a_id=$2 OR person_b_id=$2) ORDER BY created_at")
        .bind(family_id).bind(person_id).fetch_all(&state.db).await?;
    Ok(Json(rows))
}

async fn ensure_member(state: &AppState, family_id: Uuid, user_id: Uuid) -> Result<(), ApiError> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM family_memberships WHERE family_id=$1 AND user_id=$2)",
    )
    .bind(family_id)
    .bind(user_id)
    .fetch_one(&state.db)
    .await?;
    if exists {
        Ok(())
    } else {
        Err(ApiError::NotFound(
            "Семья не найдена или доступ не предоставлен".into(),
        ))
    }
}

#[derive(Deserialize)]
struct Claims {
    sub: Uuid,
    exp: usize,
}
fn authenticate(state: &AppState, headers: &HeaderMap) -> Result<Uuid, ApiError> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(|| ApiError::BadRequest("Требуется авторизация".into()))?;
    let claims = decode::<Claims>(
        token,
        &DecodingKey::from_secret(state.jwt_secret.as_bytes()),
        &Validation::default(),
    )
    .map_err(|_| ApiError::BadRequest("Сессия недействительна".into()))?
    .claims;
    let _ = claims.exp;
    Ok(claims.sub)
}

async fn ensure_people(
    state: &AppState,
    family_id: Uuid,
    a: Uuid,
    b: Uuid,
) -> Result<(), ApiError> {
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM people WHERE family_id = $1 AND id = ANY($2)")
            .bind(family_id)
            .bind(vec![a, b])
            .fetch_one(&state.db)
            .await?;
    if count != 2 {
        return Err(ApiError::NotFound(
            "both people must exist in this family".into(),
        ));
    }
    Ok(())
}

async fn creates_ancestry_cycle(
    state: &AppState,
    family_id: Uuid,
    parent: Uuid,
    child: Uuid,
) -> Result<bool, ApiError> {
    let found: bool = sqlx::query_scalar(
        "WITH RECURSIVE descendants(id) AS ( \
           SELECT person_b_id FROM relationships \
           WHERE family_id = $1 AND kind = 'parent_child' AND person_a_id = $2 \
           UNION \
           SELECT r.person_b_id FROM relationships r JOIN descendants d ON r.person_a_id = d.id \
           WHERE r.family_id = $1 AND r.kind = 'parent_child' \
         ) SELECT EXISTS(SELECT 1 FROM descendants WHERE id = $3)",
    )
    .bind(family_id)
    .bind(child)
    .bind(parent)
    .fetch_one(&state.db)
    .await?;
    Ok(found)
}

fn normalize_pair(kind: RelationshipKind, a: Uuid, b: Uuid) -> (Uuid, Uuid) {
    if kind == RelationshipKind::Partner && a > b {
        (b, a)
    } else {
        (a, b)
    }
}

fn required_text(value: String, field: &str) -> Result<String, ApiError> {
    let value = value.trim().to_owned();
    if value.is_empty() {
        Err(ApiError::BadRequest(format!("{field} must not be blank")))
    } else {
        Ok(value)
    }
}

fn optional_text(value: Option<String>, field: &str) -> Result<Option<String>, ApiError> {
    value.map(|value| required_text(value, field)).transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partner_pair_is_canonical() {
        let small = Uuid::from_u128(1);
        let large = Uuid::from_u128(2);
        assert_eq!(
            normalize_pair(RelationshipKind::Partner, large, small),
            (small, large)
        );
    }

    #[test]
    fn parent_child_direction_is_preserved() {
        let parent = Uuid::from_u128(2);
        let child = Uuid::from_u128(1);
        assert_eq!(
            normalize_pair(RelationshipKind::ParentChild, parent, child),
            (parent, child)
        );
    }
}

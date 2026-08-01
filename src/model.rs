use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Serialize, FromRow)]
pub struct Family {
    pub id: Uuid,
    pub name: String,
    pub invite_code: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct CreateFamily {
    pub name: String,
}

#[derive(Debug, Serialize, FromRow)]
pub struct Person {
    pub id: Uuid,
    pub family_id: Uuid,
    pub first_name: String,
    pub last_name: Option<String>,
    pub birth_date: Option<NaiveDate>,
    pub death_date: Option<NaiveDate>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct CreatePerson {
    pub first_name: String,
    pub last_name: Option<String>,
    pub birth_date: Option<NaiveDate>,
    pub death_date: Option<NaiveDate>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "relationship_kind", rename_all = "snake_case")]
pub enum RelationshipKind {
    ParentChild,
    Partner,
}

#[derive(Debug, Deserialize)]
pub struct CreateRelationship {
    pub kind: RelationshipKind,
    pub person_a_id: Uuid,
    pub person_b_id: Uuid,
}

#[derive(Debug, Serialize, FromRow)]
pub struct Relationship {
    pub id: Uuid,
    pub family_id: Uuid,
    pub kind: RelationshipKind,
    pub person_a_id: Uuid,
    pub person_b_id: Uuid,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct FamilyTree {
    pub family: Family,
    pub people: Vec<Person>,
    pub relationships: Vec<Relationship>,
    pub memories: Vec<Memory>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct Membership {
    pub family_id: Uuid,
    pub family_name: String,
    pub invite_code: String,
    pub role: String,
    pub person_id: Option<Uuid>,
}

#[derive(Debug, Deserialize)]
pub struct JoinFamily {
    pub invite_code: String,
}

#[derive(Debug, Deserialize)]
pub struct LinkSelf {
    pub person_id: Uuid,
}

#[derive(Debug, Serialize, FromRow)]
pub struct Memory {
    pub id: Uuid,
    pub family_id: Uuid,
    pub person_id: Uuid,
    pub author_user_id: Uuid,
    pub body: String,
    pub occurred_on: Option<NaiveDate>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct CreateMemory {
    pub body: String,
    pub occurred_on: Option<NaiveDate>,
}

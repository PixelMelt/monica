//! `/api/v1` schemas shared by the areas.

use crate::db::id::Id;
use crate::db::timestamp::Timestamp;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub struct Problem {
    pub r#type: String,
    pub status: i64,
    pub code: String,
    /// Human-readable
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors: Option<Vec<FieldError>>,
}

#[derive(Serialize, ToSchema)]
pub struct FieldError {
    /// JSON path into the request body.
    pub field: String,
    /// Rule that failed: required, max, min, uuid, exists, enum, format, unique, …
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Object>)]
    pub params: Option<serde_json::Value>,
}

/// A date where any part may be unknown.
#[derive(Serialize, ToSchema)]
pub struct PartialDate {
    pub day: Option<i64>,
    pub month: Option<i64>,
    pub year: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct File {
    #[schema(value_type = i64)]
    pub id: Id,
    /// The storage key.
    #[schema(value_type = uuid::Uuid)]
    pub uuid: String,
    pub name: String,
    pub mime_type: String,
    /// Bytes.
    pub size: i64,
    pub r#type: String,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
}

#[derive(Deserialize, ToSchema)]
pub struct FileUpload {
    /// The file. Its part's filename becomes `name`.
    pub file: Option<String>,
}

/// Seeded rows keep a translation key; user-created rows have a name. The
/// client shows `name` when set, else translates `name_translation_key`.
#[derive(Serialize, ToSchema)]
pub struct TranslatableName {
    pub name: Option<String>,
    pub name_translation_key: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct Emotion {
    pub name: Option<String>,
    pub name_translation_key: Option<String>,
    #[schema(value_type = i64)]
    pub id: Id,
    pub r#type: String,
}

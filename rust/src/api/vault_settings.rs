//! `/api/v1` operations: vaults.

use std::collections::HashMap;

use crate::db::id::Id;
use crate::db::timestamp::Timestamp;
use crate::db::uuid::Uuid;
use crate::domains::vault::manage_vault_important_date_types::{
    CreateContactImportantDateType, DestroyContactImportantDateType, UpdateContactImportantDateType,
};
use crate::domains::vault::manage_vault_settings::{
    CreateLabel, CreateLifeEventCategory, CreateLifeEventType, CreateMoodTrackingParameter, CreateQuickFactTemplate,
    CreateTag, DestroyLabel, DestroyLifeEventCategory, DestroyLifeEventType, DestroyMoodTrackingParameter,
    DestroyQuickFactTemplate, DestroyTag, UpdateLabel, UpdateLifeEventCategory, UpdateLifeEventCategoryPosition,
    UpdateLifeEventType, UpdateLifeEventTypePosition, UpdateMoodTrackingParameter, UpdateMoodTrackingParameterPosition,
    UpdateQuickFactTemplate, UpdateQuickFactTemplatePosition, UpdateTag,
};
use crate::entities::{
    contact_important_date_types, contact_label, contacts, labels, life_event_categories, life_event_types,
    mood_tracking_parameters, post_tag, posts, tags, vault_quick_facts_templates,
};
use crate::error::{ApiError, ApiResult};
use crate::http::access;
use crate::http::auth::Auth;
use crate::http::json::Json;
use crate::http::state::AppState;
use crate::validate::{Validator, clean};
use axum::extract::Path;
use axum::extract::State;
use axum::http::StatusCode;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, TransactionTrait};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

/// `user_vault.permission`: 100 manager, 200 editor, 300 viewer (lower is more).
pub type VaultPermission = i64;

#[derive(Serialize, ToSchema)]
pub struct Label {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub vault_id: Uuid,
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    /// Tailwind background class, e.g. `bg-neutral-200`.
    pub bg_color: String,
    /// Tailwind text class, e.g. `text-neutral-800`.
    pub text_color: String,
    /// Computed; contacts with this label. Present in the vault label endpoints' responses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contacts_count: Option<i64>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct LabelList {
    pub data: Vec<Label>,
}

#[derive(Deserialize, ToSchema)]
pub struct LabelCreate {
    pub name: Option<String>,
    pub description: Option<String>,
    /// Defaults to `bg-neutral-200`.
    pub bg_color: Option<String>,
    /// Defaults to `text-neutral-800`.
    pub text_color: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct LabelUpdate {
    pub name: Option<String>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub description: Option<Option<String>>,
    pub bg_color: Option<String>,
    pub text_color: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct Tag {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub vault_id: Uuid,
    pub name: String,
    pub slug: String,
    /// Computed; posts with this tag. Present in the vault tag endpoints' responses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub posts_count: Option<i64>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct TagList {
    pub data: Vec<Tag>,
}

#[derive(Deserialize, ToSchema)]
pub struct TagCreate {
    pub name: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct TagUpdate {
    pub name: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct ContactImportantDateType {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub vault_id: Uuid,
    /// Stored text (the seeded ones were translated when the vault was created).
    pub label: String,
    /// Set on the two seeded types; drives ages and the deceased state.
    pub internal_type: Option<String>,
    pub can_be_deleted: bool,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct ContactImportantDateTypeList {
    pub data: Vec<ContactImportantDateType>,
}

#[derive(Deserialize, ToSchema)]
pub struct ContactImportantDateTypeCreate {
    pub label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct ContactImportantDateTypeUpdate {
    pub label: Option<String>,
}

/// Seeded rows have `label_translation_key`; the client shows `label` when
/// set, else translates the key.
#[derive(Serialize, ToSchema)]
pub struct MoodTrackingParameter {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub vault_id: Uuid,
    pub label: Option<String>,
    pub label_translation_key: Option<String>,
    /// Despite the name, a Tailwind background class, e.g. `bg-lime-500`.
    pub hex_color: String,
    pub position: Option<i64>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct MoodTrackingParameterList {
    pub data: Vec<MoodTrackingParameter>,
}

#[derive(Deserialize, ToSchema)]
pub struct MoodTrackingParameterCreate {
    pub label: Option<String>,
    pub hex_color: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct MoodTrackingParameterUpdate {
    pub label: Option<String>,
    pub hex_color: Option<String>,
    pub position: Option<i64>,
}

/// Seeded rows have `label_translation_key`; the client shows `label` when
/// set, else translates the key.
#[derive(Serialize, ToSchema)]
pub struct LifeEventCategory {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub vault_id: Uuid,
    pub label: Option<String>,
    pub label_translation_key: Option<String>,
    pub position: Option<i64>,
    pub can_be_deleted: bool,
    /// Ordered by `position`.
    pub life_event_types: Vec<LifeEventType>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct LifeEventCategoryList {
    pub data: Vec<LifeEventCategory>,
}

#[derive(Deserialize, ToSchema)]
pub struct LifeEventCategoryCreate {
    pub label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct LifeEventCategoryUpdate {
    pub label: Option<String>,
    pub position: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct LifeEventType {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = i64)]
    pub life_event_category_id: Id,
    pub label: Option<String>,
    pub label_translation_key: Option<String>,
    pub position: Option<i64>,
    pub can_be_deleted: bool,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Deserialize, ToSchema)]
pub struct LifeEventTypeCreate {
    pub label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct LifeEventTypeUpdate {
    pub label: Option<String>,
    pub position: Option<i64>,
}

/// A row of `vault_quick_facts_templates`. Seeded rows have
/// `label_translation_key`; the client shows `label` when set, else
/// translates the key.
#[derive(Serialize, ToSchema)]
pub struct QuickFactTemplate {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub vault_id: Uuid,
    pub label: Option<String>,
    pub label_translation_key: Option<String>,
    pub position: i64,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct QuickFactTemplateList {
    pub data: Vec<QuickFactTemplate>,
}

#[derive(Deserialize, ToSchema)]
pub struct QuickFactTemplateCreate {
    pub label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct QuickFactTemplateUpdate {
    pub label: Option<String>,
    pub position: Option<i64>,
}

// ---------------------------------------------------------------- read models

fn ts(t: Option<Timestamp>) -> Timestamp {
    t.unwrap_or_else(crate::db::now)
}

impl Label {
    fn new(l: labels::Model, contacts_count: i64) -> Self {
        Label {
            id: l.id,
            vault_id: l.vault_id,
            name: l.name,
            slug: l.slug,
            description: l.description,
            bg_color: l.bg_color,
            text_color: l.text_color,
            contacts_count: Some(contacts_count),
            created_at: ts(l.created_at),
            updated_at: ts(l.updated_at),
        }
    }
}

impl Tag {
    fn new(t: tags::Model, posts_count: i64) -> Self {
        Tag {
            id: t.id,
            vault_id: t.vault_id,
            name: t.name,
            slug: t.slug,
            posts_count: Some(posts_count),
            created_at: ts(t.created_at),
            updated_at: ts(t.updated_at),
        }
    }
}

impl From<contact_important_date_types::Model> for ContactImportantDateType {
    fn from(t: contact_important_date_types::Model) -> Self {
        ContactImportantDateType {
            id: t.id,
            vault_id: t.vault_id,
            label: t.label,
            internal_type: t.internal_type,
            can_be_deleted: t.can_be_deleted,
            created_at: ts(t.created_at),
            updated_at: ts(t.updated_at),
        }
    }
}

impl From<mood_tracking_parameters::Model> for MoodTrackingParameter {
    fn from(p: mood_tracking_parameters::Model) -> Self {
        MoodTrackingParameter {
            id: p.id,
            vault_id: p.vault_id,
            label: p.label,
            label_translation_key: p.label_translation_key,
            hex_color: p.hex_color,
            position: p.position.map(i64::from),
            created_at: ts(p.created_at),
            updated_at: ts(p.updated_at),
        }
    }
}

impl LifeEventCategory {
    fn new(c: life_event_categories::Model, life_event_types: Vec<LifeEventType>) -> Self {
        LifeEventCategory {
            id: c.id,
            vault_id: c.vault_id,
            label: c.label,
            label_translation_key: c.label_translation_key,
            position: c.position.map(i64::from),
            can_be_deleted: c.can_be_deleted,
            life_event_types,
            created_at: ts(c.created_at),
            updated_at: ts(c.updated_at),
        }
    }
}

impl From<life_event_types::Model> for LifeEventType {
    fn from(t: life_event_types::Model) -> Self {
        LifeEventType {
            id: t.id,
            life_event_category_id: t.life_event_category_id,
            label: t.label,
            label_translation_key: t.label_translation_key,
            position: t.position.map(i64::from),
            can_be_deleted: t.can_be_deleted,
            created_at: ts(t.created_at),
            updated_at: ts(t.updated_at),
        }
    }
}

impl From<vault_quick_facts_templates::Model> for QuickFactTemplate {
    fn from(t: vault_quick_facts_templates::Model) -> Self {
        QuickFactTemplate {
            id: t.id,
            vault_id: t.vault_id,
            label: t.label,
            label_translation_key: t.label_translation_key,
            position: i64::from(t.position),
            created_at: ts(t.created_at),
            updated_at: ts(t.updated_at),
        }
    }
}

/// `withCount('contacts')` of labels: their contacts, soft-deleted ones left out.
async fn contacts_counts<C: ConnectionTrait>(db: &C, label_ids: Vec<Id>) -> ApiResult<HashMap<Id, i64>> {
    let mut out = HashMap::new();
    if label_ids.is_empty() {
        return Ok(out);
    }
    let rows = contact_label::Entity::find()
        .filter(contact_label::Column::LabelId.is_in(label_ids))
        .inner_join(contacts::Entity)
        .filter(contacts::Column::DeletedAt.is_null())
        .all(db)
        .await?;
    for r in rows {
        *out.entry(r.label_id).or_insert(0) += 1;
    }
    Ok(out)
}

/// `withCount('posts')` of tags (Q6: every post of the vault).
async fn posts_counts<C: ConnectionTrait>(db: &C, tag_ids: Vec<Id>) -> ApiResult<HashMap<Id, i64>> {
    let mut out = HashMap::new();
    if tag_ids.is_empty() {
        return Ok(out);
    }
    let rows = post_tag::Entity::find()
        .filter(post_tag::Column::TagId.is_in(tag_ids))
        .inner_join(posts::Entity)
        .all(db)
        .await?;
    for r in rows {
        *out.entry(r.tag_id).or_insert(0) += 1;
    }
    Ok(out)
}

/// The types of each category, by `position` (`dtoLifeEventCategory`).
async fn life_event_types_of<C: ConnectionTrait>(
    db: &C,
    category_ids: Vec<Id>,
) -> ApiResult<HashMap<Id, Vec<LifeEventType>>> {
    let mut out: HashMap<Id, Vec<LifeEventType>> = HashMap::new();
    if category_ids.is_empty() {
        return Ok(out);
    }
    let rows = life_event_types::Entity::find()
        .filter(life_event_types::Column::LifeEventCategoryId.is_in(category_ids))
        .order_by_asc(life_event_types::Column::Position)
        .order_by_asc(life_event_types::Column::Id)
        .all(db)
        .await?;
    for t in rows {
        out.entry(t.life_event_category_id).or_default().push(t.into());
    }
    Ok(out)
}

async fn life_event_category_with_types<C: ConnectionTrait>(
    db: &C,
    c: life_event_categories::Model,
) -> ApiResult<LifeEventCategory> {
    let types = life_event_types_of(db, vec![c.id]).await?.remove(&c.id).unwrap_or_default();
    Ok(LifeEventCategory::new(c, types))
}

// ---------------------------------------------------------------- lookups (404)

async fn find_label(state: &AppState, vault_id: Uuid, label_id: Id) -> ApiResult<labels::Model> {
    labels::Entity::find_by_id(label_id)
        .filter(labels::Column::VaultId.eq(vault_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

async fn find_tag(state: &AppState, vault_id: Uuid, tag_id: Id) -> ApiResult<tags::Model> {
    tags::Entity::find_by_id(tag_id)
        .filter(tags::Column::VaultId.eq(vault_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

async fn find_date_type(
    state: &AppState,
    vault_id: Uuid,
    type_id: Id,
) -> ApiResult<contact_important_date_types::Model> {
    contact_important_date_types::Entity::find_by_id(type_id)
        .filter(contact_important_date_types::Column::VaultId.eq(vault_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

async fn find_mood_tracking_parameter(
    state: &AppState,
    vault_id: Uuid,
    parameter_id: Id,
) -> ApiResult<mood_tracking_parameters::Model> {
    mood_tracking_parameters::Entity::find_by_id(parameter_id)
        .filter(mood_tracking_parameters::Column::VaultId.eq(vault_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

async fn find_life_event_category(
    state: &AppState,
    vault_id: Uuid,
    category_id: Id,
) -> ApiResult<life_event_categories::Model> {
    life_event_categories::Entity::find_by_id(category_id)
        .filter(life_event_categories::Column::VaultId.eq(vault_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

async fn find_life_event_type(
    state: &AppState,
    vault_id: Uuid,
    category_id: Id,
    type_id: Id,
) -> ApiResult<life_event_types::Model> {
    let category = find_life_event_category(state, vault_id, category_id).await?;
    life_event_types::Entity::find_by_id(type_id)
        .filter(life_event_types::Column::LifeEventCategoryId.eq(category.id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

async fn find_quick_fact_template(
    state: &AppState,
    vault_id: Uuid,
    template_id: Id,
) -> ApiResult<vault_quick_facts_templates::Model> {
    vault_quick_facts_templates::Entity::find_by_id(template_id)
        .filter(vault_quick_facts_templates::Column::VaultId.eq(vault_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

// ---------------------------------------------------------------- validation

/// A required string: trimmed, `required`, at most `max` characters.
fn required(v: &mut Validator, field: &str, value: Option<String>, max: usize) -> Option<String> {
    let value = clean(value);
    if v.required(field, &value) {
        v.max_len(field, value.as_deref(), max);
    }
    value
}

/// A string a PATCH may leave out: `None` when absent. Sent, it is trimmed
/// and must not be blank (`rule` fails: `required`, or `string` for rules
/// without `required`) nor longer than `max`.
fn sent(v: &mut Validator, field: &str, value: Option<String>, rule: &str, max: usize) -> Option<String> {
    let value = clean(Some(value?));
    match value.as_deref() {
        None => v.fail(field, rule, &[]),
        Some(s) => v.max_len(field, Some(s), max),
    }
    value
}

/// A new `position`: an integer from 1.
fn position(v: &mut Validator, position: Option<i64>) -> Option<i32> {
    v.between("position", position, 1, i64::from(i32::MAX));
    position.and_then(|p| i32::try_from(p).ok())
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/labels",
    operation_id = "listVaultLabels",
    tag = "Vaults",
    summary = "List the vault's labels, by name",
    params(("vault_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "Labels with `contacts_count`, sorted by name (locale collation).", body = LabelList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R173"])), ("x-services" = json!([])))
)]
pub async fn list_vault_labels(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
) -> ApiResult<Json<LabelList>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let rows = labels::Entity::find()
        .filter(labels::Column::VaultId.eq(vault_id))
        .order_by_asc(labels::Column::Id)
        .all(&state.db)
        .await?;
    let counts = contacts_counts(&state.db, rows.iter().map(|l| l.id).collect()).await?;
    let mut data: Vec<Label> = rows
        .into_iter()
        .map(|l| {
            let count = counts.get(&l.id).copied().unwrap_or(0);
            Label::new(l, count)
        })
        .collect();
    crate::text::sort_by_collator(&mut data, |l| l.name.clone());
    Ok(Json(LabelList { data }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/labels",
    operation_id = "createVaultLabel",
    tag = "Vaults",
    summary = "Create a label",
    description = "Editors can create labels (the contact page creates one before assigning it, R074). `slug` is derived from `name`.",
    params(("vault_id" = uuid::Uuid, Path)),
    request_body = LabelCreate,
    responses((status = 201, description = "The created label.", body = Label), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R180"])), ("x-services" = json!(["CreateLabel"])))
)]
pub async fn create_vault_label(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Json(body): Json<LabelCreate>,
) -> ApiResult<(StatusCode, Json<Label>)> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let mut v = Validator::new();
    let name = required(&mut v, "name", body.name, 255);
    let description = clean(body.description);
    v.max_len("description", description.as_deref(), 65535);
    let bg_color = clean(body.bg_color);
    v.max_len("bg_color", bg_color.as_deref(), 255);
    let text_color = clean(body.text_color);
    v.max_len("text_color", text_color.as_deref(), 255);
    v.finish()?;
    let label = CreateLabel {
        account_id: id.user.account_id,
        author_id: id.user.id,
        vault_id,
        name: name.unwrap(),
        description,
        bg_color,
        text_color,
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(Label::new(label, 0))))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/labels/{label_id}",
    operation_id = "updateVaultLabel",
    tag = "Vaults",
    summary = "Edit a label",
    description = "Recomputes `slug` when `name` changes.",
    params(("vault_id" = uuid::Uuid, Path), ("label_id" = i64, Path)),
    request_body = LabelUpdate,
    responses((status = 200, description = "The updated label.", body = Label), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R181"])), ("x-services" = json!(["UpdateLabel"])))
)]
pub async fn update_vault_label(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, label_id)): Path<(Uuid, Id)>,
    Json(body): Json<LabelUpdate>,
) -> ApiResult<Json<Label>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    let current = find_label(&state, vault_id, label_id).await?;
    let mut v = Validator::new();
    let name = sent(&mut v, "name", body.name, "required", 255);
    let description = match body.description {
        Some(d) => clean(d),
        None => current.description.clone(),
    };
    v.max_len("description", description.as_deref(), 65535);
    let bg_color = sent(&mut v, "bg_color", body.bg_color, "string", 255);
    let text_color = sent(&mut v, "text_color", body.text_color, "string", 255);
    v.finish()?;
    let label = UpdateLabel {
        account_id: id.user.account_id,
        author_id: id.user.id,
        vault_id,
        label_id: current.id,
        name: name.unwrap_or(current.name),
        description,
        bg_color: bg_color.unwrap_or(current.bg_color),
        text_color: text_color.unwrap_or(current.text_color),
    }
    .execute(&state.db)
    .await?;
    // `UpdateLabel` returns the row without `contacts_count`.
    let count = contacts_counts(&state.db, vec![label.id]).await?.remove(&label.id).unwrap_or(0);
    Ok(Json(Label::new(label, count)))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/labels/{label_id}",
    operation_id = "deleteVaultLabel",
    tag = "Vaults",
    summary = "Delete a label",
    description = "Removes it from every contact.",
    params(("vault_id" = uuid::Uuid, Path), ("label_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R182"])), ("x-services" = json!(["DestroyLabel"])))
)]
pub async fn delete_vault_label(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, label_id)): Path<(Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    DestroyLabel { account_id: id.user.account_id, author_id: id.user.id, vault_id, label_id }
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/tags",
    operation_id = "listVaultTags",
    tag = "Vaults",
    summary = "List the vault's journal post tags, by name",
    params(("vault_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "Tags with `posts_count`, sorted by name (locale collation).", body = TagList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R173"])), ("x-services" = json!([])))
)]
pub async fn list_vault_tags(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
) -> ApiResult<Json<TagList>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let rows = tags::Entity::find()
        .filter(tags::Column::VaultId.eq(vault_id))
        .order_by_asc(tags::Column::Id)
        .all(&state.db)
        .await?;
    let counts = posts_counts(&state.db, rows.iter().map(|t| t.id).collect()).await?;
    let mut data: Vec<Tag> = rows
        .into_iter()
        .map(|t| {
            let count = counts.get(&t.id).copied().unwrap_or(0);
            Tag::new(t, count)
        })
        .collect();
    crate::text::sort_by_collator(&mut data, |t| t.name.clone());
    Ok(Json(TagList { data }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/tags",
    operation_id = "createVaultTag",
    tag = "Vaults",
    summary = "Create a tag",
    description = "Editors can create tags (the post editor creates one before assigning it, R148). `slug` is derived from `name`.",
    params(("vault_id" = uuid::Uuid, Path)),
    request_body = TagCreate,
    responses((status = 201, description = "The created tag.", body = Tag), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R184"])), ("x-services" = json!(["CreateTag"])))
)]
pub async fn create_vault_tag(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Json(body): Json<TagCreate>,
) -> ApiResult<(StatusCode, Json<Tag>)> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let mut v = Validator::new();
    let name = required(&mut v, "name", body.name, 255);
    v.finish()?;
    let tag = CreateTag { account_id: id.user.account_id, author_id: id.user.id, vault_id, name: name.unwrap() }
        .execute(&state.db)
        .await?;
    Ok((StatusCode::CREATED, Json(Tag::new(tag, 0))))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/tags/{tag_id}",
    operation_id = "updateVaultTag",
    tag = "Vaults",
    summary = "Rename a tag",
    description = "Recomputes `slug`.",
    params(("vault_id" = uuid::Uuid, Path), ("tag_id" = i64, Path)),
    request_body = TagUpdate,
    responses((status = 200, description = "The updated tag.", body = Tag), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R185"])), ("x-services" = json!(["UpdateTag"])))
)]
pub async fn update_vault_tag(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, tag_id)): Path<(Uuid, Id)>,
    Json(body): Json<TagUpdate>,
) -> ApiResult<Json<Tag>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    let current = find_tag(&state, vault_id, tag_id).await?;
    let mut v = Validator::new();
    let name = required(&mut v, "name", body.name, 255);
    v.finish()?;
    let tag = UpdateTag {
        account_id: id.user.account_id,
        author_id: id.user.id,
        vault_id,
        tag_id: current.id,
        name: name.unwrap(),
    }
    .execute(&state.db)
    .await?;
    let count = posts_counts(&state.db, vec![tag.id]).await?.remove(&tag.id).unwrap_or(0);
    Ok(Json(Tag::new(tag, count)))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/tags/{tag_id}",
    operation_id = "deleteVaultTag",
    tag = "Vaults",
    summary = "Delete a tag",
    description = "Removes it from every post.",
    params(("vault_id" = uuid::Uuid, Path), ("tag_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R186"])), ("x-services" = json!(["DestroyTag"])))
)]
pub async fn delete_vault_tag(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, tag_id)): Path<(Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    DestroyTag { account_id: id.user.account_id, author_id: id.user.id, vault_id, tag_id }.execute(&state.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/contact-important-date-types",
    operation_id = "listVaultContactImportantDateTypes",
    tag = "Vaults",
    summary = "List the vault's important date types",
    params(("vault_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "Types, ordered by `id`.", body = ContactImportantDateTypeList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R173"])), ("x-services" = json!([])))
)]
pub async fn list_vault_contact_important_date_types(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
) -> ApiResult<Json<ContactImportantDateTypeList>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let rows = contact_important_date_types::Entity::find()
        .filter(contact_important_date_types::Column::VaultId.eq(vault_id))
        .order_by_asc(contact_important_date_types::Column::Id)
        .all(&state.db)
        .await?;
    Ok(Json(ContactImportantDateTypeList { data: rows.into_iter().map(Into::into).collect() }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/contact-important-date-types",
    operation_id = "createVaultContactImportantDateType",
    tag = "Vaults",
    summary = "Create an important date type",
    description = "Created types have no `internal_type` and can be deleted.",
    params(("vault_id" = uuid::Uuid, Path)),
    request_body = ContactImportantDateTypeCreate,
    responses((status = 201, description = "The created type.", body = ContactImportantDateType), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R187"])), ("x-services" = json!(["CreateContactImportantDateType"])))
)]
pub async fn create_vault_contact_important_date_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Json(body): Json<ContactImportantDateTypeCreate>,
) -> ApiResult<(StatusCode, Json<ContactImportantDateType>)> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    let mut v = Validator::new();
    let label = required(&mut v, "label", body.label, 255);
    v.finish()?;
    let r#type = CreateContactImportantDateType {
        account_id: id.user.account_id,
        author_id: id.user.id,
        vault_id,
        label: label.unwrap(),
        internal_type: None,
        can_be_deleted: None,
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(r#type.into())))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/contact-important-date-types/{contact_important_date_type_id}",
    operation_id = "updateVaultContactImportantDateType",
    tag = "Vaults",
    summary = "Rename an important date type",
    params(("vault_id" = uuid::Uuid, Path), ("contact_important_date_type_id" = i64, Path)),
    request_body = ContactImportantDateTypeUpdate,
    responses((status = 200, description = "The updated type.", body = ContactImportantDateType), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R188"])), ("x-services" = json!(["UpdateContactImportantDateType"])))
)]
pub async fn update_vault_contact_important_date_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_important_date_type_id)): Path<(Uuid, Id)>,
    Json(body): Json<ContactImportantDateTypeUpdate>,
) -> ApiResult<Json<ContactImportantDateType>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    let current = find_date_type(&state, vault_id, contact_important_date_type_id).await?;
    let mut v = Validator::new();
    let label = required(&mut v, "label", body.label, 255);
    v.finish()?;
    // The PHP form sent the type's `internal_type` and `can_be_deleted`
    // back with the label; the body has only `label`, so they are kept.
    let r#type = UpdateContactImportantDateType {
        account_id: id.user.account_id,
        author_id: id.user.id,
        vault_id,
        contact_important_date_type_id: current.id,
        label: label.unwrap(),
        internal_type: current.internal_type,
        can_be_deleted: Some(current.can_be_deleted),
    }
    .execute(&state.db)
    .await?;
    Ok(Json(r#type.into()))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/contact-important-date-types/{contact_important_date_type_id}",
    operation_id = "deleteVaultContactImportantDateType",
    tag = "Vaults",
    summary = "Delete an important date type",
    description = "409 when `can_be_deleted` is false (birthdate, deceased date). Dates of this type keep existing with no type.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_important_date_type_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 409, description = "State or uniqueness conflict (`conflict`).")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R189"])), ("x-services" = json!(["DestroyContactImportantDateType"])))
)]
pub async fn delete_vault_contact_important_date_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_important_date_type_id)): Path<(Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    DestroyContactImportantDateType {
        account_id: id.user.account_id,
        author_id: id.user.id,
        vault_id,
        contact_important_date_type_id,
    }
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/mood-tracking-parameters",
    operation_id = "listVaultMoodTrackingParameters",
    tag = "Vaults",
    summary = "List the vault's mood tracking parameters, by position",
    params(("vault_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "Parameters, ordered by `position`.", body = MoodTrackingParameterList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R173"])), ("x-services" = json!([])))
)]
pub async fn list_vault_mood_tracking_parameters(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
) -> ApiResult<Json<MoodTrackingParameterList>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let rows = mood_tracking_parameters::Entity::find()
        .filter(mood_tracking_parameters::Column::VaultId.eq(vault_id))
        .order_by_asc(mood_tracking_parameters::Column::Position)
        .order_by_asc(mood_tracking_parameters::Column::Id)
        .all(&state.db)
        .await?;
    Ok(Json(MoodTrackingParameterList { data: rows.into_iter().map(Into::into).collect() }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/mood-tracking-parameters",
    operation_id = "createVaultMoodTrackingParameter",
    tag = "Vaults",
    summary = "Create a mood tracking parameter",
    description = "Placed after the last one.",
    params(("vault_id" = uuid::Uuid, Path)),
    request_body = MoodTrackingParameterCreate,
    responses((status = 201, description = "The created parameter.", body = MoodTrackingParameter), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R191"])), ("x-services" = json!(["CreateMoodTrackingParameter"])))
)]
pub async fn create_vault_mood_tracking_parameter(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Json(body): Json<MoodTrackingParameterCreate>,
) -> ApiResult<(StatusCode, Json<MoodTrackingParameter>)> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    let mut v = Validator::new();
    let label = required(&mut v, "label", body.label, 255);
    let hex_color = required(&mut v, "hex_color", body.hex_color, 255);
    v.finish()?;
    let parameter = CreateMoodTrackingParameter {
        account_id: id.user.account_id,
        author_id: id.user.id,
        vault_id,
        label: label.unwrap(),
        hex_color: hex_color.unwrap(),
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(parameter.into())))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/mood-tracking-parameters/{mood_tracking_parameter_id}",
    operation_id = "updateVaultMoodTrackingParameter",
    tag = "Vaults",
    summary = "Edit or move a mood tracking parameter",
    description = "Changing `position` shifts the siblings in between.",
    params(("vault_id" = uuid::Uuid, Path), ("mood_tracking_parameter_id" = i64, Path)),
    request_body = MoodTrackingParameterUpdate,
    responses((status = 200, description = "The updated parameter.", body = MoodTrackingParameter), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R192", "R193"])), ("x-services" = json!(["UpdateMoodTrackingParameter", "UpdateMoodTrackingParameterPosition"])))
)]
pub async fn update_vault_mood_tracking_parameter(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, mood_tracking_parameter_id)): Path<(Uuid, Id)>,
    Json(body): Json<MoodTrackingParameterUpdate>,
) -> ApiResult<Json<MoodTrackingParameter>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    let mut parameter = find_mood_tracking_parameter(&state, vault_id, mood_tracking_parameter_id).await?;
    let mut v = Validator::new();
    let label = sent(&mut v, "label", body.label, "required", 255);
    let hex_color = sent(&mut v, "hex_color", body.hex_color, "required", 255);
    let new_position = position(&mut v, body.position);
    v.finish()?;
    let (account_id, author_id) = (id.user.account_id, id.user.id);
    let tx = state.db.begin().await?;
    if label.is_some() || hex_color.is_some() {
        // Left out, the label is the one the PHP form sent back: the stored
        // label, else the translated key (the model's `label` accessor).
        let label = label
            .or_else(|| parameter.label.clone())
            .or_else(|| {
                parameter.label_translation_key.as_deref().map(|k| crate::i18n::t(&crate::i18n::current(), k, &[]))
            })
            .unwrap_or_default();
        parameter = UpdateMoodTrackingParameter {
            account_id,
            author_id,
            vault_id,
            mood_tracking_parameter_id: parameter.id,
            label,
            hex_color: hex_color.unwrap_or(parameter.hex_color),
        }
        .execute(&tx)
        .await?;
    }
    if let Some(new_position) = new_position {
        parameter = UpdateMoodTrackingParameterPosition {
            account_id,
            author_id,
            vault_id,
            mood_tracking_parameter_id: parameter.id,
            new_position,
        }
        .execute(&tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(parameter.into()))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/mood-tracking-parameters/{mood_tracking_parameter_id}",
    operation_id = "deleteVaultMoodTrackingParameter",
    tag = "Vaults",
    summary = "Delete a mood tracking parameter",
    description = "Deletes the mood tracking events that used it.",
    params(("vault_id" = uuid::Uuid, Path), ("mood_tracking_parameter_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R194"])), ("x-services" = json!(["DestroyMoodTrackingParameter"])))
)]
pub async fn delete_vault_mood_tracking_parameter(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, mood_tracking_parameter_id)): Path<(Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    DestroyMoodTrackingParameter {
        account_id: id.user.account_id,
        author_id: id.user.id,
        vault_id,
        mood_tracking_parameter_id,
    }
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/life-event-categories",
    operation_id = "listVaultLifeEventCategories",
    tag = "Vaults",
    summary = "List the vault's life event categories with their types",
    params(("vault_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "Categories by `position`, each with its types by `position`.", body = LifeEventCategoryList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R173"])), ("x-services" = json!([])))
)]
pub async fn list_vault_life_event_categories(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
) -> ApiResult<Json<LifeEventCategoryList>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let rows = life_event_categories::Entity::find()
        .filter(life_event_categories::Column::VaultId.eq(vault_id))
        .order_by_asc(life_event_categories::Column::Position)
        .order_by_asc(life_event_categories::Column::Id)
        .all(&state.db)
        .await?;
    let mut types = life_event_types_of(&state.db, rows.iter().map(|c| c.id).collect()).await?;
    let data = rows
        .into_iter()
        .map(|c| {
            let t = types.remove(&c.id).unwrap_or_default();
            LifeEventCategory::new(c, t)
        })
        .collect();
    Ok(Json(LifeEventCategoryList { data }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/life-event-categories",
    operation_id = "createVaultLifeEventCategory",
    tag = "Vaults",
    summary = "Create a life event category",
    description = "Placed after the last one; `can_be_deleted` is true.",
    params(("vault_id" = uuid::Uuid, Path)),
    request_body = LifeEventCategoryCreate,
    responses((status = 201, description = "The created category (no types yet).", body = LifeEventCategory), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R195"])), ("x-services" = json!(["CreateLifeEventCategory"])))
)]
pub async fn create_vault_life_event_category(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Json(body): Json<LifeEventCategoryCreate>,
) -> ApiResult<(StatusCode, Json<LifeEventCategory>)> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    let mut v = Validator::new();
    let label = required(&mut v, "label", body.label, 255);
    v.finish()?;
    let category = CreateLifeEventCategory {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        label: label.unwrap(),
        can_be_deleted: true,
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(LifeEventCategory::new(category, Vec::new()))))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/life-event-categories/{life_event_category_id}",
    operation_id = "updateVaultLifeEventCategory",
    tag = "Vaults",
    summary = "Rename or move a life event category",
    description = "Changing `position` shifts the siblings in between.",
    params(("vault_id" = uuid::Uuid, Path), ("life_event_category_id" = i64, Path)),
    request_body = LifeEventCategoryUpdate,
    responses((status = 200, description = "The updated category.", body = LifeEventCategory), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R196", "R198"])), ("x-services" = json!(["UpdateLifeEventCategory", "UpdateLifeEventCategoryPosition"])))
)]
pub async fn update_vault_life_event_category(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, life_event_category_id)): Path<(Uuid, Id)>,
    Json(body): Json<LifeEventCategoryUpdate>,
) -> ApiResult<Json<LifeEventCategory>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    let mut category = find_life_event_category(&state, vault_id, life_event_category_id).await?;
    let mut v = Validator::new();
    let label = sent(&mut v, "label", body.label, "required", 255);
    let new_position = position(&mut v, body.position);
    v.finish()?;
    let (account_id, author_id) = (id.user.account_id, id.user.id);
    let tx = state.db.begin().await?;
    if let Some(label) = label {
        category = UpdateLifeEventCategory {
            account_id,
            vault_id,
            author_id,
            life_event_category_id: category.id,
            label,
            can_be_deleted: category.can_be_deleted,
        }
        .execute(&tx)
        .await?;
    }
    if let Some(new_position) = new_position {
        category = UpdateLifeEventCategoryPosition {
            account_id,
            author_id,
            vault_id,
            life_event_category_id: category.id,
            new_position,
        }
        .execute(&tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(life_event_category_with_types(&state.db, category).await?))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/life-event-categories/{life_event_category_id}",
    operation_id = "deleteVaultLifeEventCategory",
    tag = "Vaults",
    summary = "Delete a life event category",
    description = "409 when `can_be_deleted` is false. Deletes its types and the life events that used them.",
    params(("vault_id" = uuid::Uuid, Path), ("life_event_category_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 409, description = "State or uniqueness conflict (`conflict`).")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R197"])), ("x-services" = json!(["DestroyLifeEventCategory"])))
)]
pub async fn delete_vault_life_event_category(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, life_event_category_id)): Path<(Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    DestroyLifeEventCategory {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        life_event_category_id,
    }
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/life-event-categories/{life_event_category_id}/life-event-types",
    operation_id = "createVaultLifeEventType",
    tag = "Vaults",
    summary = "Add a life event type to a category",
    description = "Placed after the category's last type; `can_be_deleted` is true.",
    params(("vault_id" = uuid::Uuid, Path), ("life_event_category_id" = i64, Path)),
    request_body = LifeEventTypeCreate,
    responses((status = 201, description = "The created type.", body = LifeEventType), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R199"])), ("x-services" = json!(["CreateLifeEventType"])))
)]
pub async fn create_vault_life_event_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, life_event_category_id)): Path<(Uuid, Id)>,
    Json(body): Json<LifeEventTypeCreate>,
) -> ApiResult<(StatusCode, Json<LifeEventType>)> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    let category = find_life_event_category(&state, vault_id, life_event_category_id).await?;
    let mut v = Validator::new();
    let label = required(&mut v, "label", body.label, 255);
    v.finish()?;
    let r#type = CreateLifeEventType {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        life_event_category_id: category.id,
        label: label.unwrap(),
        can_be_deleted: true,
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(r#type.into())))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/life-event-categories/{life_event_category_id}/life-event-types/{life_event_type_id}",
    operation_id = "updateVaultLifeEventType",
    tag = "Vaults",
    summary = "Rename or move a life event type within its category",
    description = "Changing `position` shifts the siblings in between.",
    params(("vault_id" = uuid::Uuid, Path), ("life_event_category_id" = i64, Path), ("life_event_type_id" = i64, Path)),
    request_body = LifeEventTypeUpdate,
    responses((status = 200, description = "The updated type.", body = LifeEventType), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R200", "R202"])), ("x-services" = json!(["UpdateLifeEventType", "UpdateLifeEventTypePosition"])))
)]
pub async fn update_vault_life_event_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, life_event_category_id, life_event_type_id)): Path<(Uuid, Id, Id)>,
    Json(body): Json<LifeEventTypeUpdate>,
) -> ApiResult<Json<LifeEventType>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    let mut r#type = find_life_event_type(&state, vault_id, life_event_category_id, life_event_type_id).await?;
    let mut v = Validator::new();
    let label = sent(&mut v, "label", body.label, "required", 255);
    let new_position = position(&mut v, body.position);
    v.finish()?;
    let (account_id, author_id) = (id.user.account_id, id.user.id);
    let tx = state.db.begin().await?;
    if let Some(label) = label {
        r#type = UpdateLifeEventType {
            account_id,
            vault_id,
            author_id,
            life_event_category_id,
            life_event_type_id: r#type.id,
            label,
            can_be_deleted: r#type.can_be_deleted,
        }
        .execute(&tx)
        .await?;
    }
    if let Some(new_position) = new_position {
        r#type = UpdateLifeEventTypePosition {
            account_id,
            author_id,
            vault_id,
            life_event_category_id,
            life_event_type_id: r#type.id,
            new_position,
        }
        .execute(&tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(r#type.into()))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/life-event-categories/{life_event_category_id}/life-event-types/{life_event_type_id}",
    operation_id = "deleteVaultLifeEventType",
    tag = "Vaults",
    summary = "Delete a life event type",
    description = "409 when `can_be_deleted` is false. Deletes the life events of this type.",
    params(("vault_id" = uuid::Uuid, Path), ("life_event_category_id" = i64, Path), ("life_event_type_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 409, description = "State or uniqueness conflict (`conflict`).")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R201"])), ("x-services" = json!(["DestroyLifeEventType"])))
)]
pub async fn delete_vault_life_event_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, life_event_category_id, life_event_type_id)): Path<(Uuid, Id, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    DestroyLifeEventType {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        life_event_category_id,
        life_event_type_id,
    }
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/quick-fact-templates",
    operation_id = "listVaultQuickFactTemplates",
    tag = "Vaults",
    summary = "List the vault's quick fact templates, by position",
    params(("vault_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "Templates, ordered by `position`.", body = QuickFactTemplateList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R173"])), ("x-services" = json!([])))
)]
pub async fn list_vault_quick_fact_templates(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
) -> ApiResult<Json<QuickFactTemplateList>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let rows = vault_quick_facts_templates::Entity::find()
        .filter(vault_quick_facts_templates::Column::VaultId.eq(vault_id))
        .order_by_asc(vault_quick_facts_templates::Column::Position)
        .order_by_asc(vault_quick_facts_templates::Column::Id)
        .all(&state.db)
        .await?;
    Ok(Json(QuickFactTemplateList { data: rows.into_iter().map(Into::into).collect() }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/quick-fact-templates",
    operation_id = "createVaultQuickFactTemplate",
    tag = "Vaults",
    summary = "Create a quick fact template",
    description = "Placed after the last one.",
    params(("vault_id" = uuid::Uuid, Path)),
    request_body = QuickFactTemplateCreate,
    responses((status = 201, description = "The created template.", body = QuickFactTemplate), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R203"])), ("x-services" = json!(["CreateQuickFactTemplate"])))
)]
pub async fn create_vault_quick_fact_template(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Json(body): Json<QuickFactTemplateCreate>,
) -> ApiResult<(StatusCode, Json<QuickFactTemplate>)> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    let mut v = Validator::new();
    let label = required(&mut v, "label", body.label, 255);
    v.finish()?;
    let template = CreateQuickFactTemplate {
        account_id: id.user.account_id,
        author_id: id.user.id,
        vault_id,
        label: label.unwrap(),
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(template.into())))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/quick-fact-templates/{quick_fact_template_id}",
    operation_id = "updateVaultQuickFactTemplate",
    tag = "Vaults",
    summary = "Rename or move a quick fact template",
    description = "Changing `position` shifts the siblings in between.",
    params(("vault_id" = uuid::Uuid, Path), ("quick_fact_template_id" = i64, Path)),
    request_body = QuickFactTemplateUpdate,
    responses((status = 200, description = "The updated template.", body = QuickFactTemplate), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R204", "R205"])), ("x-services" = json!(["UpdateQuickFactTemplate", "UpdateQuickFactTemplatePosition"])))
)]
pub async fn update_vault_quick_fact_template(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, quick_fact_template_id)): Path<(Uuid, Id)>,
    Json(body): Json<QuickFactTemplateUpdate>,
) -> ApiResult<Json<QuickFactTemplate>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    let mut template = find_quick_fact_template(&state, vault_id, quick_fact_template_id).await?;
    let mut v = Validator::new();
    let label = sent(&mut v, "label", body.label, "required", 255);
    let new_position = position(&mut v, body.position);
    v.finish()?;
    let (account_id, author_id) = (id.user.account_id, id.user.id);
    let tx = state.db.begin().await?;
    if let Some(label) = label {
        template = UpdateQuickFactTemplate {
            account_id,
            author_id,
            vault_id,
            vault_quick_facts_template_id: template.id,
            label,
        }
        .execute(&tx)
        .await?;
    }
    if let Some(new_position) = new_position {
        template = UpdateQuickFactTemplatePosition {
            account_id,
            author_id,
            vault_id,
            vault_quick_facts_template_id: template.id,
            new_position,
        }
        .execute(&tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(template.into()))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/quick-fact-templates/{quick_fact_template_id}",
    operation_id = "deleteVaultQuickFactTemplate",
    tag = "Vaults",
    summary = "Delete a quick fact template",
    description = "Deletes the contacts' quick facts of this template.",
    params(("vault_id" = uuid::Uuid, Path), ("quick_fact_template_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:manage")), ("x-inventory" = json!(["R206"])), ("x-services" = json!(["DestroyQuickFactTemplate"])))
)]
pub async fn delete_vault_quick_fact_template(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, quick_fact_template_id)): Path<(Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Manage).await?;
    DestroyQuickFactTemplate {
        account_id: id.user.account_id,
        author_id: id.user.id,
        vault_id,
        vault_quick_facts_template_id: quick_fact_template_id,
    }
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The operations of this module.
pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_vault_labels, create_vault_label))
        .routes(routes!(update_vault_label, delete_vault_label))
        .routes(routes!(list_vault_tags, create_vault_tag))
        .routes(routes!(update_vault_tag, delete_vault_tag))
        .routes(routes!(list_vault_contact_important_date_types, create_vault_contact_important_date_type))
        .routes(routes!(update_vault_contact_important_date_type, delete_vault_contact_important_date_type))
        .routes(routes!(list_vault_mood_tracking_parameters, create_vault_mood_tracking_parameter))
        .routes(routes!(update_vault_mood_tracking_parameter, delete_vault_mood_tracking_parameter))
        .routes(routes!(list_vault_life_event_categories, create_vault_life_event_category))
        .routes(routes!(update_vault_life_event_category, delete_vault_life_event_category))
        .routes(routes!(create_vault_life_event_type))
        .routes(routes!(update_vault_life_event_type, delete_vault_life_event_type))
        .routes(routes!(list_vault_quick_fact_templates, create_vault_quick_fact_template))
        .routes(routes!(update_vault_quick_fact_template, delete_vault_quick_fact_template))
}

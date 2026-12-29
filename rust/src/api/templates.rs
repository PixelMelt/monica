//! `/api/v1` operations: contact templates, their pages and the modules on them (X023), the
//! account's module definitions, post templates with their sections and
//! group types with their roles. Reads are open to account members, writes
//! need an account administrator (Q9).

use crate::db::id::Id;
use crate::domains::settings::manage_group_types::{
    CreateGroupType, CreateGroupTypeRole, DestroyGroupType, DestroyGroupTypeRole, UpdateGroupType,
    UpdateGroupTypePosition, UpdateGroupTypeRole, UpdateGroupTypeRolePosition,
};
use crate::domains::settings::manage_post_templates::{
    CreatePostTemplate, CreatePostTemplateSection, DestroyPostTemplate, DestroyPostTemplateSection, UpdatePostTemplate,
    UpdatePostTemplatePosition, UpdatePostTemplateSection, UpdatePostTemplateSectionPosition,
};
use crate::domains::settings::manage_templates::{
    AssociateModuleToTemplatePage, CreateTemplate, CreateTemplatePage, DestroyTemplate, DestroyTemplatePage,
    RemoveModuleFromTemplatePage, UpdateModulePosition, UpdateTemplate, UpdateTemplatePage, UpdateTemplatePagePosition,
};
use crate::entities::{
    group_type_roles, group_types, module_template_page, modules, post_template_sections, post_templates,
    template_pages, templates,
};
use crate::error::{ApiError, ApiResult};
use crate::http::access;
use crate::http::auth::Auth;
use crate::http::json::Json;
use crate::http::session::Identity;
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

#[derive(Serialize, ToSchema)]
pub struct Template {
    pub name: Option<String>,
    pub name_translation_key: Option<String>,
    #[schema(value_type = i64)]
    pub id: Id,
    /// False for the account's seeded default template.
    pub can_be_deleted: bool,
}

#[derive(Serialize, ToSchema)]
pub struct TemplateDetail {
    pub name: Option<String>,
    pub name_translation_key: Option<String>,
    #[schema(value_type = i64)]
    pub id: Id,
    /// False for the account's seeded default template.
    pub can_be_deleted: bool,
    /// Every page of the template, ordered by `position`.
    pub pages: Vec<TemplatePage>,
}

#[derive(Serialize, ToSchema)]
pub struct TemplateList {
    pub data: Vec<Template>,
}

#[derive(Deserialize, ToSchema)]
pub struct TemplateCreate {
    pub name: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct TemplateUpdate {
    pub name: Option<String>,
}

/// A tab of the contact page.
#[derive(Serialize, ToSchema)]
pub struct TemplatePage {
    pub name: Option<String>,
    pub name_translation_key: Option<String>,
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = i64)]
    pub template_id: Id,
    /// Derived from the name; identifies the tab in contact page URLs.
    pub slug: String,
    /// `contact_information` for the fixed page every template has
    /// (the contact header: avatar, names, labels, …); null for the
    /// other pages.
    pub r#type: Option<String>,
    pub position: Option<i64>,
    /// False for the contact information page.
    pub can_be_deleted: bool,
}

#[derive(Serialize, ToSchema)]
pub struct TemplatePageDetail {
    pub name: Option<String>,
    pub name_translation_key: Option<String>,
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = i64)]
    pub template_id: Id,
    /// Derived from the name; identifies the tab in contact page URLs.
    pub slug: String,
    /// `contact_information` for the fixed page every template has
    /// (the contact header: avatar, names, labels, …); null for the
    /// other pages.
    pub r#type: Option<String>,
    pub position: Option<i64>,
    /// False for the contact information page.
    pub can_be_deleted: bool,
    /// The modules on the page, ordered by `position`.
    pub modules: Vec<TemplatePageModule>,
    /// The account's modules that fit this page (see getTemplatePage),
    /// ordered by `id`; the page sorts them by display name.
    pub available_modules: Vec<TemplatePageAvailableModule>,
}

/// An account module as placed on a template page.
#[derive(Serialize, ToSchema)]
pub struct TemplatePageModule {
    pub name: Option<String>,
    pub name_translation_key: Option<String>,
    #[schema(value_type = i64)]
    pub id: Id,
    pub r#type: Option<String>,
    /// True if the module can only go on the contact information page; false if it can only go on the other pages.
    pub reserved_to_contact_information: bool,
    pub can_be_deleted: bool,
    /// Stored page size; set only on the seeded notes module and not read by any page today.
    pub pagination: Option<i64>,
    /// Position on the page (1-based).
    pub position: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct TemplatePageAvailableModule {
    pub name: Option<String>,
    pub name_translation_key: Option<String>,
    #[schema(value_type = i64)]
    pub id: Id,
    pub r#type: Option<String>,
    /// True if the module can only go on the contact information page; false if it can only go on the other pages.
    pub reserved_to_contact_information: bool,
    pub can_be_deleted: bool,
    /// Stored page size; set only on the seeded notes module and not read by any page today.
    pub pagination: Option<i64>,
    /// Computed. True when the module is already on this page.
    pub already_used: bool,
}

#[derive(Deserialize, ToSchema)]
pub struct TemplatePageCreate {
    pub name: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct TemplatePageUpdate {
    pub name: Option<String>,
    pub position: Option<i64>,
}

#[derive(Deserialize, ToSchema)]
pub struct TemplatePageModuleUpdate {
    pub position: Option<i64>,
}

/// One of the account's module definitions (`modules` table). `type`
/// decides what the module block on a contact page shows.
#[derive(Serialize, ToSchema)]
pub struct AccountModule {
    pub name: Option<String>,
    pub name_translation_key: Option<String>,
    #[schema(value_type = i64)]
    pub id: Id,
    pub r#type: Option<String>,
    /// True if the module can only go on the contact information page; false if it can only go on the other pages.
    pub reserved_to_contact_information: bool,
    pub can_be_deleted: bool,
    /// Stored page size; set only on the seeded notes module and not read by any page today.
    pub pagination: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct AccountModuleList {
    pub data: Vec<AccountModule>,
}

/// Seeded rows keep `label_translation_key`; user-created rows have a
/// `label`. The client shows `label` when set, else translates the key.
#[derive(Serialize, ToSchema)]
pub struct PostTemplate {
    #[schema(value_type = i64)]
    pub id: Id,
    pub label: Option<String>,
    pub label_translation_key: Option<String>,
    pub position: i64,
    /// False for the seeded "Regular post" template.
    pub can_be_deleted: bool,
    /// Ordered by `position`.
    pub sections: Vec<PostTemplateSection>,
}

/// A section a new post starts with. `label` / `label_translation_key` as on `PostTemplate`.
#[derive(Serialize, ToSchema)]
pub struct PostTemplateSection {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = i64)]
    pub post_template_id: Id,
    pub label: Option<String>,
    pub label_translation_key: Option<String>,
    pub position: i64,
    pub can_be_deleted: bool,
}

#[derive(Serialize, ToSchema)]
pub struct PostTemplateList {
    pub data: Vec<PostTemplate>,
}

#[derive(Deserialize, ToSchema)]
pub struct PostTemplateCreate {
    pub label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct PostTemplateUpdate {
    pub label: Option<String>,
    pub position: Option<i64>,
}

#[derive(Deserialize, ToSchema)]
pub struct PostTemplateSectionCreate {
    pub label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct PostTemplateSectionUpdate {
    pub label: Option<String>,
    pub position: Option<i64>,
}

/// `label` / `label_translation_key`: the client shows `label` when set,
/// else translates the key.
#[derive(Serialize, ToSchema)]
pub struct GroupType {
    #[schema(value_type = i64)]
    pub id: Id,
    pub label: Option<String>,
    pub label_translation_key: Option<String>,
    pub position: i64,
    /// Ordered by `position`.
    pub roles: Vec<GroupTypeRole>,
}

#[derive(Serialize, ToSchema)]
pub struct GroupTypeRole {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = i64)]
    pub group_type_id: Id,
    pub label: Option<String>,
    pub label_translation_key: Option<String>,
    pub position: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct GroupTypeList {
    pub data: Vec<GroupType>,
}

#[derive(Deserialize, ToSchema)]
pub struct GroupTypeCreate {
    pub label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct GroupTypeUpdate {
    pub label: Option<String>,
    pub position: Option<i64>,
}

#[derive(Deserialize, ToSchema)]
pub struct GroupTypeRoleCreate {
    pub label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct GroupTypeRoleUpdate {
    pub label: Option<String>,
    pub position: Option<i64>,
}

// ---------------------------------------------------------------- read models

impl From<templates::Model> for Template {
    fn from(t: templates::Model) -> Self {
        Template {
            name: t.name,
            name_translation_key: t.name_translation_key,
            id: t.id,
            can_be_deleted: t.can_be_deleted,
        }
    }
}

impl From<template_pages::Model> for TemplatePage {
    fn from(p: template_pages::Model) -> Self {
        TemplatePage {
            name: p.name,
            name_translation_key: p.name_translation_key,
            id: p.id,
            template_id: p.template_id,
            slug: p.slug,
            r#type: p.r#type,
            position: p.position.map(i64::from),
            can_be_deleted: p.can_be_deleted,
        }
    }
}

impl From<modules::Model> for AccountModule {
    fn from(m: modules::Model) -> Self {
        AccountModule {
            name: m.name,
            name_translation_key: m.name_translation_key,
            id: m.id,
            r#type: m.r#type,
            reserved_to_contact_information: m.reserved_to_contact_information,
            can_be_deleted: m.can_be_deleted,
            pagination: m.pagination.map(i64::from),
        }
    }
}

impl TemplatePageModule {
    /// `PersonalizeTemplatePageShowViewHelper::dtoModule`: the module with
    /// its pivot position on the page.
    fn new(m: modules::Model, position: Option<i32>) -> Self {
        TemplatePageModule {
            name: m.name,
            name_translation_key: m.name_translation_key,
            id: m.id,
            r#type: m.r#type,
            reserved_to_contact_information: m.reserved_to_contact_information,
            can_be_deleted: m.can_be_deleted,
            pagination: m.pagination.map(i64::from),
            position: position.map(i64::from),
        }
    }
}

impl From<post_template_sections::Model> for PostTemplateSection {
    fn from(s: post_template_sections::Model) -> Self {
        PostTemplateSection {
            id: s.id,
            post_template_id: s.post_template_id,
            label: s.label,
            label_translation_key: s.label_translation_key,
            position: i64::from(s.position),
            can_be_deleted: s.can_be_deleted,
        }
    }
}

impl From<group_type_roles::Model> for GroupTypeRole {
    fn from(r: group_type_roles::Model) -> Self {
        GroupTypeRole {
            id: r.id,
            group_type_id: r.group_type_id,
            label: r.label,
            label_translation_key: r.label_translation_key,
            position: r.position.map(i64::from),
        }
    }
}

/// `PersonalizePostTemplateViewHelper::dto`: the post template with its
/// sections by position.
async fn post_template_dto<C: ConnectionTrait>(db: &C, t: post_templates::Model) -> ApiResult<PostTemplate> {
    let sections = post_template_sections::Entity::find()
        .filter(post_template_sections::Column::PostTemplateId.eq(t.id))
        .order_by_asc(post_template_sections::Column::Position)
        .order_by_asc(post_template_sections::Column::Id)
        .all(db)
        .await?;
    Ok(PostTemplate {
        id: t.id,
        label: t.label,
        label_translation_key: t.label_translation_key,
        position: i64::from(t.position),
        can_be_deleted: t.can_be_deleted,
        sections: sections.into_iter().map(Into::into).collect(),
    })
}

/// `PersonalizeGroupTypeViewHelper::dto`: the group type with its roles by
/// position.
async fn group_type_dto<C: ConnectionTrait>(db: &C, t: group_types::Model) -> ApiResult<GroupType> {
    let roles = group_type_roles::Entity::find()
        .filter(group_type_roles::Column::GroupTypeId.eq(t.id))
        .order_by_asc(group_type_roles::Column::Position)
        .order_by_asc(group_type_roles::Column::Id)
        .all(db)
        .await?;
    Ok(GroupType {
        id: t.id,
        label: t.label,
        label_translation_key: t.label_translation_key,
        position: i64::from(t.position),
        roles: roles.into_iter().map(Into::into).collect(),
    })
}

/// The modules on `page_id` with their positions, by position.
async fn page_modules<C: ConnectionTrait>(db: &C, page_id: Id) -> ApiResult<Vec<TemplatePageModule>> {
    let rows = module_template_page::Entity::find()
        .filter(module_template_page::Column::TemplatePageId.eq(page_id))
        .order_by_asc(module_template_page::Column::Position)
        .order_by_asc(module_template_page::Column::ModuleId)
        .find_also_related(modules::Entity)
        .all(db)
        .await?;
    Ok(rows.into_iter().filter_map(|(pivot, m)| Some(TemplatePageModule::new(m?, pivot.position))).collect())
}

/// `module_id` as placed on `page_id`; 404 if it isn't on the page.
async fn page_module<C: ConnectionTrait>(db: &C, page_id: Id, module_id: Id) -> ApiResult<TemplatePageModule> {
    let (pivot, module) = module_template_page::Entity::find()
        .filter(module_template_page::Column::TemplatePageId.eq(page_id))
        .filter(module_template_page::Column::ModuleId.eq(module_id))
        .find_also_related(modules::Entity)
        .one(db)
        .await?
        .and_then(|(p, m)| m.map(|m| (p, m)))
        .ok_or_else(ApiError::not_found)?;
    Ok(TemplatePageModule::new(module, pivot.position))
}

// ---------------------------------------------------------------- lookups (404)

async fn find_template(state: &AppState, id: &Identity, template_id: Id) -> ApiResult<templates::Model> {
    templates::Entity::find_by_id(template_id)
        .filter(templates::Column::AccountId.eq(id.user.account_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

async fn find_page(state: &AppState, id: &Identity, template_id: Id, page_id: Id) -> ApiResult<template_pages::Model> {
    let template = find_template(state, id, template_id).await?;
    template_pages::Entity::find_by_id(page_id)
        .filter(template_pages::Column::TemplateId.eq(template.id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

async fn find_module(state: &AppState, id: &Identity, module_id: Id) -> ApiResult<modules::Model> {
    modules::Entity::find_by_id(module_id)
        .filter(modules::Column::AccountId.eq(id.user.account_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

async fn find_post_template(state: &AppState, id: &Identity, post_template_id: Id) -> ApiResult<post_templates::Model> {
    post_templates::Entity::find_by_id(post_template_id)
        .filter(post_templates::Column::AccountId.eq(id.user.account_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

async fn find_post_template_section(
    state: &AppState,
    id: &Identity,
    post_template_id: Id,
    section_id: Id,
) -> ApiResult<post_template_sections::Model> {
    let post_template = find_post_template(state, id, post_template_id).await?;
    post_template_sections::Entity::find_by_id(section_id)
        .filter(post_template_sections::Column::PostTemplateId.eq(post_template.id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

async fn find_group_type(state: &AppState, id: &Identity, group_type_id: Id) -> ApiResult<group_types::Model> {
    group_types::Entity::find_by_id(group_type_id)
        .filter(group_types::Column::AccountId.eq(id.user.account_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

async fn find_group_type_role(
    state: &AppState,
    id: &Identity,
    group_type_id: Id,
    role_id: Id,
) -> ApiResult<group_type_roles::Model> {
    let group_type = find_group_type(state, id, group_type_id).await?;
    group_type_roles::Entity::find_by_id(role_id)
        .filter(group_type_roles::Column::GroupTypeId.eq(group_type.id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

// ---------------------------------------------------------------- validation

/// A name or label the body must carry: `required|string|max:255`.
fn required_text(v: &mut Validator, field: &str, value: Option<String>) -> Option<String> {
    let value = clean(value);
    if v.required(field, &value) {
        v.max_len(field, value.as_deref(), 255);
    }
    value
}

/// A name or label the body may carry (PATCH): absent leaves it unchanged,
/// present must pass `required|string|max:255`.
fn optional_text(v: &mut Validator, field: &str, value: Option<String>) -> Option<String> {
    let present = value.is_some();
    let value = clean(value);
    if present && v.required(field, &value) {
        v.max_len(field, value.as_deref(), 255);
    }
    value
}

/// A new `position`: an integer of at least 1.
fn position(v: &mut Validator, value: Option<i64>) -> Option<i32> {
    v.between("position", value, 1, i64::from(i32::MAX));
    value.and_then(|p| i32::try_from(p).ok())
}

#[utoipa::path(
    get,
    path = "/account/templates",
    operation_id = "listTemplates",
    tag = "Account",
    summary = "List the account's contact templates",
    description = "Ordered by `id`. The settings page sorts by display name client-side, as names can be translation keys. Also used to pick a template when creating a contact, on a contact without a template and in vault settings.",
    responses((status = 200, description = "The templates.", body = TemplateList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R298"])), ("x-services" = json!([])))
)]
pub async fn list_templates(State(state): State<AppState>, Auth(id): Auth) -> ApiResult<Json<TemplateList>> {
    let rows = templates::Entity::find()
        .filter(templates::Column::AccountId.eq(id.user.account_id))
        .order_by_asc(templates::Column::Id)
        .all(&state.db)
        .await?;
    Ok(Json(TemplateList { data: rows.into_iter().map(Into::into).collect() }))
}

#[utoipa::path(
    post,
    path = "/account/templates",
    operation_id = "createTemplate",
    tag = "Account",
    summary = "Create a contact template",
    description = "Also creates the template's fixed contact information page (`type: contact_information`, position 1, `can_be_deleted: false`).",
    request_body = TemplateCreate,
    responses((status = 201, description = "The created template.", body = Template), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R299"])), ("x-services" = json!(["CreateTemplate", "CreateTemplatePage"])))
)]
pub async fn create_template(
    State(state): State<AppState>,
    Auth(id): Auth,
    Json(body): Json<TemplateCreate>,
) -> ApiResult<(StatusCode, Json<Template>)> {
    access::administrator(&id)?;
    let mut v = Validator::new();
    let name = required_text(&mut v, "name", body.name);
    v.finish()?;
    // CreateTemplate creates the contact information page (CreateTemplatePage).
    let tx = state.db.begin().await?;
    let template = CreateTemplate {
        account_id: id.user.account_id,
        author_id: id.user.id,
        name,
        name_translation_key: None,
        can_be_deleted: None,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(template.into())))
}

#[utoipa::path(
    get,
    path = "/account/templates/{template_id}",
    operation_id = "getTemplate",
    tag = "Account",
    summary = "Get a template with its pages",
    description = "`pages` holds every page ordered by `position`, including the contact information page; the settings page shows that one apart and doesn't let it be renamed, moved or deleted.",
    params(("template_id" = i64, Path)),
    responses((status = 200, description = "The template.", body = TemplateDetail), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R302"])), ("x-services" = json!([])))
)]
pub async fn get_template(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(template_id): Path<Id>,
) -> ApiResult<Json<TemplateDetail>> {
    let template = find_template(&state, &id, template_id).await?;
    let pages = template_pages::Entity::find()
        .filter(template_pages::Column::TemplateId.eq(template.id))
        .order_by_asc(template_pages::Column::Position)
        .order_by_asc(template_pages::Column::Id)
        .all(&state.db)
        .await?;
    Ok(Json(TemplateDetail {
        name: template.name,
        name_translation_key: template.name_translation_key,
        id: template.id,
        can_be_deleted: template.can_be_deleted,
        pages: pages.into_iter().map(Into::into).collect(),
    }))
}

#[utoipa::path(
    patch,
    path = "/account/templates/{template_id}",
    operation_id = "updateTemplate",
    tag = "Account",
    summary = "Rename a template",
    params(("template_id" = i64, Path)),
    request_body = TemplateUpdate,
    responses((status = 200, description = "The updated template.", body = Template), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R300"])), ("x-services" = json!(["UpdateTemplate"])))
)]
pub async fn update_template(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(template_id): Path<Id>,
    Json(body): Json<TemplateUpdate>,
) -> ApiResult<Json<Template>> {
    access::administrator(&id)?;
    let template = find_template(&state, &id, template_id).await?;
    let mut v = Validator::new();
    let name = required_text(&mut v, "name", body.name);
    v.finish()?;
    let template = UpdateTemplate {
        account_id: id.user.account_id,
        author_id: id.user.id,
        template_id: template.id,
        name: name.unwrap_or_default(),
    }
    .execute(&state.db)
    .await?;
    Ok(Json(template.into()))
}

#[utoipa::path(
    delete,
    path = "/account/templates/{template_id}",
    operation_id = "deleteTemplate",
    tag = "Account",
    summary = "Delete a template",
    description = "Deletes its pages too. Contacts using it get `template_id = null` and vaults using it as default get `default_template_id = null`. 409 when `can_be_deleted` is false (today only the UI prevents it).",
    params(("template_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 409, description = "State or uniqueness conflict (`conflict`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R301"])), ("x-services" = json!(["DestroyTemplate"])))
)]
pub async fn delete_template(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(template_id): Path<Id>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    let template = find_template(&state, &id, template_id).await?;
    // F18: 409 when `can_be_deleted` is false (DestroyTemplate).
    let tx = state.db.begin().await?;
    DestroyTemplate { account_id: id.user.account_id, author_id: id.user.id, template_id: template.id }
        .execute(&tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/account/templates/{template_id}/pages",
    operation_id = "createTemplatePage",
    tag = "Account",
    summary = "Add a page to a template",
    description = "Appended after the last page, with `type: null`, `can_be_deleted: true` and `slug` derived from `name`.",
    params(("template_id" = i64, Path)),
    request_body = TemplatePageCreate,
    responses((status = 201, description = "The created page.", body = TemplatePage), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R303"])), ("x-services" = json!(["CreateTemplatePage"])))
)]
pub async fn create_template_page(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(template_id): Path<Id>,
    Json(body): Json<TemplatePageCreate>,
) -> ApiResult<(StatusCode, Json<TemplatePage>)> {
    access::administrator(&id)?;
    let template = find_template(&state, &id, template_id).await?;
    let mut v = Validator::new();
    let name = required_text(&mut v, "name", body.name);
    v.finish()?;
    let page = CreateTemplatePage {
        account_id: id.user.account_id,
        author_id: id.user.id,
        template_id: template.id,
        name,
        name_translation_key: None,
        r#type: None,
        can_be_deleted: Some(true),
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(page.into())))
}

#[utoipa::path(
    get,
    path = "/account/templates/{template_id}/pages/{template_page_id}",
    operation_id = "getTemplatePage",
    tag = "Account",
    summary = "Get a template page with its modules",
    description = "`modules` are the modules on the page, ordered by their position on it. `available_modules` are the account's modules that may go on this page: those with `reserved_to_contact_information` true for the contact information page, false for any other page.",
    params(("template_id" = i64, Path), ("template_page_id" = i64, Path)),
    responses((status = 200, description = "The page.", body = TemplatePageDetail), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R306"])), ("x-services" = json!([])))
)]
pub async fn get_template_page(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((template_id, template_page_id)): Path<(Id, Id)>,
) -> ApiResult<Json<TemplatePageDetail>> {
    let page = find_page(&state, &id, template_id, template_page_id).await?;
    let modules = page_modules(&state.db, page.id).await?;
    // The contact information page takes the modules reserved to it, the
    // other pages take the rest.
    let fitting = modules::Entity::find()
        .filter(modules::Column::AccountId.eq(id.user.account_id))
        .filter(modules::Column::ReservedToContactInformation.eq(page.r#type.as_deref() == Some("contact_information")))
        .order_by_asc(modules::Column::Id)
        .all(&state.db)
        .await?;
    let available_modules = fitting
        .into_iter()
        .map(|m| TemplatePageAvailableModule {
            already_used: modules.iter().any(|on_page| on_page.id == m.id),
            name: m.name,
            name_translation_key: m.name_translation_key,
            id: m.id,
            r#type: m.r#type,
            reserved_to_contact_information: m.reserved_to_contact_information,
            can_be_deleted: m.can_be_deleted,
            pagination: m.pagination.map(i64::from),
        })
        .collect();
    Ok(Json(TemplatePageDetail {
        name: page.name,
        name_translation_key: page.name_translation_key,
        id: page.id,
        template_id: page.template_id,
        slug: page.slug,
        r#type: page.r#type,
        position: page.position.map(i64::from),
        can_be_deleted: page.can_be_deleted,
        modules,
        available_modules,
    }))
}

#[utoipa::path(
    patch,
    path = "/account/templates/{template_id}/pages/{template_page_id}",
    operation_id = "updateTemplatePage",
    tag = "Account",
    summary = "Rename or move a template page",
    description = "Renaming also regenerates `slug`. Moving shifts the template's other pages. Positions count every page of the template; the contact information page sits at 1, so the settings page sends 2 or more.",
    params(("template_id" = i64, Path), ("template_page_id" = i64, Path)),
    request_body = TemplatePageUpdate,
    responses((status = 200, description = "The updated page.", body = TemplatePage), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R304", "R307"])), ("x-services" = json!(["UpdateTemplatePage", "UpdateTemplatePagePosition"])))
)]
pub async fn update_template_page(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((template_id, template_page_id)): Path<(Id, Id)>,
    Json(body): Json<TemplatePageUpdate>,
) -> ApiResult<Json<TemplatePage>> {
    access::administrator(&id)?;
    let mut page = find_page(&state, &id, template_id, template_page_id).await?;
    let mut v = Validator::new();
    let name = optional_text(&mut v, "name", body.name);
    let new_position = position(&mut v, body.position);
    v.finish()?;
    let (account_id, author_id) = (id.user.account_id, id.user.id);
    let tx = state.db.begin().await?;
    if let Some(name) = name {
        page = UpdateTemplatePage { account_id, author_id, template_id, template_page_id, name }.execute(&tx).await?;
    }
    if let Some(new_position) = new_position {
        page = UpdateTemplatePagePosition { account_id, author_id, template_id, template_page_id, new_position }
            .execute(&tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Json(page.into()))
}

#[utoipa::path(
    delete,
    path = "/account/templates/{template_id}/pages/{template_page_id}",
    operation_id = "deleteTemplatePage",
    tag = "Account",
    summary = "Delete a template page",
    description = "Removes the page's module assignments; the modules and the contacts' data stay. The other pages keep their positions. 409 when `can_be_deleted` is false (the contact information page; today only the UI prevents it, and deleting it breaks the contact page).",
    params(("template_id" = i64, Path), ("template_page_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 409, description = "State or uniqueness conflict (`conflict`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R305"])), ("x-services" = json!(["DestroyTemplatePage"])))
)]
pub async fn delete_template_page(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((template_id, template_page_id)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    let page = find_page(&state, &id, template_id, template_page_id).await?;
    // F18: 409 for the contact information page (DestroyTemplatePage).
    DestroyTemplatePage {
        account_id: id.user.account_id,
        author_id: id.user.id,
        template_id,
        template_page_id: page.id,
    }
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    put,
    path = "/account/templates/{template_id}/pages/{template_page_id}/modules/{module_id}",
    operation_id = "addTemplatePageModule",
    tag = "Account",
    summary = "Put a module on a template page",
    description = "Appends the account module after the page's last module. If it is already on the page, nothing changes.",
    params(("template_id" = i64, Path), ("template_page_id" = i64, Path), ("module_id" = i64, Path)),
    responses((status = 200, description = "The module as placed on the page.", body = TemplatePageModule), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R308"])), ("x-services" = json!(["AssociateModuleToTemplatePage"])))
)]
pub async fn add_template_page_module(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((template_id, template_page_id, module_id)): Path<(Id, Id, Id)>,
) -> ApiResult<Json<TemplatePageModule>> {
    access::administrator(&id)?;
    let page = find_page(&state, &id, template_id, template_page_id).await?;
    let module = find_module(&state, &id, module_id).await?;
    // Already on the page: nothing changes (the PHP moved it last).
    if let Ok(placed) = page_module(&state.db, page.id, module.id).await {
        return Ok(Json(placed));
    }
    AssociateModuleToTemplatePage {
        account_id: id.user.account_id,
        author_id: id.user.id,
        template_id,
        template_page_id: page.id,
        module_id: module.id,
    }
    .execute(&state.db)
    .await?;
    Ok(Json(page_module(&state.db, page.id, module.id).await?))
}

#[utoipa::path(
    patch,
    path = "/account/templates/{template_id}/pages/{template_page_id}/modules/{module_id}",
    operation_id = "updateTemplatePageModule",
    tag = "Account",
    summary = "Move a module on a template page",
    description = "Shifts the page's other modules. 404 if the module isn't on the page.",
    params(("template_id" = i64, Path), ("template_page_id" = i64, Path), ("module_id" = i64, Path)),
    request_body = TemplatePageModuleUpdate,
    responses((status = 200, description = "The module with its new position.", body = TemplatePageModule), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R309"])), ("x-services" = json!(["UpdateModulePosition"])))
)]
pub async fn update_template_page_module(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((template_id, template_page_id, module_id)): Path<(Id, Id, Id)>,
    Json(body): Json<TemplatePageModuleUpdate>,
) -> ApiResult<Json<TemplatePageModule>> {
    access::administrator(&id)?;
    let page = find_page(&state, &id, template_id, template_page_id).await?;
    page_module(&state.db, page.id, module_id).await?;
    let mut v = Validator::new();
    v.required("position", &body.position);
    let new_position = position(&mut v, body.position);
    v.finish()?;
    let tx = state.db.begin().await?;
    UpdateModulePosition {
        account_id: id.user.account_id,
        author_id: id.user.id,
        template_id,
        template_page_id: page.id,
        module_id,
        new_position: new_position.unwrap_or(1),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(page_module(&state.db, page.id, module_id).await?))
}

#[utoipa::path(
    delete,
    path = "/account/templates/{template_id}/pages/{template_page_id}/modules/{module_id}",
    operation_id = "removeTemplatePageModule",
    tag = "Account",
    summary = "Take a module off a template page",
    description = "The module and the contacts' data stay; the page's other modules keep their positions. 404 if the module isn't on the page.",
    params(("template_id" = i64, Path), ("template_page_id" = i64, Path), ("module_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R310"])), ("x-services" = json!(["RemoveModuleFromTemplatePage"])))
)]
pub async fn remove_template_page_module(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((template_id, template_page_id, module_id)): Path<(Id, Id, Id)>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    let page = find_page(&state, &id, template_id, template_page_id).await?;
    // F11: 404 if the module isn't on the page (the service no longer toggles).
    RemoveModuleFromTemplatePage {
        account_id: id.user.account_id,
        author_id: id.user.id,
        template_id,
        template_page_id: page.id,
        module_id,
    }
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/account/modules",
    operation_id = "listAccountModules",
    tag = "Account",
    summary = "List the account's module definitions",
    description = "Ordered by `id`; the settings page sorts by display name client-side. Modules are seeded with the account and can't be created, edited or deleted.",
    responses((status = 200, description = "The modules.", body = AccountModuleList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R311"])), ("x-services" = json!([])))
)]
pub async fn list_account_modules(State(state): State<AppState>, Auth(id): Auth) -> ApiResult<Json<AccountModuleList>> {
    let rows = modules::Entity::find()
        .filter(modules::Column::AccountId.eq(id.user.account_id))
        .order_by_asc(modules::Column::Id)
        .all(&state.db)
        .await?;
    Ok(Json(AccountModuleList { data: rows.into_iter().map(Into::into).collect() }))
}

#[utoipa::path(
    get,
    path = "/account/post-templates",
    operation_id = "listPostTemplates",
    tag = "Account",
    summary = "List post templates with their sections",
    description = "Ordered by `position`, sections too. Also feeds the template picker when writing a journal post.",
    responses((status = 200, description = "The post templates.", body = PostTemplateList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R260"])), ("x-services" = json!([])))
)]
pub async fn list_post_templates(State(state): State<AppState>, Auth(id): Auth) -> ApiResult<Json<PostTemplateList>> {
    let rows = post_templates::Entity::find()
        .filter(post_templates::Column::AccountId.eq(id.user.account_id))
        .order_by_asc(post_templates::Column::Position)
        .order_by_asc(post_templates::Column::Id)
        .all(&state.db)
        .await?;
    let mut data = Vec::with_capacity(rows.len());
    for t in rows {
        data.push(post_template_dto(&state.db, t).await?);
    }
    Ok(Json(PostTemplateList { data }))
}

#[utoipa::path(
    post,
    path = "/account/post-templates",
    operation_id = "createPostTemplate",
    tag = "Account",
    summary = "Create a post template",
    description = "Appended after the last one, with `can_be_deleted: true` and no sections.",
    request_body = PostTemplateCreate,
    responses((status = 201, description = "The created post template.", body = PostTemplate), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R261"])), ("x-services" = json!(["CreatePostTemplate"])))
)]
pub async fn create_post_template(
    State(state): State<AppState>,
    Auth(id): Auth,
    Json(body): Json<PostTemplateCreate>,
) -> ApiResult<(StatusCode, Json<PostTemplate>)> {
    access::administrator(&id)?;
    let mut v = Validator::new();
    let label = required_text(&mut v, "label", body.label);
    v.finish()?;
    let template = CreatePostTemplate {
        account_id: id.user.account_id,
        author_id: id.user.id,
        label,
        label_translation_key: None,
        can_be_deleted: true,
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(post_template_dto(&state.db, template).await?)))
}

#[utoipa::path(
    patch,
    path = "/account/post-templates/{post_template_id}",
    operation_id = "updatePostTemplate",
    tag = "Account",
    summary = "Rename or move a post template",
    description = "Moving shifts the other post templates.",
    params(("post_template_id" = i64, Path)),
    request_body = PostTemplateUpdate,
    responses((status = 200, description = "The updated post template.", body = PostTemplate), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R262", "R264"])), ("x-services" = json!(["UpdatePostTemplate", "UpdatePostTemplatePosition"])))
)]
pub async fn update_post_template(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(post_template_id): Path<Id>,
    Json(body): Json<PostTemplateUpdate>,
) -> ApiResult<Json<PostTemplate>> {
    access::administrator(&id)?;
    let mut template = find_post_template(&state, &id, post_template_id).await?;
    let mut v = Validator::new();
    let label = optional_text(&mut v, "label", body.label);
    let new_position = position(&mut v, body.position);
    v.finish()?;
    let (account_id, author_id) = (id.user.account_id, id.user.id);
    let tx = state.db.begin().await?;
    if let Some(label) = label {
        template = UpdatePostTemplate { account_id, author_id, post_template_id, label }.execute(&tx).await?;
    }
    if let Some(new_position) = new_position {
        template =
            UpdatePostTemplatePosition { account_id, author_id, post_template_id, new_position }.execute(&tx).await?;
    }
    tx.commit().await?;
    Ok(Json(post_template_dto(&state.db, template).await?))
}

#[utoipa::path(
    delete,
    path = "/account/post-templates/{post_template_id}",
    operation_id = "deletePostTemplate",
    tag = "Account",
    summary = "Delete a post template",
    description = "Deletes its sections; existing posts keep their own sections. The others keep their positions. 409 when `can_be_deleted` is false (today only the UI prevents it).",
    params(("post_template_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 409, description = "State or uniqueness conflict (`conflict`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R263"])), ("x-services" = json!(["DestroyPostTemplate"])))
)]
pub async fn delete_post_template(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(post_template_id): Path<Id>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    let template = find_post_template(&state, &id, post_template_id).await?;
    // F18: 409 when `can_be_deleted` is false (DestroyPostTemplate).
    DestroyPostTemplate { account_id: id.user.account_id, author_id: id.user.id, post_template_id: template.id }
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/account/post-templates/{post_template_id}/sections",
    operation_id = "createPostTemplateSection",
    tag = "Account",
    summary = "Add a section to a post template",
    description = "Appended after the last section, with `can_be_deleted: true`.",
    params(("post_template_id" = i64, Path)),
    request_body = PostTemplateSectionCreate,
    responses((status = 201, description = "The created section.", body = PostTemplateSection), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R265"])), ("x-services" = json!(["CreatePostTemplateSection"])))
)]
pub async fn create_post_template_section(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(post_template_id): Path<Id>,
    Json(body): Json<PostTemplateSectionCreate>,
) -> ApiResult<(StatusCode, Json<PostTemplateSection>)> {
    access::administrator(&id)?;
    let template = find_post_template(&state, &id, post_template_id).await?;
    let mut v = Validator::new();
    let label = required_text(&mut v, "label", body.label);
    v.finish()?;
    let section = CreatePostTemplateSection {
        account_id: id.user.account_id,
        author_id: id.user.id,
        post_template_id: template.id,
        label,
        label_translation_key: None,
        can_be_deleted: true,
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(section.into())))
}

#[utoipa::path(
    patch,
    path = "/account/post-templates/{post_template_id}/sections/{post_template_section_id}",
    operation_id = "updatePostTemplateSection",
    tag = "Account",
    summary = "Rename or move a post template section",
    description = "Moving shifts the template's other sections.",
    params(("post_template_id" = i64, Path), ("post_template_section_id" = i64, Path)),
    request_body = PostTemplateSectionUpdate,
    responses((status = 200, description = "The updated section.", body = PostTemplateSection), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R266", "R268"])), ("x-services" = json!(["UpdatePostTemplateSection", "UpdatePostTemplateSectionPosition"])))
)]
pub async fn update_post_template_section(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((post_template_id, post_template_section_id)): Path<(Id, Id)>,
    Json(body): Json<PostTemplateSectionUpdate>,
) -> ApiResult<Json<PostTemplateSection>> {
    access::administrator(&id)?;
    let mut section = find_post_template_section(&state, &id, post_template_id, post_template_section_id).await?;
    let mut v = Validator::new();
    let label = optional_text(&mut v, "label", body.label);
    let new_position = position(&mut v, body.position);
    v.finish()?;
    let (account_id, author_id) = (id.user.account_id, id.user.id);
    let tx = state.db.begin().await?;
    if let Some(label) = label {
        section =
            UpdatePostTemplateSection { account_id, author_id, post_template_id, post_template_section_id, label }
                .execute(&tx)
                .await?;
    }
    if let Some(new_position) = new_position {
        section = UpdatePostTemplateSectionPosition {
            account_id,
            author_id,
            post_template_id,
            post_template_section_id,
            new_position,
        }
        .execute(&tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(section.into()))
}

#[utoipa::path(
    delete,
    path = "/account/post-templates/{post_template_id}/sections/{post_template_section_id}",
    operation_id = "deletePostTemplateSection",
    tag = "Account",
    summary = "Delete a post template section",
    description = "The other sections keep their positions. 409 when `can_be_deleted` is false (today not checked).",
    params(("post_template_id" = i64, Path), ("post_template_section_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 409, description = "State or uniqueness conflict (`conflict`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R267"])), ("x-services" = json!(["DestroyPostTemplateSection"])))
)]
pub async fn delete_post_template_section(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((post_template_id, post_template_section_id)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    let section = find_post_template_section(&state, &id, post_template_id, post_template_section_id).await?;
    // F18: 409 when `can_be_deleted` is false (DestroyPostTemplateSection).
    DestroyPostTemplateSection {
        account_id: id.user.account_id,
        author_id: id.user.id,
        post_template_id,
        post_template_section_id: section.id,
    }
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/account/group-types",
    operation_id = "listGroupTypes",
    tag = "Account",
    summary = "List group types with their roles",
    description = "Ordered by `position`, roles too. Also feeds the group type and role pickers on groups and on a contact's groups module.",
    responses((status = 200, description = "The group types.", body = GroupTypeList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R269"])), ("x-services" = json!([])))
)]
pub async fn list_group_types(State(state): State<AppState>, Auth(id): Auth) -> ApiResult<Json<GroupTypeList>> {
    let rows = group_types::Entity::find()
        .filter(group_types::Column::AccountId.eq(id.user.account_id))
        .order_by_asc(group_types::Column::Position)
        .order_by_asc(group_types::Column::Id)
        .all(&state.db)
        .await?;
    let mut data = Vec::with_capacity(rows.len());
    for t in rows {
        data.push(group_type_dto(&state.db, t).await?);
    }
    Ok(Json(GroupTypeList { data }))
}

#[utoipa::path(
    post,
    path = "/account/group-types",
    operation_id = "createGroupType",
    tag = "Account",
    summary = "Create a group type",
    description = "Appended after the last one, with no roles.",
    request_body = GroupTypeCreate,
    responses((status = 201, description = "The created group type.", body = GroupType), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R270"])), ("x-services" = json!(["CreateGroupType"])))
)]
pub async fn create_group_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Json(body): Json<GroupTypeCreate>,
) -> ApiResult<(StatusCode, Json<GroupType>)> {
    access::administrator(&id)?;
    let mut v = Validator::new();
    let label = required_text(&mut v, "label", body.label);
    v.finish()?;
    let group_type =
        CreateGroupType { account_id: id.user.account_id, author_id: id.user.id, label, label_translation_key: None }
            .execute(&state.db)
            .await?;
    Ok((StatusCode::CREATED, Json(group_type_dto(&state.db, group_type).await?)))
}

#[utoipa::path(
    patch,
    path = "/account/group-types/{group_type_id}",
    operation_id = "updateGroupType",
    tag = "Account",
    summary = "Rename or move a group type",
    description = "Moving shifts the other group types.",
    params(("group_type_id" = i64, Path)),
    request_body = GroupTypeUpdate,
    responses((status = 200, description = "The updated group type.", body = GroupType), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R271", "R273"])), ("x-services" = json!(["UpdateGroupType", "UpdateGroupTypePosition"])))
)]
pub async fn update_group_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(group_type_id): Path<Id>,
    Json(body): Json<GroupTypeUpdate>,
) -> ApiResult<Json<GroupType>> {
    access::administrator(&id)?;
    let mut group_type = find_group_type(&state, &id, group_type_id).await?;
    let mut v = Validator::new();
    let label = optional_text(&mut v, "label", body.label);
    let new_position = position(&mut v, body.position);
    v.finish()?;
    let (account_id, author_id) = (id.user.account_id, id.user.id);
    let tx = state.db.begin().await?;
    if let Some(label) = label {
        group_type = UpdateGroupType { account_id, author_id, group_type_id, label }.execute(&tx).await?;
    }
    if let Some(new_position) = new_position {
        group_type =
            UpdateGroupTypePosition { account_id, author_id, group_type_id, new_position }.execute(&tx).await?;
    }
    tx.commit().await?;
    Ok(Json(group_type_dto(&state.db, group_type).await?))
}

#[utoipa::path(
    delete,
    path = "/account/group-types/{group_type_id}",
    operation_id = "deleteGroupType",
    tag = "Account",
    summary = "Delete a group type",
    description = "Deletes its roles and moves the group types after it up by one. Groups of this type get `group_type_id = null`; members with one of its roles get `group_type_role_id = null`.",
    params(("group_type_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R272"])), ("x-services" = json!(["DestroyGroupType"])))
)]
pub async fn delete_group_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(group_type_id): Path<Id>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    let group_type = find_group_type(&state, &id, group_type_id).await?;
    let tx = state.db.begin().await?;
    DestroyGroupType { account_id: id.user.account_id, author_id: id.user.id, group_type_id: group_type.id }
        .execute(&tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/account/group-types/{group_type_id}/roles",
    operation_id = "createGroupTypeRole",
    tag = "Account",
    summary = "Add a role to a group type",
    description = "Appended after the last role.",
    params(("group_type_id" = i64, Path)),
    request_body = GroupTypeRoleCreate,
    responses((status = 201, description = "The created role.", body = GroupTypeRole), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R274"])), ("x-services" = json!(["CreateGroupTypeRole"])))
)]
pub async fn create_group_type_role(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(group_type_id): Path<Id>,
    Json(body): Json<GroupTypeRoleCreate>,
) -> ApiResult<(StatusCode, Json<GroupTypeRole>)> {
    access::administrator(&id)?;
    let group_type = find_group_type(&state, &id, group_type_id).await?;
    let mut v = Validator::new();
    let label = required_text(&mut v, "label", body.label);
    v.finish()?;
    let role = CreateGroupTypeRole {
        account_id: id.user.account_id,
        author_id: id.user.id,
        group_type_id: group_type.id,
        label,
        label_translation_key: None,
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(role.into())))
}

#[utoipa::path(
    patch,
    path = "/account/group-types/{group_type_id}/roles/{group_type_role_id}",
    operation_id = "updateGroupTypeRole",
    tag = "Account",
    summary = "Rename or move a group type role",
    description = "Moving shifts the group type's other roles.",
    params(("group_type_id" = i64, Path), ("group_type_role_id" = i64, Path)),
    request_body = GroupTypeRoleUpdate,
    responses((status = 200, description = "The updated role.", body = GroupTypeRole), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R275", "R277"])), ("x-services" = json!(["UpdateGroupTypeRole", "UpdateGroupTypeRolePosition"])))
)]
pub async fn update_group_type_role(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((group_type_id, group_type_role_id)): Path<(Id, Id)>,
    Json(body): Json<GroupTypeRoleUpdate>,
) -> ApiResult<Json<GroupTypeRole>> {
    access::administrator(&id)?;
    let mut role = find_group_type_role(&state, &id, group_type_id, group_type_role_id).await?;
    let mut v = Validator::new();
    let label = optional_text(&mut v, "label", body.label);
    let new_position = position(&mut v, body.position);
    v.finish()?;
    let (account_id, author_id) = (id.user.account_id, id.user.id);
    let tx = state.db.begin().await?;
    if let Some(label) = label {
        role = UpdateGroupTypeRole { account_id, author_id, group_type_id, group_type_role_id, label }
            .execute(&tx)
            .await?;
    }
    if let Some(new_position) = new_position {
        role = UpdateGroupTypeRolePosition { account_id, author_id, group_type_id, group_type_role_id, new_position }
            .execute(&tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Json(role.into()))
}

#[utoipa::path(
    delete,
    path = "/account/group-types/{group_type_id}/roles/{group_type_role_id}",
    operation_id = "deleteGroupTypeRole",
    tag = "Account",
    summary = "Delete a group type role",
    description = "Moves the roles after it up by one. Group members with this role get `group_type_role_id = null`.",
    params(("group_type_id" = i64, Path), ("group_type_role_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R276"])), ("x-services" = json!(["DestroyGroupTypeRole"])))
)]
pub async fn delete_group_type_role(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((group_type_id, group_type_role_id)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    let role = find_group_type_role(&state, &id, group_type_id, group_type_role_id).await?;
    let tx = state.db.begin().await?;
    DestroyGroupTypeRole {
        account_id: id.user.account_id,
        author_id: id.user.id,
        group_type_id,
        group_type_role_id: role.id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The operations of this module.
pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_templates, create_template))
        .routes(routes!(get_template, update_template, delete_template))
        .routes(routes!(create_template_page))
        .routes(routes!(get_template_page, update_template_page, delete_template_page))
        .routes(routes!(add_template_page_module, update_template_page_module, remove_template_page_module))
        .routes(routes!(list_account_modules))
        .routes(routes!(list_post_templates, create_post_template))
        .routes(routes!(update_post_template, delete_post_template))
        .routes(routes!(create_post_template_section))
        .routes(routes!(update_post_template_section, delete_post_template_section))
        .routes(routes!(list_group_types, create_group_type))
        .routes(routes!(update_group_type, delete_group_type))
        .routes(routes!(create_group_type_role))
        .routes(routes!(update_group_type_role, delete_group_type_role))
}

//! `/api/v1` operations: groups.

use std::collections::HashMap;

use super::templates::GroupType;
use super::templates::GroupTypeRole;
use crate::db::id::Id;
use crate::db::timestamp::Timestamp;
use crate::db::uuid::Uuid;
use crate::domains::base::VaultPermission;
use crate::domains::contact::manage_groups::{CreateGroup, DestroyGroup, UpdateGroup};
use crate::entities::{contact_group, contacts, group_type_roles, group_types, groups};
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

#[derive(Serialize, ToSchema)]
pub struct Group {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub vault_id: Uuid,
    pub name: String,
    /// The group's type with its roles; null when it has none.
    pub group_type: Option<GroupType>,
    /// Ordered by `first_name` (collation-aware).
    pub members: Vec<GroupMember>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Clone, Serialize, ToSchema)]
pub struct GroupMember {
    #[schema(value_type = uuid::Uuid)]
    pub id: Uuid,
    #[schema(value_type = uuid::Uuid)]
    pub vault_id: Uuid,
    pub first_name: Option<String>,
    pub middle_name: Option<String>,
    pub last_name: Option<String>,
    pub nickname: Option<String>,
    pub maiden_name: Option<String>,
    pub prefix: Option<String>,
    pub suffix: Option<String>,
    pub avatar_file_id: Option<i64>,
    /// False for contacts hidden from lists (e.g. created via a relationship).
    pub listed: bool,
    /// Computed from the contact's birthdate important date; null when unknown.
    pub age: Option<i64>,
    /// The member's role in the group (`contact_group.group_type_role_id`).
    pub group_type_role_id: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct GroupDetail {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub vault_id: Uuid,
    pub name: String,
    /// The group's type with its roles; null when it has none.
    pub group_type: Option<GroupType>,
    /// Ordered by `first_name` (collation-aware).
    pub members: Vec<GroupMember>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
    /// Computed: members bucketed by role, the type's roles in
    /// `position` order (empty buckets included), then one bucket with
    /// `role: null` for members without a role of the current type,
    /// present only when it has members.
    pub roles: Vec<GroupDetailRole>,
}

#[derive(Serialize, ToSchema)]
pub struct GroupList {
    pub data: Vec<Group>,
}

#[derive(Deserialize, ToSchema)]
pub struct GroupCreate {
    pub name: Option<String>,
    /// One of the account's group types.
    pub group_type_id: Option<i64>,
}

#[derive(Deserialize, ToSchema)]
pub struct GroupUpdate {
    pub name: Option<String>,
    /// One of the account's group types.
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub group_type_id: Option<Option<i64>>,
}

#[derive(Serialize, ToSchema)]
pub struct GroupDetailRole {
    pub role: Option<GroupTypeRole>,
    pub members: Vec<GroupMember>,
}

/// A group type with the roles it has, by position.
#[derive(Clone)]
struct TypeWithRoles {
    group_type: group_types::Model,
    roles: Vec<group_type_roles::Model>,
}

impl TypeWithRoles {
    fn to_schema(&self) -> GroupType {
        let t = &self.group_type;
        GroupType {
            id: t.id,
            label: t.label.clone(),
            label_translation_key: t.label_translation_key.clone(),
            position: i64::from(t.position),
            roles: self.roles.iter().map(role).collect(),
        }
    }
}

fn role(r: &group_type_roles::Model) -> GroupTypeRole {
    GroupTypeRole {
        id: r.id,
        group_type_id: r.group_type_id,
        label: r.label.clone(),
        label_translation_key: r.label_translation_key.clone(),
        position: r.position.map(i64::from),
    }
}

/// The group types `ids` with their roles (`orderBy('position')`).
async fn load_types<C: ConnectionTrait>(db: &C, ids: Vec<Id>) -> ApiResult<HashMap<Id, TypeWithRoles>> {
    let mut out = HashMap::new();
    if ids.is_empty() {
        return Ok(out);
    }
    for t in group_types::Entity::find().filter(group_types::Column::Id.is_in(ids.clone())).all(db).await? {
        out.insert(t.id, TypeWithRoles { group_type: t, roles: Vec::new() });
    }
    let mut roles = group_type_roles::Entity::find()
        .filter(group_type_roles::Column::GroupTypeId.is_in(ids))
        .order_by_asc(group_type_roles::Column::Id)
        .all(db)
        .await?;
    // `orderBy('position')`, with NULL positions first as MySQL and SQLite
    // sort them.
    roles.sort_by_key(|r| r.position);
    for r in roles {
        if let Some(t) = out.get_mut(&r.group_type_id) {
            t.roles.push(r);
        }
    }
    Ok(out)
}

/// The members of each group: its contacts (soft-deleted ones excluded)
/// with their age and role, by first name.
async fn load_members<C: ConnectionTrait>(db: &C, group_ids: Vec<Id>) -> ApiResult<HashMap<Id, Vec<GroupMember>>> {
    let mut out: HashMap<Id, Vec<GroupMember>> = HashMap::new();
    if group_ids.is_empty() {
        return Ok(out);
    }
    let links = contact_group::Entity::find().filter(contact_group::Column::GroupId.is_in(group_ids)).all(db).await?;
    if links.is_empty() {
        return Ok(out);
    }
    let contact_ids: Vec<Uuid> = links.iter().map(|l| l.contact_id).collect();
    let contacts: HashMap<Uuid, contacts::Model> = contacts::Entity::live()
        .filter(contacts::Column::Id.is_in(contact_ids))
        .all(db)
        .await?
        .into_iter()
        .map(|c| (c.id, c))
        .collect();
    let list: Vec<contacts::Model> = contacts.values().cloned().collect();
    let ages = super::views::ages(db, &list).await?;
    for link in links {
        let Some(c) = contacts.get(&link.contact_id) else { continue };
        out.entry(link.group_id).or_default().push(GroupMember {
            id: c.id,
            vault_id: c.vault_id,
            first_name: c.first_name.clone(),
            middle_name: c.middle_name.clone(),
            last_name: c.last_name.clone(),
            nickname: c.nickname.clone(),
            maiden_name: c.maiden_name.clone(),
            prefix: c.prefix.clone(),
            suffix: c.suffix.clone(),
            avatar_file_id: c.file_id.map(|f| f.0),
            listed: c.listed,
            age: ages.get(&c.id).copied().flatten(),
            group_type_role_id: link.group_type_role_id.map(|r| r.0),
        });
    }
    for members in out.values_mut() {
        crate::text::sort_by_collator(members, |m| m.first_name.clone().unwrap_or_default());
    }
    Ok(out)
}

/// The read models of `rows`, in their order, with their types and members.
async fn load_groups<C: ConnectionTrait>(
    db: &C,
    rows: Vec<groups::Model>,
) -> ApiResult<Vec<(Group, Option<TypeWithRoles>)>> {
    let types = load_types(db, rows.iter().filter_map(|g| g.group_type_id).collect()).await?;
    let mut members = load_members(db, rows.iter().map(|g| g.id).collect()).await?;
    Ok(rows
        .into_iter()
        .map(|g| {
            let group_type = g.group_type_id.and_then(|id| types.get(&id)).cloned();
            let group = Group {
                id: g.id,
                vault_id: g.vault_id,
                name: g.name,
                group_type: group_type.as_ref().map(TypeWithRoles::to_schema),
                members: members.remove(&g.id).unwrap_or_default(),
                created_at: g.created_at.unwrap_or_else(crate::db::now),
                updated_at: g.updated_at.unwrap_or_else(crate::db::now),
            };
            (group, group_type)
        })
        .collect())
}

async fn load_group<C: ConnectionTrait>(db: &C, row: groups::Model) -> ApiResult<(Group, Option<TypeWithRoles>)> {
    Ok(load_groups(db, vec![row]).await?.pop().expect("one group"))
}

/// `$vault->groups()->findOrFail($id)`: a group of the vault, not deleted.
async fn find_group(state: &AppState, vault_id: Uuid, group_id: Id) -> ApiResult<groups::Model> {
    groups::Entity::live()
        .filter(groups::Column::Id.eq(group_id))
        .filter(groups::Column::VaultId.eq(vault_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// `group_type_id` is one of the account's group types (422 `exists`
/// otherwise; the service answers 404 for another account's).
async fn check_group_type(state: &AppState, v: &mut Validator, account_id: Uuid, id: Option<Id>) -> ApiResult<()> {
    if let Some(id) = id
        && group_types::Entity::find_by_id(id)
            .filter(group_types::Column::AccountId.eq(account_id))
            .one(&state.db)
            .await?
            .is_none()
    {
        v.fail("group_type_id", "exists", &[]);
    }
    Ok(())
}

fn check_name(v: &mut Validator, name: &Option<String>) {
    if v.required("name", name) {
        v.max_len("name", name.as_deref(), 255);
    }
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/groups",
    operation_id = "listVaultGroups",
    tag = "Groups",
    summary = "List the vault's groups with their members",
    description = "Ordered by `name` (collation-aware). Not paginated.",
    params(("vault_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "The vault's groups.", body = GroupList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R126"])), ("x-services" = json!([])))
)]
pub async fn list_vault_groups(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
) -> ApiResult<Json<GroupList>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let rows = groups::Entity::live().filter(groups::Column::VaultId.eq(vault_id)).all(&state.db).await?;
    let mut data: Vec<Group> = load_groups(&state.db, rows).await?.into_iter().map(|(g, _)| g).collect();
    crate::text::sort_by_collator(&mut data, |g| g.name.clone());
    Ok(Json(GroupList { data }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/groups",
    operation_id = "createVaultGroup",
    tag = "Groups",
    summary = "Create a group",
    description = "The contact page's \"+ create a group\" choice (R115) is this call followed by `addContactToGroup`; an empty group left by a failed second call is visible and deletable, so no composite call is needed.",
    params(("vault_id" = uuid::Uuid, Path)),
    request_body = GroupCreate,
    responses((status = 201, description = "The created group (no members yet).", body = Group), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R115"])), ("x-services" = json!(["CreateGroup"])))
)]
pub async fn create_vault_group(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Json(body): Json<GroupCreate>,
) -> ApiResult<(StatusCode, Json<Group>)> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let name = clean(body.name);
    let group_type_id = body.group_type_id.map(Id);
    let mut v = Validator::new();
    check_name(&mut v, &name);
    check_group_type(&state, &mut v, id.user.account_id, group_type_id).await?;
    v.finish()?;
    let tx = state.db.begin().await?;
    let group = CreateGroup { account_id: id.user.account_id, vault_id, author_id: id.user.id, group_type_id, name }
        .execute(&tx)
        .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(load_group(&state.db, group).await?.0)))
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/groups/{group_id}",
    operation_id = "getVaultGroup",
    tag = "Groups",
    summary = "Get a group with its members bucketed by role",
    description = "Feeds the group page (R127) and the group edit page (R128), which also needs `listGroupTypes`.",
    params(("vault_id" = uuid::Uuid, Path), ("group_id" = i64, Path)),
    responses((status = 200, description = "The group.", body = GroupDetail), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R127", "R128"])), ("x-services" = json!([])))
)]
pub async fn get_vault_group(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, group_id)): Path<(Uuid, Id)>,
) -> ApiResult<Json<GroupDetail>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let row = find_group(&state, vault_id, group_id).await?;
    let (group, group_type) = load_group(&state.db, row).await?;

    // `GroupShowViewHelper::data`: a bucket per role of the type, then the
    // members without one of those roles.
    let type_roles = group_type.map(|t| t.roles).unwrap_or_default();
    let mut roles: Vec<GroupDetailRole> = type_roles
        .iter()
        .map(|r| GroupDetailRole {
            role: Some(role(r)),
            members: group.members.iter().filter(|m| m.group_type_role_id == Some(r.id.0)).cloned().collect(),
        })
        .collect();
    let without_role: Vec<GroupMember> = group
        .members
        .iter()
        .filter(|m| !type_roles.iter().any(|r| m.group_type_role_id == Some(r.id.0)))
        .cloned()
        .collect();
    if !without_role.is_empty() {
        roles.push(GroupDetailRole { role: None, members: without_role });
    }

    Ok(Json(GroupDetail {
        id: group.id,
        vault_id: group.vault_id,
        name: group.name,
        group_type: group.group_type,
        members: group.members,
        created_at: group.created_at,
        updated_at: group.updated_at,
        roles,
    }))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/groups/{group_id}",
    operation_id = "updateVaultGroup",
    tag = "Groups",
    summary = "Rename a group or change its type",
    params(("vault_id" = uuid::Uuid, Path), ("group_id" = i64, Path)),
    request_body = GroupUpdate,
    responses((status = 200, description = "The updated group.", body = Group), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R129"])), ("x-services" = json!(["UpdateGroup"])))
)]
pub async fn update_vault_group(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, group_id)): Path<(Uuid, Id)>,
    Json(body): Json<GroupUpdate>,
) -> ApiResult<Json<Group>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let group = find_group(&state, vault_id, group_id).await?;
    let mut v = Validator::new();
    let name = match body.name {
        Some(n) => {
            let n = clean(Some(n));
            check_name(&mut v, &n);
            n
        }
        None => Some(group.name.clone()),
    };
    let group_type_id = match body.group_type_id {
        Some(t) => {
            let t = t.map(Id);
            check_group_type(&state, &mut v, id.user.account_id, t).await?;
            t
        }
        None => group.group_type_id,
    };
    v.finish()?;
    let tx = state.db.begin().await?;
    let group = UpdateGroup {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        group_id: group.id,
        group_type_id,
        name,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(load_group(&state.db, group).await?.0))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/groups/{group_id}",
    operation_id = "deleteVaultGroup",
    tag = "Groups",
    summary = "Delete a group",
    description = "Soft delete (`deleted_at`), so CardDAV sync can report it. Done synchronously.",
    params(("vault_id" = uuid::Uuid, Path), ("group_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R130"])), ("x-services" = json!(["DestroyGroup"])))
)]
pub async fn delete_vault_group(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, group_id)): Path<(Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let group = find_group(&state, vault_id, group_id).await?;
    let tx = state.db.begin().await?;
    DestroyGroup { account_id: id.user.account_id, vault_id, author_id: id.user.id, group_id: group.id }
        .execute(&tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The operations of this module.
pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(list_vault_groups, create_vault_group)).routes(routes!(
        get_vault_group,
        update_vault_group,
        delete_vault_group
    ))
}

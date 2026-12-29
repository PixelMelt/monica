//! `/api/v1` operations: account.

use std::collections::HashMap;

use super::base::Emotion;
use crate::db::id::Id;
use crate::db::uuid::Uuid;
use crate::domains::settings::manage_address_types::{CreateAddressType, DestroyAddressType, UpdateAddressType};
use crate::domains::settings::manage_call_reasons::{
    CreateCallReason, CreateCallReasonType, DestroyCallReason, DestroyCallReasonType, UpdateCallReason,
    UpdateCallReasonType,
};
use crate::domains::settings::manage_contact_information_types::{
    CreateContactInformationType, DestroyContactInformationType, UpdateContactInformationType,
};
use crate::domains::settings::manage_currencies::{DisableAllCurrencies, EnableAllCurrencies, ToggleCurrency};
use crate::domains::settings::manage_genders::{CreateGender, DestroyGender, UpdateGender};
use crate::domains::settings::manage_gift_occasions::{
    CreateGiftOccasion, DestroyGiftOccasion, UpdateGiftOccasion, UpdateGiftOccasionPosition,
};
use crate::domains::settings::manage_gift_states::{
    CreateGiftState, DestroyGiftState, UpdateGiftState, UpdateGiftStatePosition,
};
use crate::domains::settings::manage_pet_categories::{CreatePetCategory, DestroyPetCategory, UpdatePetCategory};
use crate::domains::settings::manage_pronouns::{CreatePronoun, DestroyPronoun, UpdatePronoun};
use crate::domains::settings::manage_relationship_types::{
    CreateRelationshipGroupType, CreateRelationshipType, DestroyRelationshipGroupType, DestroyRelationshipType,
    UpdateRelationshipGroupType, UpdateRelationshipType,
};
use crate::domains::settings::manage_religion::{
    CreateReligion, DestroyReligion, UpdateReligion, UpdateReligionPosition,
};
use crate::entities::{
    account_currency, address_types, call_reason_types, call_reasons, contact_information_types, currencies, emotions,
    genders, gift_occasions, gift_states, pet_categories, pronouns, relationship_group_types, relationship_types,
    religions,
};
use crate::error::{ApiError, ApiResult};
use crate::http::access;
use crate::http::auth::Auth;
use crate::http::json::Json;
use crate::http::state::AppState;
use crate::validate::{Validator, clean};
use axum::extract::Path;
use axum::extract::Query;
use axum::extract::State;
use axum::http::StatusCode;
use sea_orm::{ColumnTrait, EntityTrait, PrimaryKeyTrait, QueryFilter, QueryOrder, TransactionTrait};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

#[derive(Deserialize, ToSchema)]
pub struct CancelAccountRequest {
    /// The current password, unless the session confirmed it recently (api-design.md §7.4).
    pub password: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct EmotionList {
    pub data: Vec<Emotion>,
}

#[derive(Deserialize, ToSchema)]
pub struct DeleteAccountUserRequest {
    /// The current password, unless the session confirmed it recently (api-design.md §7.4).
    pub password: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct Gender {
    pub name: Option<String>,
    pub name_translation_key: Option<String>,
    #[schema(value_type = i64)]
    pub id: Id,
    /// vCard gender code, used by the DAV export. Seeded and user-created genders have none.
    pub r#type: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct GenderList {
    pub data: Vec<Gender>,
}

#[derive(Deserialize, ToSchema)]
pub struct GenderCreate {
    pub name: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct GenderUpdate {
    pub name: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct Pronoun {
    pub name: Option<String>,
    pub name_translation_key: Option<String>,
    #[schema(value_type = i64)]
    pub id: Id,
}

#[derive(Serialize, ToSchema)]
pub struct PronounList {
    pub data: Vec<Pronoun>,
}

#[derive(Deserialize, ToSchema)]
pub struct PronounCreate {
    pub name: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct PronounUpdate {
    pub name: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct AddressType {
    pub name: Option<String>,
    pub name_translation_key: Option<String>,
    #[schema(value_type = i64)]
    pub id: Id,
    /// vCard address type used by the DAV export. Seeded: `home`,
    /// `secondary`, `work`, `chalet`, `other`; user-created default `custom`.
    pub r#type: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct AddressTypeList {
    pub data: Vec<AddressType>,
}

#[derive(Deserialize, ToSchema)]
pub struct AddressTypeCreate {
    pub name: Option<String>,
    /// Defaults to `custom`.
    pub r#type: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct AddressTypeUpdate {
    pub name: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct PetCategory {
    pub name: Option<String>,
    pub name_translation_key: Option<String>,
    #[schema(value_type = i64)]
    pub id: Id,
}

#[derive(Serialize, ToSchema)]
pub struct PetCategoryList {
    pub data: Vec<PetCategory>,
}

#[derive(Deserialize, ToSchema)]
pub struct PetCategoryCreate {
    pub name: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct PetCategoryUpdate {
    pub name: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct ContactInformationType {
    pub name: Option<String>,
    pub name_translation_key: Option<String>,
    #[schema(value_type = i64)]
    pub id: Id,
    /// Prefix that makes the value clickable, e.g. `mailto:`, `tel:`.
    pub protocol: Option<String>,
    /// Group: `email`, `phone` (one seeded type each, not deletable),
    /// `IMPP` or `X-SOCIAL-PROFILE`.
    pub r#type: Option<String>,
    pub can_be_deleted: bool,
}

#[derive(Serialize, ToSchema)]
pub struct ContactInformationTypeList {
    pub data: Vec<ContactInformationType>,
}

#[derive(Deserialize, ToSchema)]
pub struct ContactInformationTypeCreate {
    pub name: Option<String>,
    /// The settings page offers `IMPP` and `X-SOCIAL-PROFILE`.
    pub r#type: Option<String>,
    pub protocol: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct ContactInformationTypeUpdate {
    pub name: Option<String>,
    pub r#type: Option<String>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub protocol: Option<Option<String>>,
}

/// Seeded rows have `label_translation_key`; the client shows `label` when set, else translates the key.
#[derive(Serialize, ToSchema)]
pub struct CallReasonType {
    #[schema(value_type = i64)]
    pub id: Id,
    pub label: Option<String>,
    pub label_translation_key: Option<String>,
    pub reasons: Vec<CallReason>,
}

#[derive(Serialize, ToSchema)]
pub struct CallReason {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = i64)]
    pub call_reason_type_id: Id,
    pub label: Option<String>,
    pub label_translation_key: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct CallReasonTypeList {
    pub data: Vec<CallReasonType>,
}

#[derive(Deserialize, ToSchema)]
pub struct CallReasonTypeCreate {
    pub label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct CallReasonTypeUpdate {
    pub label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct CallReasonCreate {
    pub label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct CallReasonUpdate {
    pub label: Option<String>,
}

/// Seeded rows have `label_translation_key`; the client shows `label` when set, else translates the key.
#[derive(Serialize, ToSchema)]
pub struct GiftOccasion {
    #[schema(value_type = i64)]
    pub id: Id,
    pub label: Option<String>,
    pub label_translation_key: Option<String>,
    /// 1-based order.
    pub position: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct GiftOccasionList {
    pub data: Vec<GiftOccasion>,
}

#[derive(Deserialize, ToSchema)]
pub struct GiftOccasionCreate {
    pub label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct GiftOccasionUpdate {
    pub label: Option<String>,
    pub position: Option<i64>,
}

/// Seeded rows have `label_translation_key`; the client shows `label` when set, else translates the key.
#[derive(Serialize, ToSchema)]
pub struct GiftState {
    #[schema(value_type = i64)]
    pub id: Id,
    pub label: Option<String>,
    pub label_translation_key: Option<String>,
    /// 1-based order.
    pub position: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct GiftStateList {
    pub data: Vec<GiftState>,
}

#[derive(Deserialize, ToSchema)]
pub struct GiftStateCreate {
    pub label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct GiftStateUpdate {
    pub label: Option<String>,
    pub position: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct RelationshipGroupType {
    pub name: Option<String>,
    pub name_translation_key: Option<String>,
    #[schema(value_type = i64)]
    pub id: Id,
    /// Marks the seeded groups the family summary reads; null for others.
    pub r#type: Option<String>,
    pub can_be_deleted: bool,
    pub types: Vec<RelationshipType>,
}

#[derive(Serialize, ToSchema)]
pub struct RelationshipType {
    pub name: Option<String>,
    pub name_translation_key: Option<String>,
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = i64)]
    pub relationship_group_type_id: Id,
    /// The name seen from the other contact (e.g. "child" for "parent").
    pub name_reverse_relationship: Option<String>,
    pub name_reverse_relationship_translation_key: Option<String>,
    /// As stored: `family` marks the seeded love types (spouse,
    /// significant other; the PHP constant `TYPE_LOVE` is `family`),
    /// `child` the seeded parent/child type. Null for others.
    pub r#type: Option<String>,
    pub can_be_deleted: bool,
}

#[derive(Serialize, ToSchema)]
pub struct RelationshipGroupTypeList {
    pub data: Vec<RelationshipGroupType>,
}

#[derive(Deserialize, ToSchema)]
pub struct RelationshipGroupTypeCreate {
    pub name: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct RelationshipGroupTypeUpdate {
    pub name: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct RelationshipTypeCreate {
    pub name: Option<String>,
    pub name_reverse_relationship: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct RelationshipTypeUpdate {
    pub name: Option<String>,
    pub name_reverse_relationship: Option<String>,
}

/// Seeded rows have `translation_key`; the client shows `name` when set, else translates the key.
#[derive(Serialize, ToSchema)]
pub struct Religion {
    #[schema(value_type = i64)]
    pub id: Id,
    pub name: Option<String>,
    pub translation_key: Option<String>,
    /// 1-based order.
    pub position: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct ReligionList {
    pub data: Vec<Religion>,
}

#[derive(Deserialize, ToSchema)]
pub struct ReligionCreate {
    pub name: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct ReligionUpdate {
    pub name: Option<String>,
    pub position: Option<i64>,
}

/// A currency (`id` is the currency id) and whether the account offers it.
#[derive(Serialize, ToSchema)]
pub struct AccountCurrency {
    #[schema(value_type = i64)]
    pub id: Id,
    /// ISO 4217 code as seeded in `currencies` (includes some retired codes).
    pub code: String,
    /// Name in the request locale (`lang/*/currencies.php`).
    pub name: String,
    pub active: bool,
}

#[derive(Serialize, ToSchema)]
pub struct AccountCurrencyList {
    pub data: Vec<AccountCurrency>,
}

#[derive(Deserialize, ToSchema)]
pub struct AccountCurrencyUpdate {
    pub active: Option<bool>,
}

// ---------------------------------------------------------------- read models

impl From<genders::Model> for Gender {
    fn from(g: genders::Model) -> Self {
        Gender { name: g.name, name_translation_key: g.name_translation_key, id: g.id, r#type: g.r#type }
    }
}

impl From<pronouns::Model> for Pronoun {
    fn from(p: pronouns::Model) -> Self {
        Pronoun { name: p.name, name_translation_key: p.name_translation_key, id: p.id }
    }
}

impl From<address_types::Model> for AddressType {
    fn from(a: address_types::Model) -> Self {
        AddressType { name: a.name, name_translation_key: a.name_translation_key, id: a.id, r#type: a.r#type }
    }
}

impl From<pet_categories::Model> for PetCategory {
    fn from(c: pet_categories::Model) -> Self {
        PetCategory { name: c.name, name_translation_key: c.name_translation_key, id: c.id }
    }
}

impl From<contact_information_types::Model> for ContactInformationType {
    fn from(t: contact_information_types::Model) -> Self {
        ContactInformationType {
            name: t.name,
            name_translation_key: t.name_translation_key,
            id: t.id,
            protocol: t.protocol,
            r#type: t.r#type,
            can_be_deleted: t.can_be_deleted,
        }
    }
}

impl From<call_reasons::Model> for CallReason {
    fn from(r: call_reasons::Model) -> Self {
        CallReason {
            id: r.id,
            call_reason_type_id: r.call_reason_type_id,
            label: r.label,
            label_translation_key: r.label_translation_key,
        }
    }
}

impl CallReasonType {
    /// `PersonalizeCallReasonsIndexViewHelper::dtoReasonType`.
    fn new(t: call_reason_types::Model, reasons: Vec<call_reasons::Model>) -> Self {
        CallReasonType {
            id: t.id,
            label: t.label,
            label_translation_key: t.label_translation_key,
            reasons: reasons.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<gift_occasions::Model> for GiftOccasion {
    fn from(o: gift_occasions::Model) -> Self {
        GiftOccasion {
            id: o.id,
            label: o.label,
            label_translation_key: o.label_translation_key,
            position: o.position.map(i64::from),
        }
    }
}

impl From<gift_states::Model> for GiftState {
    fn from(s: gift_states::Model) -> Self {
        GiftState {
            id: s.id,
            label: s.label,
            label_translation_key: s.label_translation_key,
            position: s.position.map(i64::from),
        }
    }
}

impl From<relationship_types::Model> for RelationshipType {
    fn from(t: relationship_types::Model) -> Self {
        RelationshipType {
            name: t.name,
            name_translation_key: t.name_translation_key,
            id: t.id,
            relationship_group_type_id: t.relationship_group_type_id,
            name_reverse_relationship: t.name_reverse_relationship,
            name_reverse_relationship_translation_key: t.name_reverse_relationship_translation_key,
            r#type: t.r#type,
            can_be_deleted: t.can_be_deleted,
        }
    }
}

impl RelationshipGroupType {
    /// `PersonalizeRelationshipIndexViewHelper::dtoGroupType`.
    fn new(g: relationship_group_types::Model, types: Vec<relationship_types::Model>) -> Self {
        RelationshipGroupType {
            name: g.name,
            name_translation_key: g.name_translation_key,
            id: g.id,
            r#type: g.r#type,
            can_be_deleted: g.can_be_deleted,
            types: types.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<religions::Model> for Religion {
    fn from(r: religions::Model) -> Self {
        Religion { id: r.id, name: r.name, translation_key: r.translation_key, position: r.position.map(i64::from) }
    }
}

impl AccountCurrency {
    /// `PersonalizeCurrencyIndexViewHelper::dtoCurrency`.
    fn new(c: currencies::Model, active: bool) -> Self {
        AccountCurrency { id: c.id, name: super::reference::currency_name(&c.code), code: c.code, active }
    }
}

// ---------------------------------------------------------------- queries

/// The rows of an account-level table, in `order`.
async fn account_rows<E: EntityTrait>(
    state: &AppState,
    account: E::Column,
    account_id: Uuid,
    order: impl IntoIterator<Item = E::Column>,
) -> ApiResult<Vec<E::Model>> {
    let mut select = E::find().filter(account.eq(account_id));
    for column in order {
        select = select.order_by_asc(column);
    }
    Ok(select.all(&state.db).await?)
}

/// `$account->…()->findOrFail($id)`: a row of the caller's account, else 404.
async fn account_row<E>(state: &AppState, account: E::Column, account_id: Uuid, row_id: Id) -> ApiResult<E::Model>
where
    E: EntityTrait,
    E::PrimaryKey: PrimaryKeyTrait<ValueType = Id>,
{
    E::find_by_id(row_id).filter(account.eq(account_id)).one(&state.db).await?.ok_or_else(ApiError::not_found)
}

/// The reasons of each call reason type, by id.
async fn reasons_by_type(state: &AppState, type_ids: Vec<Id>) -> ApiResult<HashMap<Id, Vec<call_reasons::Model>>> {
    let mut out: HashMap<Id, Vec<call_reasons::Model>> = HashMap::new();
    if type_ids.is_empty() {
        return Ok(out);
    }
    let rows = call_reasons::Entity::find()
        .filter(call_reasons::Column::CallReasonTypeId.is_in(type_ids))
        .order_by_asc(call_reasons::Column::Id)
        .all(&state.db)
        .await?;
    for r in rows {
        out.entry(r.call_reason_type_id).or_default().push(r);
    }
    Ok(out)
}

/// `$reasonType->callReasons()->findOrFail($id)` of a type of the account.
async fn call_reason(state: &AppState, account_id: Uuid, type_id: Id, reason_id: Id) -> ApiResult<call_reasons::Model> {
    let t = account_row::<call_reason_types::Entity>(state, call_reason_types::Column::AccountId, account_id, type_id)
        .await?;
    call_reasons::Entity::find_by_id(reason_id)
        .filter(call_reasons::Column::CallReasonTypeId.eq(t.id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// The relationship types of each group type, by id.
async fn types_by_group(
    state: &AppState,
    group_ids: Vec<Id>,
) -> ApiResult<HashMap<Id, Vec<relationship_types::Model>>> {
    let mut out: HashMap<Id, Vec<relationship_types::Model>> = HashMap::new();
    if group_ids.is_empty() {
        return Ok(out);
    }
    let rows = relationship_types::Entity::find()
        .filter(relationship_types::Column::RelationshipGroupTypeId.is_in(group_ids))
        .order_by_asc(relationship_types::Column::Id)
        .all(&state.db)
        .await?;
    for t in rows {
        out.entry(t.relationship_group_type_id).or_default().push(t);
    }
    Ok(out)
}

/// `$group->types()->findOrFail($id)` of a group type of the account.
async fn relationship_type(
    state: &AppState,
    account_id: Uuid,
    group_id: Id,
    type_id: Id,
) -> ApiResult<relationship_types::Model> {
    let g = account_row::<relationship_group_types::Entity>(
        state,
        relationship_group_types::Column::AccountId,
        account_id,
        group_id,
    )
    .await?;
    relationship_types::Entity::find_by_id(type_id)
        .filter(relationship_types::Column::RelationshipGroupTypeId.eq(g.id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// A currency of the account (`$account->currencies()`) and its pivot row.
async fn account_currency_row(
    state: &AppState,
    account_id: Uuid,
    currency_id: Id,
) -> ApiResult<(account_currency::Model, currencies::Model)> {
    account_currency::Entity::find()
        .filter(account_currency::Column::AccountId.eq(account_id))
        .filter(account_currency::Column::CurrencyId.eq(currency_id))
        .order_by_asc(account_currency::Column::Id)
        .find_also_related(currencies::Entity)
        .one(&state.db)
        .await?
        .and_then(|(row, currency)| currency.map(|c| (row, c)))
        .ok_or_else(ApiError::not_found)
}

// ---------------------------------------------------------------- validation

/// `required|string|max:255`: the trimmed value.
fn required_text(v: &mut Validator, field: &str, value: Option<String>) -> Option<String> {
    let value = clean(value);
    if v.required(field, &value) {
        v.max_len(field, value.as_deref(), 255);
    }
    value
}

/// `nullable|string|max:255`: the trimmed value, empty as null.
fn optional_text(v: &mut Validator, field: &str, value: Option<String>) -> Option<String> {
    let value = clean(value);
    v.max_len(field, value.as_deref(), 255);
    value
}

/// A required text field of a PATCH body that the service always writes:
/// the value sent, else the current one. A seeded row has none (only a
/// translation key), so leaving it out there is a 422.
fn patched_text(v: &mut Validator, field: &str, sent: Option<String>, current: Option<String>) -> Option<String> {
    match sent {
        Some(s) => required_text(v, field, Some(s)),
        None => {
            v.required(field, &current);
            current
        }
    }
}

/// `position`: `integer|min:1`, as the services' `int`.
fn position(v: &mut Validator, value: Option<i64>) -> Option<i32> {
    v.between("position", value, 1, i32::MAX.into());
    value.and_then(|p| i32::try_from(p).ok())
}

/// `minProperties: 1`: an empty PATCH body is a 422 on its first field.
fn require_any(sent: bool, field: &str) -> ApiResult<()> {
    let mut v = Validator::new();
    if !sent {
        v.fail(field, "required", &[]);
    }
    v.finish()
}

#[utoipa::path(
    get,
    path = "/account/emotions",
    operation_id = "listEmotions",
    tag = "Account",
    summary = "List the account's emotions",
    description = "Seeded per account at signup; there is no management UI. Ordered by id.",
    responses((status = 200, description = "All emotions, not paginated.", body = EmotionList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!([])), ("x-services" = json!([])))
)]
pub async fn list_emotions(State(state): State<AppState>, Auth(id): Auth) -> ApiResult<Json<EmotionList>> {
    let rows = account_rows::<emotions::Entity>(
        &state,
        emotions::Column::AccountId,
        id.user.account_id,
        [emotions::Column::Id],
    )
    .await?;
    Ok(Json(EmotionList { data: rows.into_iter().map(Into::into).collect() }))
}

#[utoipa::path(
    get,
    path = "/account/genders",
    operation_id = "listGenders",
    tag = "Account",
    summary = "List the account's genders",
    description = "Ordered by id; the client sorts by the displayed name (X017).",
    responses((status = 200, description = "All genders, not paginated.", body = GenderList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R278"])), ("x-services" = json!([])))
)]
pub async fn list_genders(State(state): State<AppState>, Auth(id): Auth) -> ApiResult<Json<GenderList>> {
    let rows =
        account_rows::<genders::Entity>(&state, genders::Column::AccountId, id.user.account_id, [genders::Column::Id])
            .await?;
    Ok(Json(GenderList { data: rows.into_iter().map(Into::into).collect() }))
}

#[utoipa::path(
    post,
    path = "/account/genders",
    operation_id = "createGender",
    tag = "Account",
    summary = "Add a gender",
    request_body = GenderCreate,
    responses((status = 201, description = "The created gender.", body = Gender), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R279"])), ("x-services" = json!(["CreateGender"])))
)]
pub async fn create_gender(
    State(state): State<AppState>,
    Auth(id): Auth,
    Json(body): Json<GenderCreate>,
) -> ApiResult<(StatusCode, Json<Gender>)> {
    access::administrator(&id)?;
    let mut v = Validator::new();
    let name = required_text(&mut v, "name", body.name);
    v.finish()?;
    let row = CreateGender { account_id: id.user.account_id, author_id: id.user.id, name, name_translation_key: None }
        .execute(&state.db)
        .await?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

#[utoipa::path(
    patch,
    path = "/account/genders/{gender_id}",
    operation_id = "updateGender",
    tag = "Account",
    summary = "Rename a gender",
    params(("gender_id" = i64, Path)),
    request_body = GenderUpdate,
    responses((status = 200, description = "The updated gender.", body = Gender), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R280"])), ("x-services" = json!(["UpdateGender"])))
)]
pub async fn update_gender(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(gender_id): Path<Id>,
    Json(body): Json<GenderUpdate>,
) -> ApiResult<Json<Gender>> {
    access::administrator(&id)?;
    account_row::<genders::Entity>(&state, genders::Column::AccountId, id.user.account_id, gender_id).await?;
    let mut v = Validator::new();
    let name = required_text(&mut v, "name", body.name);
    v.finish()?;
    let row = UpdateGender {
        account_id: id.user.account_id,
        author_id: id.user.id,
        gender_id,
        name: name.unwrap_or_default(),
    }
    .execute(&state.db)
    .await?;
    Ok(Json(row.into()))
}

#[utoipa::path(
    delete,
    path = "/account/genders/{gender_id}",
    operation_id = "deleteGender",
    tag = "Account",
    summary = "Delete a gender",
    description = "Contacts with this gender get `gender_id` null.",
    params(("gender_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R281"])), ("x-services" = json!(["DestroyGender"])))
)]
pub async fn delete_gender(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(gender_id): Path<Id>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    DestroyGender { account_id: id.user.account_id, author_id: id.user.id, gender_id }.execute(&state.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/account/pronouns",
    operation_id = "listPronouns",
    tag = "Account",
    summary = "List the account's pronouns",
    description = "Ordered by id; the client sorts by the displayed name (X017).",
    responses((status = 200, description = "All pronouns, not paginated.", body = PronounList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R282"])), ("x-services" = json!([])))
)]
pub async fn list_pronouns(State(state): State<AppState>, Auth(id): Auth) -> ApiResult<Json<PronounList>> {
    let rows = account_rows::<pronouns::Entity>(
        &state,
        pronouns::Column::AccountId,
        id.user.account_id,
        [pronouns::Column::Id],
    )
    .await?;
    Ok(Json(PronounList { data: rows.into_iter().map(Into::into).collect() }))
}

#[utoipa::path(
    post,
    path = "/account/pronouns",
    operation_id = "createPronoun",
    tag = "Account",
    summary = "Add a pronoun",
    request_body = PronounCreate,
    responses((status = 201, description = "The created pronoun.", body = Pronoun), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R283"])), ("x-services" = json!(["CreatePronoun"])))
)]
pub async fn create_pronoun(
    State(state): State<AppState>,
    Auth(id): Auth,
    Json(body): Json<PronounCreate>,
) -> ApiResult<(StatusCode, Json<Pronoun>)> {
    access::administrator(&id)?;
    let mut v = Validator::new();
    let name = required_text(&mut v, "name", body.name);
    v.finish()?;
    let row = CreatePronoun { account_id: id.user.account_id, author_id: id.user.id, name, name_translation_key: None }
        .execute(&state.db)
        .await?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

#[utoipa::path(
    patch,
    path = "/account/pronouns/{pronoun_id}",
    operation_id = "updatePronoun",
    tag = "Account",
    summary = "Rename a pronoun",
    params(("pronoun_id" = i64, Path)),
    request_body = PronounUpdate,
    responses((status = 200, description = "The updated pronoun.", body = Pronoun), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R284"])), ("x-services" = json!(["UpdatePronoun"])))
)]
pub async fn update_pronoun(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(pronoun_id): Path<Id>,
    Json(body): Json<PronounUpdate>,
) -> ApiResult<Json<Pronoun>> {
    access::administrator(&id)?;
    account_row::<pronouns::Entity>(&state, pronouns::Column::AccountId, id.user.account_id, pronoun_id).await?;
    let mut v = Validator::new();
    let name = required_text(&mut v, "name", body.name);
    v.finish()?;
    let row = UpdatePronoun {
        account_id: id.user.account_id,
        author_id: id.user.id,
        pronoun_id,
        name: name.unwrap_or_default(),
    }
    .execute(&state.db)
    .await?;
    Ok(Json(row.into()))
}

#[utoipa::path(
    delete,
    path = "/account/pronouns/{pronoun_id}",
    operation_id = "deletePronoun",
    tag = "Account",
    summary = "Delete a pronoun",
    description = "Contacts with this pronoun get `pronoun_id` null.",
    params(("pronoun_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R285"])), ("x-services" = json!(["DestroyPronoun"])))
)]
pub async fn delete_pronoun(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(pronoun_id): Path<Id>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    DestroyPronoun { account_id: id.user.account_id, author_id: id.user.id, pronoun_id }.execute(&state.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/account/address-types",
    operation_id = "listAddressTypes",
    tag = "Account",
    summary = "List the account's address types",
    description = "Ordered by id; the client sorts by the displayed name (X017).",
    responses((status = 200, description = "All address types, not paginated.", body = AddressTypeList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R286"])), ("x-services" = json!([])))
)]
pub async fn list_address_types(State(state): State<AppState>, Auth(id): Auth) -> ApiResult<Json<AddressTypeList>> {
    let rows = account_rows::<address_types::Entity>(
        &state,
        address_types::Column::AccountId,
        id.user.account_id,
        [address_types::Column::Id],
    )
    .await?;
    Ok(Json(AddressTypeList { data: rows.into_iter().map(Into::into).collect() }))
}

#[utoipa::path(
    post,
    path = "/account/address-types",
    operation_id = "createAddressType",
    tag = "Account",
    summary = "Add an address type",
    request_body = AddressTypeCreate,
    responses((status = 201, description = "The created address type.", body = AddressType), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R287"])), ("x-services" = json!(["CreateAddressType"])))
)]
pub async fn create_address_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Json(body): Json<AddressTypeCreate>,
) -> ApiResult<(StatusCode, Json<AddressType>)> {
    access::administrator(&id)?;
    let mut v = Validator::new();
    let name = required_text(&mut v, "name", body.name);
    let r#type = optional_text(&mut v, "type", body.r#type);
    v.finish()?;
    let row = CreateAddressType {
        account_id: id.user.account_id,
        author_id: id.user.id,
        name,
        name_translation_key: None,
        r#type,
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

#[utoipa::path(
    patch,
    path = "/account/address-types/{address_type_id}",
    operation_id = "updateAddressType",
    tag = "Account",
    summary = "Rename an address type",
    params(("address_type_id" = i64, Path)),
    request_body = AddressTypeUpdate,
    responses((status = 200, description = "The updated address type.", body = AddressType), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R288"])), ("x-services" = json!(["UpdateAddressType"])))
)]
pub async fn update_address_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(address_type_id): Path<Id>,
    Json(body): Json<AddressTypeUpdate>,
) -> ApiResult<Json<AddressType>> {
    access::administrator(&id)?;
    account_row::<address_types::Entity>(&state, address_types::Column::AccountId, id.user.account_id, address_type_id)
        .await?;
    let mut v = Validator::new();
    let name = required_text(&mut v, "name", body.name);
    v.finish()?;
    let row = UpdateAddressType {
        account_id: id.user.account_id,
        author_id: id.user.id,
        address_type_id,
        name: name.unwrap_or_default(),
    }
    .execute(&state.db)
    .await?;
    Ok(Json(row.into()))
}

#[utoipa::path(
    delete,
    path = "/account/address-types/{address_type_id}",
    operation_id = "deleteAddressType",
    tag = "Account",
    summary = "Delete an address type",
    description = "Addresses of this type get `address_type_id` null.",
    params(("address_type_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R289"])), ("x-services" = json!(["DestroyAddressType"])))
)]
pub async fn delete_address_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(address_type_id): Path<Id>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    DestroyAddressType { account_id: id.user.account_id, author_id: id.user.id, address_type_id }
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/account/pet-categories",
    operation_id = "listPetCategories",
    tag = "Account",
    summary = "List the account's pet categories",
    description = "Ordered by id; the client sorts by the displayed name (X017).",
    responses((status = 200, description = "All pet categories, not paginated.", body = PetCategoryList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R290"])), ("x-services" = json!([])))
)]
pub async fn list_pet_categories(State(state): State<AppState>, Auth(id): Auth) -> ApiResult<Json<PetCategoryList>> {
    let rows = account_rows::<pet_categories::Entity>(
        &state,
        pet_categories::Column::AccountId,
        id.user.account_id,
        [pet_categories::Column::Id],
    )
    .await?;
    Ok(Json(PetCategoryList { data: rows.into_iter().map(Into::into).collect() }))
}

#[utoipa::path(
    post,
    path = "/account/pet-categories",
    operation_id = "createPetCategory",
    tag = "Account",
    summary = "Add a pet category",
    request_body = PetCategoryCreate,
    responses((status = 201, description = "The created pet category.", body = PetCategory), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R291"])), ("x-services" = json!(["CreatePetCategory"])))
)]
pub async fn create_pet_category(
    State(state): State<AppState>,
    Auth(id): Auth,
    Json(body): Json<PetCategoryCreate>,
) -> ApiResult<(StatusCode, Json<PetCategory>)> {
    access::administrator(&id)?;
    let mut v = Validator::new();
    let name = required_text(&mut v, "name", body.name);
    v.finish()?;
    let row =
        CreatePetCategory { account_id: id.user.account_id, author_id: id.user.id, name, name_translation_key: None }
            .execute(&state.db)
            .await?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

#[utoipa::path(
    patch,
    path = "/account/pet-categories/{pet_category_id}",
    operation_id = "updatePetCategory",
    tag = "Account",
    summary = "Rename a pet category",
    params(("pet_category_id" = i64, Path)),
    request_body = PetCategoryUpdate,
    responses((status = 200, description = "The updated pet category.", body = PetCategory), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R292"])), ("x-services" = json!(["UpdatePetCategory"])))
)]
pub async fn update_pet_category(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(pet_category_id): Path<Id>,
    Json(body): Json<PetCategoryUpdate>,
) -> ApiResult<Json<PetCategory>> {
    access::administrator(&id)?;
    account_row::<pet_categories::Entity>(
        &state,
        pet_categories::Column::AccountId,
        id.user.account_id,
        pet_category_id,
    )
    .await?;
    let mut v = Validator::new();
    let name = required_text(&mut v, "name", body.name);
    v.finish()?;
    let row = UpdatePetCategory {
        account_id: id.user.account_id,
        author_id: id.user.id,
        pet_category_id,
        name: name.unwrap_or_default(),
    }
    .execute(&state.db)
    .await?;
    Ok(Json(row.into()))
}

#[utoipa::path(
    delete,
    path = "/account/pet-categories/{pet_category_id}",
    operation_id = "deletePetCategory",
    tag = "Account",
    summary = "Delete a pet category",
    description = "Also deletes the pets in this category (foreign key cascade).",
    params(("pet_category_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R293"])), ("x-services" = json!(["DestroyPetCategory"])))
)]
pub async fn delete_pet_category(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(pet_category_id): Path<Id>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    DestroyPetCategory { account_id: id.user.account_id, author_id: id.user.id, pet_category_id }
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/account/contact-information-types",
    operation_id = "listContactInformationTypes",
    tag = "Account",
    summary = "List the account's contact information types",
    description = "Ordered by id. The settings page groups them by `type` and sorts each group by the displayed name (X017); group labels are static in the client.",
    responses((status = 200, description = "All contact information types, not paginated.", body = ContactInformationTypeList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R294"])), ("x-services" = json!([])))
)]
pub async fn list_contact_information_types(
    State(state): State<AppState>,
    Auth(id): Auth,
) -> ApiResult<Json<ContactInformationTypeList>> {
    let rows = account_rows::<contact_information_types::Entity>(
        &state,
        contact_information_types::Column::AccountId,
        id.user.account_id,
        [contact_information_types::Column::Id],
    )
    .await?;
    Ok(Json(ContactInformationTypeList { data: rows.into_iter().map(Into::into).collect() }))
}

#[utoipa::path(
    post,
    path = "/account/contact-information-types",
    operation_id = "createContactInformationType",
    tag = "Account",
    summary = "Add a contact information type",
    request_body = ContactInformationTypeCreate,
    responses((status = 201, description = "The created type (`can_be_deleted` is true).", body = ContactInformationType), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R295"])), ("x-services" = json!(["CreateContactInformationType"])))
)]
pub async fn create_contact_information_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Json(body): Json<ContactInformationTypeCreate>,
) -> ApiResult<(StatusCode, Json<ContactInformationType>)> {
    access::administrator(&id)?;
    let mut v = Validator::new();
    let name = required_text(&mut v, "name", body.name);
    let r#type = required_text(&mut v, "type", body.r#type);
    let protocol = optional_text(&mut v, "protocol", body.protocol);
    v.finish()?;
    let row = CreateContactInformationType {
        account_id: id.user.account_id,
        author_id: id.user.id,
        r#type: r#type.unwrap_or_default(),
        name,
        name_translation_key: None,
        protocol,
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

#[utoipa::path(
    patch,
    path = "/account/contact-information-types/{contact_information_type_id}",
    operation_id = "updateContactInformationType",
    tag = "Account",
    summary = "Edit a contact information type",
    params(("contact_information_type_id" = i64, Path)),
    request_body = ContactInformationTypeUpdate,
    responses((status = 200, description = "The updated type.", body = ContactInformationType), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R296"])), ("x-services" = json!(["UpdateContactInformationType"])))
)]
pub async fn update_contact_information_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(contact_information_type_id): Path<Id>,
    Json(body): Json<ContactInformationTypeUpdate>,
) -> ApiResult<Json<ContactInformationType>> {
    access::administrator(&id)?;
    let current = account_row::<contact_information_types::Entity>(
        &state,
        contact_information_types::Column::AccountId,
        id.user.account_id,
        contact_information_type_id,
    )
    .await?;
    require_any(body.name.is_some() || body.r#type.is_some() || body.protocol.is_some(), "name")?;
    let mut v = Validator::new();
    let name = patched_text(&mut v, "name", body.name, current.name);
    let r#type = patched_text(&mut v, "type", body.r#type, current.r#type);
    let protocol = match body.protocol {
        Some(p) => optional_text(&mut v, "protocol", p),
        None => current.protocol,
    };
    v.finish()?;
    let row = UpdateContactInformationType {
        account_id: id.user.account_id,
        author_id: id.user.id,
        contact_information_type_id,
        r#type: r#type.unwrap_or_default(),
        name: name.unwrap_or_default(),
        protocol,
    }
    .execute(&state.db)
    .await?;
    Ok(Json(row.into()))
}

#[utoipa::path(
    delete,
    path = "/account/contact-information-types/{contact_information_type_id}",
    operation_id = "deleteContactInformationType",
    tag = "Account",
    summary = "Delete a contact information type",
    description = "Also deletes the contact information of this type (foreign key cascade). A type with `can_be_deleted: false` (email, phone) is a 409.",
    params(("contact_information_type_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 409, description = "State or uniqueness conflict (`conflict`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R297"])), ("x-services" = json!(["DestroyContactInformationType"])))
)]
pub async fn delete_contact_information_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(contact_information_type_id): Path<Id>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    DestroyContactInformationType {
        account_id: id.user.account_id,
        author_id: id.user.id,
        contact_information_type_id,
    }
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/account/call-reason-types",
    operation_id = "listCallReasonTypes",
    tag = "Account",
    summary = "List call reason types with their reasons",
    description = "Types ordered by id (the client sorts by the displayed label, X017); each type's `reasons` ordered by id.",
    responses((status = 200, description = "All call reason types, not paginated.", body = CallReasonTypeList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R243"])), ("x-services" = json!([])))
)]
pub async fn list_call_reason_types(
    State(state): State<AppState>,
    Auth(id): Auth,
) -> ApiResult<Json<CallReasonTypeList>> {
    let types = account_rows::<call_reason_types::Entity>(
        &state,
        call_reason_types::Column::AccountId,
        id.user.account_id,
        [call_reason_types::Column::Id],
    )
    .await?;
    let mut reasons = reasons_by_type(&state, types.iter().map(|t| t.id).collect()).await?;
    let data = types
        .into_iter()
        .map(|t| {
            let r = reasons.remove(&t.id).unwrap_or_default();
            CallReasonType::new(t, r)
        })
        .collect();
    Ok(Json(CallReasonTypeList { data }))
}

#[utoipa::path(
    post,
    path = "/account/call-reason-types",
    operation_id = "createCallReasonType",
    tag = "Account",
    summary = "Add a call reason type",
    request_body = CallReasonTypeCreate,
    responses((status = 201, description = "The created type, with no reasons.", body = CallReasonType), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R244"])), ("x-services" = json!(["CreateCallReasonType"])))
)]
pub async fn create_call_reason_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Json(body): Json<CallReasonTypeCreate>,
) -> ApiResult<(StatusCode, Json<CallReasonType>)> {
    access::administrator(&id)?;
    let mut v = Validator::new();
    let label = required_text(&mut v, "label", body.label);
    v.finish()?;
    let row = CreateCallReasonType {
        account_id: id.user.account_id,
        author_id: id.user.id,
        label,
        label_translation_key: None,
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(CallReasonType::new(row, Vec::new()))))
}

#[utoipa::path(
    patch,
    path = "/account/call-reason-types/{call_reason_type_id}",
    operation_id = "updateCallReasonType",
    tag = "Account",
    summary = "Rename a call reason type",
    params(("call_reason_type_id" = i64, Path)),
    request_body = CallReasonTypeUpdate,
    responses((status = 200, description = "The updated type with its reasons.", body = CallReasonType), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R245"])), ("x-services" = json!(["UpdateCallReasonType"])))
)]
pub async fn update_call_reason_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(call_reason_type_id): Path<Id>,
    Json(body): Json<CallReasonTypeUpdate>,
) -> ApiResult<Json<CallReasonType>> {
    access::administrator(&id)?;
    account_row::<call_reason_types::Entity>(
        &state,
        call_reason_types::Column::AccountId,
        id.user.account_id,
        call_reason_type_id,
    )
    .await?;
    let mut v = Validator::new();
    let label = required_text(&mut v, "label", body.label);
    v.finish()?;
    let row = UpdateCallReasonType {
        account_id: id.user.account_id,
        author_id: id.user.id,
        call_reason_type_id,
        label: label.unwrap_or_default(),
    }
    .execute(&state.db)
    .await?;
    let reasons = reasons_by_type(&state, vec![row.id]).await?.remove(&row.id).unwrap_or_default();
    Ok(Json(CallReasonType::new(row, reasons)))
}

#[utoipa::path(
    delete,
    path = "/account/call-reason-types/{call_reason_type_id}",
    operation_id = "deleteCallReasonType",
    tag = "Account",
    summary = "Delete a call reason type and its reasons",
    description = "Also deletes every call logged with one of its reasons (foreign key cascade).",
    params(("call_reason_type_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R246"])), ("x-services" = json!(["DestroyCallReasonType"])))
)]
pub async fn delete_call_reason_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(call_reason_type_id): Path<Id>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    DestroyCallReasonType { account_id: id.user.account_id, call_reason_type_id, author_id: id.user.id }
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/account/call-reason-types/{call_reason_type_id}/reasons",
    operation_id = "createCallReason",
    tag = "Account",
    summary = "Add a call reason to a type",
    params(("call_reason_type_id" = i64, Path)),
    request_body = CallReasonCreate,
    responses((status = 201, description = "The created reason.", body = CallReason), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R247"])), ("x-services" = json!(["CreateCallReason"])))
)]
pub async fn create_call_reason(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(call_reason_type_id): Path<Id>,
    Json(body): Json<CallReasonCreate>,
) -> ApiResult<(StatusCode, Json<CallReason>)> {
    access::administrator(&id)?;
    account_row::<call_reason_types::Entity>(
        &state,
        call_reason_types::Column::AccountId,
        id.user.account_id,
        call_reason_type_id,
    )
    .await?;
    let mut v = Validator::new();
    let label = required_text(&mut v, "label", body.label);
    v.finish()?;
    let row = CreateCallReason {
        account_id: id.user.account_id,
        author_id: id.user.id,
        call_reason_type_id,
        label,
        label_translation_key: None,
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

#[utoipa::path(
    patch,
    path = "/account/call-reason-types/{call_reason_type_id}/reasons/{call_reason_id}",
    operation_id = "updateCallReason",
    tag = "Account",
    summary = "Rename a call reason",
    params(("call_reason_type_id" = i64, Path), ("call_reason_id" = i64, Path)),
    request_body = CallReasonUpdate,
    responses((status = 200, description = "The updated reason.", body = CallReason), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R248"])), ("x-services" = json!(["UpdateCallReason"])))
)]
pub async fn update_call_reason(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((call_reason_type_id, call_reason_id)): Path<(Id, Id)>,
    Json(body): Json<CallReasonUpdate>,
) -> ApiResult<Json<CallReason>> {
    access::administrator(&id)?;
    call_reason(&state, id.user.account_id, call_reason_type_id, call_reason_id).await?;
    let mut v = Validator::new();
    let label = required_text(&mut v, "label", body.label);
    v.finish()?;
    let row = UpdateCallReason {
        account_id: id.user.account_id,
        author_id: id.user.id,
        call_reason_type_id,
        call_reason_id,
        label: label.unwrap_or_default(),
    }
    .execute(&state.db)
    .await?;
    Ok(Json(row.into()))
}

#[utoipa::path(
    delete,
    path = "/account/call-reason-types/{call_reason_type_id}/reasons/{call_reason_id}",
    operation_id = "deleteCallReason",
    tag = "Account",
    summary = "Delete a call reason",
    description = "Also deletes every call logged with this reason (foreign key cascade).",
    params(("call_reason_type_id" = i64, Path), ("call_reason_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R249"])), ("x-services" = json!(["DestroyCallReason"])))
)]
pub async fn delete_call_reason(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((call_reason_type_id, call_reason_id)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    DestroyCallReason { account_id: id.user.account_id, author_id: id.user.id, call_reason_type_id, call_reason_id }
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/account/gift-occasions",
    operation_id = "listGiftOccasions",
    tag = "Account",
    summary = "List the account's gift occasions",
    responses((status = 200, description = "All gift occasions ordered by `position`, not paginated.", body = GiftOccasionList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R250"])), ("x-services" = json!([])))
)]
pub async fn list_gift_occasions(State(state): State<AppState>, Auth(id): Auth) -> ApiResult<Json<GiftOccasionList>> {
    let rows = account_rows::<gift_occasions::Entity>(
        &state,
        gift_occasions::Column::AccountId,
        id.user.account_id,
        [gift_occasions::Column::Position, gift_occasions::Column::Id],
    )
    .await?;
    Ok(Json(GiftOccasionList { data: rows.into_iter().map(Into::into).collect() }))
}

#[utoipa::path(
    post,
    path = "/account/gift-occasions",
    operation_id = "createGiftOccasion",
    tag = "Account",
    summary = "Add a gift occasion",
    description = "The new occasion goes last.",
    request_body = GiftOccasionCreate,
    responses((status = 201, description = "The created gift occasion.", body = GiftOccasion), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R251"])), ("x-services" = json!(["CreateGiftOccasion"])))
)]
pub async fn create_gift_occasion(
    State(state): State<AppState>,
    Auth(id): Auth,
    Json(body): Json<GiftOccasionCreate>,
) -> ApiResult<(StatusCode, Json<GiftOccasion>)> {
    access::administrator(&id)?;
    let mut v = Validator::new();
    let label = required_text(&mut v, "label", body.label);
    v.finish()?;
    let row =
        CreateGiftOccasion { account_id: id.user.account_id, author_id: id.user.id, label: label.unwrap_or_default() }
            .execute(&state.db)
            .await?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

#[utoipa::path(
    patch,
    path = "/account/gift-occasions/{gift_occasion_id}",
    operation_id = "updateGiftOccasion",
    tag = "Account",
    summary = "Rename or move a gift occasion",
    description = "Changing `position` shifts the siblings in between.",
    params(("gift_occasion_id" = i64, Path)),
    request_body = GiftOccasionUpdate,
    responses((status = 200, description = "The updated gift occasion.", body = GiftOccasion), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R252", "R254"])), ("x-services" = json!(["UpdateGiftOccasion", "UpdateGiftOccasionPosition"])))
)]
pub async fn update_gift_occasion(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(gift_occasion_id): Path<Id>,
    Json(body): Json<GiftOccasionUpdate>,
) -> ApiResult<Json<GiftOccasion>> {
    access::administrator(&id)?;
    let mut row = account_row::<gift_occasions::Entity>(
        &state,
        gift_occasions::Column::AccountId,
        id.user.account_id,
        gift_occasion_id,
    )
    .await?;
    require_any(body.label.is_some() || body.position.is_some(), "label")?;
    let mut v = Validator::new();
    let label = match body.label {
        Some(sent) => required_text(&mut v, "label", Some(sent)),
        None => None,
    };
    let new_position = position(&mut v, body.position);
    v.finish()?;
    let (account_id, author_id) = (id.user.account_id, id.user.id);
    let tx = state.db.begin().await?;
    if let Some(label) = label {
        row = UpdateGiftOccasion { account_id, author_id, gift_occasion_id, label }.execute(&tx).await?;
    }
    if let Some(new_position) = new_position {
        row = UpdateGiftOccasionPosition { account_id, author_id, gift_occasion_id, new_position }.execute(&tx).await?;
    }
    tx.commit().await?;
    Ok(Json(row.into()))
}

#[utoipa::path(
    delete,
    path = "/account/gift-occasions/{gift_occasion_id}",
    operation_id = "deleteGiftOccasion",
    tag = "Account",
    summary = "Delete a gift occasion",
    description = "The occasions after it move up one position.",
    params(("gift_occasion_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R253"])), ("x-services" = json!(["DestroyGiftOccasion"])))
)]
pub async fn delete_gift_occasion(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(gift_occasion_id): Path<Id>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    let tx = state.db.begin().await?;
    DestroyGiftOccasion { account_id: id.user.account_id, gift_occasion_id, author_id: id.user.id }
        .execute(&tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/account/gift-states",
    operation_id = "listGiftStates",
    tag = "Account",
    summary = "List the account's gift states",
    responses((status = 200, description = "All gift states ordered by `position`, not paginated.", body = GiftStateList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R255"])), ("x-services" = json!([])))
)]
pub async fn list_gift_states(State(state): State<AppState>, Auth(id): Auth) -> ApiResult<Json<GiftStateList>> {
    let rows = account_rows::<gift_states::Entity>(
        &state,
        gift_states::Column::AccountId,
        id.user.account_id,
        [gift_states::Column::Position, gift_states::Column::Id],
    )
    .await?;
    Ok(Json(GiftStateList { data: rows.into_iter().map(Into::into).collect() }))
}

#[utoipa::path(
    post,
    path = "/account/gift-states",
    operation_id = "createGiftState",
    tag = "Account",
    summary = "Add a gift state",
    description = "The new state goes last.",
    request_body = GiftStateCreate,
    responses((status = 201, description = "The created gift state.", body = GiftState), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R256"])), ("x-services" = json!(["CreateGiftState"])))
)]
pub async fn create_gift_state(
    State(state): State<AppState>,
    Auth(id): Auth,
    Json(body): Json<GiftStateCreate>,
) -> ApiResult<(StatusCode, Json<GiftState>)> {
    access::administrator(&id)?;
    let mut v = Validator::new();
    let label = required_text(&mut v, "label", body.label);
    v.finish()?;
    let row =
        CreateGiftState { account_id: id.user.account_id, author_id: id.user.id, label: label.unwrap_or_default() }
            .execute(&state.db)
            .await?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

#[utoipa::path(
    patch,
    path = "/account/gift-states/{gift_state_id}",
    operation_id = "updateGiftState",
    tag = "Account",
    summary = "Rename or move a gift state",
    description = "Changing `position` shifts the siblings in between.",
    params(("gift_state_id" = i64, Path)),
    request_body = GiftStateUpdate,
    responses((status = 200, description = "The updated gift state.", body = GiftState), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R257", "R259"])), ("x-services" = json!(["UpdateGiftState", "UpdateGiftStatePosition"])))
)]
pub async fn update_gift_state(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(gift_state_id): Path<Id>,
    Json(body): Json<GiftStateUpdate>,
) -> ApiResult<Json<GiftState>> {
    access::administrator(&id)?;
    let mut row =
        account_row::<gift_states::Entity>(&state, gift_states::Column::AccountId, id.user.account_id, gift_state_id)
            .await?;
    require_any(body.label.is_some() || body.position.is_some(), "label")?;
    let mut v = Validator::new();
    let label = match body.label {
        Some(sent) => required_text(&mut v, "label", Some(sent)),
        None => None,
    };
    let new_position = position(&mut v, body.position);
    v.finish()?;
    let (account_id, author_id) = (id.user.account_id, id.user.id);
    let tx = state.db.begin().await?;
    if let Some(label) = label {
        row = UpdateGiftState { account_id, author_id, gift_state_id, label }.execute(&tx).await?;
    }
    if let Some(new_position) = new_position {
        row = UpdateGiftStatePosition { account_id, author_id, gift_state_id, new_position }.execute(&tx).await?;
    }
    tx.commit().await?;
    Ok(Json(row.into()))
}

#[utoipa::path(
    delete,
    path = "/account/gift-states/{gift_state_id}",
    operation_id = "deleteGiftState",
    tag = "Account",
    summary = "Delete a gift state",
    description = "The states after it move up one position.",
    params(("gift_state_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R258"])), ("x-services" = json!(["DestroyGiftState"])))
)]
pub async fn delete_gift_state(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(gift_state_id): Path<Id>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    let tx = state.db.begin().await?;
    DestroyGiftState { account_id: id.user.account_id, gift_state_id, author_id: id.user.id }.execute(&tx).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/account/relationship-group-types",
    operation_id = "listRelationshipGroupTypes",
    tag = "Account",
    summary = "List relationship group types with their relationship types",
    description = "Group types ordered by id (the client sorts by the displayed name, X017); each group's `types` ordered by id.",
    responses((status = 200, description = "All relationship group types, not paginated.", body = RelationshipGroupTypeList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R236"])), ("x-services" = json!([])))
)]
pub async fn list_relationship_group_types(
    State(state): State<AppState>,
    Auth(id): Auth,
) -> ApiResult<Json<RelationshipGroupTypeList>> {
    let groups = account_rows::<relationship_group_types::Entity>(
        &state,
        relationship_group_types::Column::AccountId,
        id.user.account_id,
        [relationship_group_types::Column::Id],
    )
    .await?;
    let mut types = types_by_group(&state, groups.iter().map(|g| g.id).collect()).await?;
    let data = groups
        .into_iter()
        .map(|g| {
            let t = types.remove(&g.id).unwrap_or_default();
            RelationshipGroupType::new(g, t)
        })
        .collect();
    Ok(Json(RelationshipGroupTypeList { data }))
}

#[utoipa::path(
    post,
    path = "/account/relationship-group-types",
    operation_id = "createRelationshipGroupType",
    tag = "Account",
    summary = "Add a relationship group type",
    request_body = RelationshipGroupTypeCreate,
    responses((status = 201, description = "The created group type (`can_be_deleted` true, no types).", body = RelationshipGroupType), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R237"])), ("x-services" = json!(["CreateRelationshipGroupType"])))
)]
pub async fn create_relationship_group_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Json(body): Json<RelationshipGroupTypeCreate>,
) -> ApiResult<(StatusCode, Json<RelationshipGroupType>)> {
    access::administrator(&id)?;
    let mut v = Validator::new();
    let name = required_text(&mut v, "name", body.name);
    v.finish()?;
    let row = CreateRelationshipGroupType {
        account_id: id.user.account_id,
        author_id: id.user.id,
        name,
        name_translation_key: None,
        r#type: None,
        can_be_deleted: true,
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(RelationshipGroupType::new(row, Vec::new()))))
}

#[utoipa::path(
    patch,
    path = "/account/relationship-group-types/{relationship_group_type_id}",
    operation_id = "updateRelationshipGroupType",
    tag = "Account",
    summary = "Rename a relationship group type",
    params(("relationship_group_type_id" = i64, Path)),
    request_body = RelationshipGroupTypeUpdate,
    responses((status = 200, description = "The updated group type with its types.", body = RelationshipGroupType), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R238"])), ("x-services" = json!(["UpdateRelationshipGroupType"])))
)]
pub async fn update_relationship_group_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(relationship_group_type_id): Path<Id>,
    Json(body): Json<RelationshipGroupTypeUpdate>,
) -> ApiResult<Json<RelationshipGroupType>> {
    access::administrator(&id)?;
    account_row::<relationship_group_types::Entity>(
        &state,
        relationship_group_types::Column::AccountId,
        id.user.account_id,
        relationship_group_type_id,
    )
    .await?;
    let mut v = Validator::new();
    let name = required_text(&mut v, "name", body.name);
    v.finish()?;
    let row = UpdateRelationshipGroupType {
        account_id: id.user.account_id,
        author_id: id.user.id,
        relationship_group_type_id,
        name: name.unwrap_or_default(),
    }
    .execute(&state.db)
    .await?;
    let types = types_by_group(&state, vec![row.id]).await?.remove(&row.id).unwrap_or_default();
    Ok(Json(RelationshipGroupType::new(row, types)))
}

#[utoipa::path(
    delete,
    path = "/account/relationship-group-types/{relationship_group_type_id}",
    operation_id = "deleteRelationshipGroupType",
    tag = "Account",
    summary = "Delete a relationship group type",
    description = "Also deletes its relationship types and every relationship using them (foreign key cascade). A group with `can_be_deleted: false` is a 409.",
    params(("relationship_group_type_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 409, description = "State or uniqueness conflict (`conflict`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R239"])), ("x-services" = json!(["DestroyRelationshipGroupType"])))
)]
pub async fn delete_relationship_group_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(relationship_group_type_id): Path<Id>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    DestroyRelationshipGroupType { account_id: id.user.account_id, relationship_group_type_id, author_id: id.user.id }
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/account/relationship-group-types/{relationship_group_type_id}/relationship-types",
    operation_id = "createRelationshipType",
    tag = "Account",
    summary = "Add a relationship type to a group",
    params(("relationship_group_type_id" = i64, Path)),
    request_body = RelationshipTypeCreate,
    responses((status = 201, description = "The created relationship type (`can_be_deleted` true).", body = RelationshipType), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R240"])), ("x-services" = json!(["CreateRelationshipType"])))
)]
pub async fn create_relationship_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(relationship_group_type_id): Path<Id>,
    Json(body): Json<RelationshipTypeCreate>,
) -> ApiResult<(StatusCode, Json<RelationshipType>)> {
    access::administrator(&id)?;
    account_row::<relationship_group_types::Entity>(
        &state,
        relationship_group_types::Column::AccountId,
        id.user.account_id,
        relationship_group_type_id,
    )
    .await?;
    let mut v = Validator::new();
    let name = required_text(&mut v, "name", body.name);
    let name_reverse_relationship = required_text(&mut v, "name_reverse_relationship", body.name_reverse_relationship);
    v.finish()?;
    let row = CreateRelationshipType {
        account_id: id.user.account_id,
        author_id: id.user.id,
        relationship_group_type_id,
        name: name.unwrap_or_default(),
        name_reverse_relationship: name_reverse_relationship.unwrap_or_default(),
        can_be_deleted: true,
        r#type: None,
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

#[utoipa::path(
    patch,
    path = "/account/relationship-group-types/{relationship_group_type_id}/relationship-types/{relationship_type_id}",
    operation_id = "updateRelationshipType",
    tag = "Account",
    summary = "Rename a relationship type",
    params(("relationship_group_type_id" = i64, Path), ("relationship_type_id" = i64, Path)),
    request_body = RelationshipTypeUpdate,
    responses((status = 200, description = "The updated relationship type.", body = RelationshipType), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R241"])), ("x-services" = json!(["UpdateRelationshipType"])))
)]
pub async fn update_relationship_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((relationship_group_type_id, relationship_type_id)): Path<(Id, Id)>,
    Json(body): Json<RelationshipTypeUpdate>,
) -> ApiResult<Json<RelationshipType>> {
    access::administrator(&id)?;
    let current =
        relationship_type(&state, id.user.account_id, relationship_group_type_id, relationship_type_id).await?;
    require_any(body.name.is_some() || body.name_reverse_relationship.is_some(), "name")?;
    let mut v = Validator::new();
    let name = patched_text(&mut v, "name", body.name, current.name);
    let name_reverse_relationship = patched_text(
        &mut v,
        "name_reverse_relationship",
        body.name_reverse_relationship,
        current.name_reverse_relationship,
    );
    v.finish()?;
    let row = UpdateRelationshipType {
        account_id: id.user.account_id,
        author_id: id.user.id,
        relationship_group_type_id,
        relationship_type_id,
        name: name.unwrap_or_default(),
        name_reverse_relationship: name_reverse_relationship.unwrap_or_default(),
    }
    .execute(&state.db)
    .await?;
    Ok(Json(row.into()))
}

#[utoipa::path(
    delete,
    path = "/account/relationship-group-types/{relationship_group_type_id}/relationship-types/{relationship_type_id}",
    operation_id = "deleteRelationshipType",
    tag = "Account",
    summary = "Delete a relationship type",
    description = "Also deletes every relationship of this type (foreign key cascade). A type with `can_be_deleted: false` is a 409.",
    params(("relationship_group_type_id" = i64, Path), ("relationship_type_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 409, description = "State or uniqueness conflict (`conflict`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R242"])), ("x-services" = json!(["DestroyRelationshipType"])))
)]
pub async fn delete_relationship_type(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((relationship_group_type_id, relationship_type_id)): Path<(Id, Id)>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    DestroyRelationshipType {
        account_id: id.user.account_id,
        author_id: id.user.id,
        relationship_group_type_id,
        relationship_type_id,
    }
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/account/religions",
    operation_id = "listReligions",
    tag = "Account",
    summary = "List the account's religions",
    responses((status = 200, description = "All religions ordered by `position`, not paginated.", body = ReligionList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R319"])), ("x-services" = json!([])))
)]
pub async fn list_religions(State(state): State<AppState>, Auth(id): Auth) -> ApiResult<Json<ReligionList>> {
    let rows = account_rows::<religions::Entity>(
        &state,
        religions::Column::AccountId,
        id.user.account_id,
        [religions::Column::Position, religions::Column::Id],
    )
    .await?;
    Ok(Json(ReligionList { data: rows.into_iter().map(Into::into).collect() }))
}

#[utoipa::path(
    post,
    path = "/account/religions",
    operation_id = "createReligion",
    tag = "Account",
    summary = "Add a religion",
    description = "The new religion goes last.",
    request_body = ReligionCreate,
    responses((status = 201, description = "The created religion.", body = Religion), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R320"])), ("x-services" = json!(["CreateReligion"])))
)]
pub async fn create_religion(
    State(state): State<AppState>,
    Auth(id): Auth,
    Json(body): Json<ReligionCreate>,
) -> ApiResult<(StatusCode, Json<Religion>)> {
    access::administrator(&id)?;
    let mut v = Validator::new();
    let name = required_text(&mut v, "name", body.name);
    v.finish()?;
    let row = CreateReligion { account_id: id.user.account_id, author_id: id.user.id, name: name.unwrap_or_default() }
        .execute(&state.db)
        .await?;
    Ok((StatusCode::CREATED, Json(row.into())))
}

#[utoipa::path(
    patch,
    path = "/account/religions/{religion_id}",
    operation_id = "updateReligion",
    tag = "Account",
    summary = "Rename or move a religion",
    description = "Changing `position` shifts the siblings in between.",
    params(("religion_id" = i64, Path)),
    request_body = ReligionUpdate,
    responses((status = 200, description = "The updated religion.", body = Religion), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R321", "R323"])), ("x-services" = json!(["UpdateReligion", "UpdateReligionPosition"])))
)]
pub async fn update_religion(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(religion_id): Path<Id>,
    Json(body): Json<ReligionUpdate>,
) -> ApiResult<Json<Religion>> {
    access::administrator(&id)?;
    let mut row =
        account_row::<religions::Entity>(&state, religions::Column::AccountId, id.user.account_id, religion_id).await?;
    require_any(body.name.is_some() || body.position.is_some(), "name")?;
    let mut v = Validator::new();
    let name = match body.name {
        Some(sent) => required_text(&mut v, "name", Some(sent)),
        None => None,
    };
    let new_position = position(&mut v, body.position);
    v.finish()?;
    let (account_id, author_id) = (id.user.account_id, id.user.id);
    let tx = state.db.begin().await?;
    if let Some(name) = name {
        row = UpdateReligion { account_id, author_id, religion_id, name }.execute(&tx).await?;
    }
    if let Some(new_position) = new_position {
        row = UpdateReligionPosition { account_id, author_id, religion_id, new_position }.execute(&tx).await?;
    }
    tx.commit().await?;
    Ok(Json(row.into()))
}

#[utoipa::path(
    delete,
    path = "/account/religions/{religion_id}",
    operation_id = "deleteReligion",
    tag = "Account",
    summary = "Delete a religion",
    description = "The religions after it move up one position; contacts with it get `religion_id` null.",
    params(("religion_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R322"])), ("x-services" = json!(["DestroyReligion"])))
)]
pub async fn delete_religion(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(religion_id): Path<Id>,
) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    let tx = state.db.begin().await?;
    DestroyReligion { account_id: id.user.account_id, religion_id, author_id: id.user.id }.execute(&tx).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListAccountCurrenciesQuery {
    pub active: Option<bool>,
}

#[utoipa::path(
    get,
    path = "/account/currencies",
    operation_id = "listAccountCurrencies",
    tag = "Account",
    summary = "List all currencies with their state in the account",
    description = "Ordered by `code`. `active=true` gives the currencies offered in money fields (loans).",
    params(ListAccountCurrenciesQuery),
    responses((status = 200, description = "All currencies, not paginated.", body = AccountCurrencyList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:member")), ("x-inventory" = json!(["R315", "R327"])), ("x-services" = json!([])))
)]
pub async fn list_account_currencies(
    State(state): State<AppState>,
    Auth(id): Auth,
    Query(query): Query<ListAccountCurrenciesQuery>,
) -> ApiResult<Json<AccountCurrencyList>> {
    let mut select =
        account_currency::Entity::find().filter(account_currency::Column::AccountId.eq(id.user.account_id));
    if let Some(active) = query.active {
        select = select.filter(account_currency::Column::Active.eq(active));
    }
    let rows = select.find_also_related(currencies::Entity).all(&state.db).await?;
    let mut data: Vec<AccountCurrency> =
        rows.into_iter().filter_map(|(row, c)| c.map(|c| AccountCurrency::new(c, row.active))).collect();
    data.sort_by(|a, b| a.code.cmp(&b.code).then(a.id.cmp(&b.id)));
    Ok(Json(AccountCurrencyList { data }))
}

#[utoipa::path(
    post,
    path = "/account/currencies/enable-all",
    operation_id = "enableAllAccountCurrencies",
    tag = "Account",
    summary = "Activate every currency in the account",
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R317"])), ("x-services" = json!(["EnableAllCurrencies"])))
)]
pub async fn enable_all_account_currencies(State(state): State<AppState>, Auth(id): Auth) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    EnableAllCurrencies { account_id: id.user.account_id, author_id: id.user.id }.execute(&state.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/account/currencies/disable-all",
    operation_id = "disableAllAccountCurrencies",
    tag = "Account",
    summary = "Deactivate every currency in the account",
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R318"])), ("x-services" = json!(["DisableAllCurrencies"])))
)]
pub async fn disable_all_account_currencies(State(state): State<AppState>, Auth(id): Auth) -> ApiResult<StatusCode> {
    access::administrator(&id)?;
    DisableAllCurrencies { account_id: id.user.account_id, author_id: id.user.id }.execute(&state.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    patch,
    path = "/account/currencies/{currency_id}",
    operation_id = "updateAccountCurrency",
    tag = "Account",
    summary = "Activate or deactivate one currency",
    description = "Sets `active` to the value sent (today's endpoint flipped it).",
    params(("currency_id" = i64, Path)),
    request_body = AccountCurrencyUpdate,
    responses((status = 200, description = "The currency with its new state.", body = AccountCurrency), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("account:admin")), ("x-inventory" = json!(["R316"])), ("x-services" = json!(["ToggleCurrency"])))
)]
pub async fn update_account_currency(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(currency_id): Path<Id>,
    Json(body): Json<AccountCurrencyUpdate>,
) -> ApiResult<Json<AccountCurrency>> {
    access::administrator(&id)?;
    let (row, _) = account_currency_row(&state, id.user.account_id, currency_id).await?;
    let mut v = Validator::new();
    v.required("active", &body.active);
    v.finish()?;
    if body.active != Some(row.active) {
        ToggleCurrency { account_id: id.user.account_id, author_id: id.user.id, currency_id }
            .execute(&state.db)
            .await?;
    }
    let (row, currency) = account_currency_row(&state, id.user.account_id, currency_id).await?;
    Ok(Json(AccountCurrency::new(currency, row.active)))
}

/// The operations of this module.
pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_emotions))
        .routes(routes!(list_genders, create_gender))
        .routes(routes!(update_gender, delete_gender))
        .routes(routes!(list_pronouns, create_pronoun))
        .routes(routes!(update_pronoun, delete_pronoun))
        .routes(routes!(list_address_types, create_address_type))
        .routes(routes!(update_address_type, delete_address_type))
        .routes(routes!(list_pet_categories, create_pet_category))
        .routes(routes!(update_pet_category, delete_pet_category))
        .routes(routes!(list_contact_information_types, create_contact_information_type))
        .routes(routes!(update_contact_information_type, delete_contact_information_type))
        .routes(routes!(list_call_reason_types, create_call_reason_type))
        .routes(routes!(update_call_reason_type, delete_call_reason_type))
        .routes(routes!(create_call_reason))
        .routes(routes!(update_call_reason, delete_call_reason))
        .routes(routes!(list_gift_occasions, create_gift_occasion))
        .routes(routes!(update_gift_occasion, delete_gift_occasion))
        .routes(routes!(list_gift_states, create_gift_state))
        .routes(routes!(update_gift_state, delete_gift_state))
        .routes(routes!(list_relationship_group_types, create_relationship_group_type))
        .routes(routes!(update_relationship_group_type, delete_relationship_group_type))
        .routes(routes!(create_relationship_type))
        .routes(routes!(update_relationship_type, delete_relationship_type))
        .routes(routes!(list_religions, create_religion))
        .routes(routes!(update_religion, delete_religion))
        .routes(routes!(list_account_currencies))
        .routes(routes!(enable_all_account_currencies))
        .routes(routes!(disable_all_account_currencies))
        .routes(routes!(update_account_currency))
}

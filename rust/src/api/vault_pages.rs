//! `/api/v1` operations: the vault dashboard, feed, reminders, tasks, calendar, reports, life
//! metrics, files, companies and search.

use std::collections::{HashMap, HashSet};

use super::base::Emotion;
use super::contact_modules_a::Address;
use super::contact_modules_b::{LifeEventsModule, MoodTrackingEvent, life_events_module};
use super::contact_page::ModuleContext;
use super::contacts::{FeedItem, FeedItemList};
use super::journals::PostSummary;
use super::paging::{PageQuery, PaginationMeta, paginate};
use super::personalize::AddressType;
use super::schemas::{ContactSummary, UserSummary};
use super::vault_settings::{ContactImportantDateType, MoodTrackingParameter};
use super::views::{ContactCard, ContactCardGroup, age};
use crate::db::id::Id;
use crate::db::timestamp::Timestamp;
use crate::db::uuid::Uuid;
use crate::domains::contact::manage_documents::DestroyFile;
use crate::domains::vault::manage_companies::CreateCompany;
use crate::domains::vault::manage_life_metrics::{
    CreateLifeMetric, DestroyLifeMetric, IncrementLifeMetric, UpdateLifeMetric,
};
use crate::entities::{
    address_types, addresses, companies, contact_address, contact_feed_items, contact_important_date_types,
    contact_important_dates, contact_life_metric, contact_reminder_scheduled, contact_reminders, contact_tasks,
    contact_vault_user, contacts, emotions, files, groups, journals, life_metrics, mood_tracking_events,
    mood_tracking_parameters, notes, posts, user_notification_channels, user_vault, users,
};
use crate::error::{ApiError, ApiResult};
use crate::http::access;
use crate::http::auth::Auth;
use crate::http::files::{Variant, serve};
use crate::http::json::Json;
use crate::http::state::AppState;
use crate::validate::{Validator, clean};
use axum::extract::Path;
use axum::extract::Query;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::http::StatusCode;
use axum::response::Response;
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Utc};
use chrono_tz::Tz;
use sea_orm::sea_query::{Expr, ExprTrait, Func, IntoCondition, NullOrdering};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, EntityTrait, Order, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect,
    TransactionTrait,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

#[derive(Serialize, ToSchema)]
pub struct VaultDashboard {
    pub default_activity_tab: String,
    /// The current user's own contact in the vault (`Vault.user_contact_id`):
    /// the mood form and the life events module act on it, and the life
    /// events form shows it as the first participant.
    pub user_contact: ContactSummary,
    /// Contacts the current user marked favorite in this vault.
    pub favorites: Vec<ContactSummary>,
    /// The 5 contacts with the latest `last_updated_at`.
    pub last_updated_contacts: Vec<ContactSummary>,
    /// Untriggered reminders of the vault's contacts scheduled up to 30 days
    /// from now (past untriggered ones included), by `scheduled_at`, one
    /// per reminder.
    pub upcoming_reminders: Vec<UpcomingReminder>,
    /// Uncompleted tasks of the vault's contacts due within 30 days
    /// (overdue included) or without a due date, by `due_at` (no date
    /// first). Completing one is updateContactTask.
    pub due_tasks: Vec<VaultTask>,
    /// For the mood form, by `position`. The form posts createContactMoodTrackingEvent on `Vault.user_contact_id`.
    pub mood_tracking_parameters: Vec<MoodTrackingParameter>,
    /// Today in the user's timezone (default date of the mood form).
    pub current_date: NaiveDate,
    /// The life events module of the user's own contact in the vault.
    pub life_events: LifeEventsModule,
    /// The current year's life metrics, as listVaultLifeMetrics.
    pub life_metrics: Vec<LifeMetric>,
}

/// One scheduled occurrence of a contact reminder.
#[derive(Serialize, ToSchema)]
pub struct UpcomingReminder {
    #[schema(value_type = i64)]
    pub contact_reminder_id: Id,
    pub label: String,
    #[schema(value_type = String, format = DateTime)]
    pub scheduled_at: Timestamp,
    pub contact: ContactSummary,
}

#[derive(Serialize, ToSchema)]
pub struct VaultReminderList {
    pub data: Vec<VaultReminderListDataItem>,
}

/// A contact task shown outside the contact page, with its contact.
#[derive(Serialize, ToSchema)]
pub struct VaultTask {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub contact_id: Uuid,
    /// Null when the author was deleted.
    #[schema(value_type = Option<uuid::Uuid>)]
    pub author_id: Option<Uuid>,
    pub author_name: String,
    pub label: String,
    /// Markdown
    pub description: Option<String>,
    pub completed: bool,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub completed_at: Option<Timestamp>,
    pub due_at: Option<NaiveDate>,
    /// Computed - `due_at` (midnight UTC) is in the past, so a task due today is late; false without `due_at`.
    pub is_late: bool,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
    pub contact: ContactSummary,
}

#[derive(Serialize, ToSchema)]
pub struct VaultTaskList {
    pub data: Vec<VaultTaskListDataItem>,
}

#[derive(Serialize, ToSchema)]
pub struct CalendarMonth {
    pub year: i64,
    pub month: i64,
    /// Weeks from the Monday on or before the 1st to the Sunday on or
    /// after the last day; each week has 7 days.
    pub weeks: Vec<Vec<CalendarDay>>,
}

#[derive(Serialize, ToSchema)]
pub struct CalendarDay {
    pub date: NaiveDate,
    /// Computed in the user's timezone.
    pub is_today: bool,
    /// False for the days of the previous/next month that fill the first/last week.
    pub is_in_month: bool,
    /// Important dates of the vault's contacts on this day and month (any
    /// year), at most one per contact.
    pub important_dates: Vec<CalendarImportantDate>,
    /// Mood events of the user's own contact rated on this day.
    pub mood_tracking_events: Vec<MoodTrackingEvent>,
    /// Posts of the vault's journals written on this day.
    pub posts: Vec<PostSummary>,
}

#[derive(Serialize, ToSchema)]
pub struct CalendarImportantDate {
    pub day: Option<i64>,
    pub month: Option<i64>,
    pub year: Option<i64>,
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub contact_id: Uuid,
    pub label: String,
    /// The vault's date type (birthdate, deceased date, …), if any.
    pub contact_important_date_type: Option<ContactImportantDateType>,
    /// Computed (`ImportantDateHelper::getAge`): whole years since a full
    /// date, or the current year minus `year` for a year-only date; null
    /// for a day-and-month date.
    pub age: Option<i64>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
    pub contact: ContactCard,
}

#[derive(Serialize, ToSchema)]
pub struct AddressReport {
    pub cities: Vec<AddressReportCity>,
    pub countries: Vec<AddressReportCountry>,
}

#[derive(Serialize, ToSchema)]
pub struct AddressPlaceReport {
    /// The requested city or country.
    pub name: String,
    pub addresses: Vec<AddressPlaceReportAddresse>,
    /// `WikipediaHelper::getInformation` of the place, asked by the server
    /// in the request's language; empty fields when Wikipedia can't be
    /// reached (Q1).
    pub wikipedia: crate::wikipedia::WikipediaInfo,
}

#[derive(Serialize, ToSchema)]
pub struct MoodTrackingReport {
    pub year: i64,
    pub months: Vec<MoodTrackingReportMonth>,
}

#[derive(Serialize, ToSchema)]
pub struct ImportantDateReport {
    pub months: Vec<ImportantDateReportMonth>,
}

/// A vault life metric with the counts of the current user's own contact
/// (`contact_life_metric` rows; an event's time is the row's `created_at`).
#[derive(Serialize, ToSchema)]
pub struct LifeMetric {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub vault_id: Uuid,
    pub label: String,
    /// Computed; events in the current week, month and year.
    pub stats: LifeMetricStats,
    /// Computed; years with at least one event, descending.
    pub years: Vec<i64>,
    /// Year that `months` covers.
    pub year: i64,
    /// Computed; events per month of `year`.
    pub months: Vec<LifeMetricMonth>,
    /// Computed; the largest `months[].events` (graph scale).
    pub max_number_of_events: i64,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct LifeMetricList {
    pub data: Vec<LifeMetric>,
}

#[derive(Deserialize, ToSchema)]
pub struct LifeMetricCreate {
    pub label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct LifeMetricUpdate {
    pub label: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct VaultFile {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub uuid: String,
    pub name: String,
    pub mime_type: String,
    /// Bytes.
    pub size: i64,
    pub r#type: String,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    /// The contact the file belongs to (photo, document or avatar), else null.
    pub contact: Option<ContactSummary>,
}

#[derive(Serialize, ToSchema)]
pub struct VaultFileList {
    pub data: Vec<VaultFile>,
    pub meta: PaginationMeta,
    /// Computed; files in the vault by type, ignoring `type`.
    pub counts: VaultFileListCounts,
}

#[derive(Serialize, ToSchema)]
pub struct Company {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub vault_id: Uuid,
    pub name: String,
    pub r#type: Option<String>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct CompanyList {
    pub data: Vec<CompanyListDataItem>,
}

#[derive(Deserialize, ToSchema)]
pub struct CompanyCreate {
    pub name: Option<String>,
    pub r#type: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct SearchResults {
    pub contacts: Vec<ContactSummary>,
    pub notes: Vec<SearchResultsNote>,
    pub groups: Vec<SearchResultsGroup>,
}

#[derive(Serialize, ToSchema)]
pub struct VaultReminderListDataItem {
    pub year: i64,
    pub month: i64,
    /// By `scheduled_at`.
    pub reminders: Vec<UpcomingReminder>,
}

#[derive(Serialize, ToSchema)]
pub struct VaultTaskListDataItem {
    pub contact: ContactSummary,
    pub tasks: Vec<VaultTask>,
}

#[derive(Serialize, ToSchema)]
pub struct AddressReportCity {
    /// The stored spelling of the first address found.
    pub city: String,
    /// Computed; contacts with an address in this city.
    pub contacts_count: i64,
}

#[derive(Serialize, ToSchema)]
pub struct AddressReportCountry {
    /// The stored spelling of the first address found.
    pub country: String,
    /// Computed; contacts with an address in this country.
    pub contacts_count: i64,
}

#[derive(Serialize, ToSchema)]
pub struct AddressPlaceReportAddresse {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub vault_id: Uuid,
    /// One of the account's address types.
    pub address_type: Option<AddressType>,
    pub line_1: Option<String>,
    pub line_2: Option<String>,
    pub city: Option<String>,
    pub province: Option<String>,
    pub postal_code: Option<String>,
    /// Free text
    pub country: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
    pub contacts: Vec<ContactCard>,
}

#[derive(Serialize, ToSchema)]
pub struct MoodTrackingReportMonth {
    pub month: i64,
    /// Every day of the month.
    pub days: Vec<MoodTrackingReportMonthDay>,
}

#[derive(Serialize, ToSchema)]
pub struct ImportantDateReportMonth {
    pub year: i64,
    pub month: i64,
    pub important_dates: Vec<ImportantDateReportMonthImportantDate>,
}

/// Computed; events in the current week, month and year.
#[derive(Serialize, ToSchema)]
pub struct LifeMetricStats {
    pub weekly_events: i64,
    pub monthly_events: i64,
    pub yearly_events: i64,
}

#[derive(Serialize, ToSchema)]
pub struct LifeMetricMonth {
    pub month: i64,
    pub events: i64,
}

/// Computed; files in the vault by type, ignoring `type`.
#[derive(Serialize, ToSchema)]
pub struct VaultFileListCounts {
    pub all: i64,
    pub photo: i64,
    pub document: i64,
    pub avatar: i64,
}

#[derive(Serialize, ToSchema)]
pub struct CompanyListDataItem {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub vault_id: Uuid,
    pub name: String,
    pub r#type: Option<String>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
    /// Contacts whose `company_id` is this company.
    pub contacts: Vec<ContactSummary>,
}

#[derive(Serialize, ToSchema)]
pub struct SearchResultsNote {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub contact_id: Uuid,
    pub title: Option<String>,
    /// Markdown
    pub body: String,
    /// Emotions come from `listEmotions`.
    pub emotion: Option<Emotion>,
    /// Null when the author was deleted.
    pub author: Option<UserSummary>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
    pub contact: ContactSummary,
}

#[derive(Serialize, ToSchema)]
pub struct SearchResultsGroup {
    #[schema(value_type = i64)]
    pub id: Id,
    pub name: String,
}

#[derive(Serialize, ToSchema)]
pub struct MoodTrackingReportMonthDay {
    pub day: i64,
    /// The latest event rated that day, if any.
    pub mood_tracking_event: Option<MoodTrackingReportMonthDayMoodTrackingEvent>,
}

#[derive(Serialize, ToSchema)]
pub struct ImportantDateReportMonthImportantDate {
    pub day: Option<i64>,
    pub month: Option<i64>,
    pub year: Option<i64>,
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub contact_id: Uuid,
    pub label: String,
    /// The vault's date type (birthdate, deceased date, …), if any.
    pub contact_important_date_type: Option<ContactImportantDateType>,
    /// Computed (`ImportantDateHelper::getAge`): whole years since a full
    /// date, or the current year minus `year` for a year-only date; null
    /// for a day-and-month date.
    pub age: Option<i64>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
    pub contact: ContactCard,
}

impl From<CalendarImportantDate> for ImportantDateReportMonthImportantDate {
    fn from(d: CalendarImportantDate) -> Self {
        ImportantDateReportMonthImportantDate {
            day: d.day,
            month: d.month,
            year: d.year,
            id: d.id,
            contact_id: d.contact_id,
            label: d.label,
            contact_important_date_type: d.contact_important_date_type,
            age: d.age,
            created_at: d.created_at,
            updated_at: d.updated_at,
            contact: d.contact,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct MoodTrackingReportMonthDayMoodTrackingEvent {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = i64)]
    pub mood_tracking_parameter_id: Id,
    /// The parameter's Tailwind class.
    pub hex_color: String,
}

// ---------------------------------------------------------------- helpers

/// `Contact::class`, as `fileable_type`.
const CONTACT_MORPH: &str = "App\\Models\\Contact";

fn ts(t: Option<Timestamp>) -> Timestamp {
    t.unwrap_or_else(crate::db::now)
}

/// `Carbon::now()` (UTC).
fn now() -> NaiveDateTime {
    crate::db::now().0
}

/// `Carbon::now($user->timezone)`'s date; UTC when the timezone is unset or unknown.
fn user_today(user: &users::Model) -> NaiveDate {
    let tz = user.timezone.as_deref().and_then(|t| t.parse::<Tz>().ok()).unwrap_or(Tz::UTC);
    Utc::now().with_timezone(&tz).date_naive()
}

fn midnight(d: NaiveDate) -> Timestamp {
    Timestamp(d.and_time(NaiveTime::MIN))
}

/// The page query of an endpoint whose generated query has signed numbers.
fn page_query(page: Option<i64>, per_page: Option<i64>) -> PageQuery {
    PageQuery {
        page: page.map(|p| Ord::max(p, 1).unsigned_abs()),
        per_page: per_page.map(|p| Ord::max(p, 1).unsigned_abs()),
    }
}

/// The year and month `offset` months after the month of `date`.
fn month_after(date: NaiveDate, offset: i32) -> (i32, u32) {
    let index = date.year() * 12 + date.month0() as i32 + offset;
    (index.div_euclid(12), index.rem_euclid(12) as u32 + 1)
}

fn last_day_of_month(year: i32, month: u32) -> NaiveDate {
    let (y, m) = month_after(NaiveDate::from_ymd_opt(year, month, 1).expect("a valid month"), 1);
    NaiveDate::from_ymd_opt(y, m, 1).expect("a valid month") - Duration::days(1)
}

/// A second hover card for a contact that appears twice in a response.
fn copy_card(c: &ContactCard) -> ContactCard {
    ContactCard {
        id: c.id,
        vault_id: c.vault_id,
        first_name: c.first_name.clone(),
        middle_name: c.middle_name.clone(),
        last_name: c.last_name.clone(),
        nickname: c.nickname.clone(),
        maiden_name: c.maiden_name.clone(),
        prefix: c.prefix.clone(),
        suffix: c.suffix.clone(),
        avatar_file_id: c.avatar_file_id,
        listed: c.listed,
        age: c.age,
        groups: c.groups.iter().map(|g| ContactCardGroup { id: g.id, name: g.name.clone() }).collect(),
    }
}

/// The hover cards of `contacts`, by contact id.
async fn cards_by_id<C: ConnectionTrait>(
    db: &C,
    contacts: Vec<contacts::Model>,
) -> ApiResult<HashMap<Uuid, ContactCard>> {
    let mut seen = HashSet::new();
    let unique: Vec<contacts::Model> = contacts.into_iter().filter(|c| seen.insert(c.id)).collect();
    Ok(ContactCard::load_many(db, unique).await?.into_iter().map(|c| (c.id, c)).collect())
}

/// Rows of `E` whose `column` is one of `ids`.
async fn rows_in<E: EntityTrait, C: ConnectionTrait, V: Into<sea_orm::Value>>(
    db: &C,
    column: E::Column,
    ids: Vec<V>,
) -> ApiResult<Vec<E::Model>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(E::find().filter(column.is_in(ids)).all(db).await?)
}

fn by_id<M, K: std::hash::Hash + Eq>(rows: Vec<M>, key: impl Fn(&M) -> K) -> HashMap<K, M> {
    rows.into_iter().map(|r| (key(&r), r)).collect()
}

/// The vault's contacts (`$vault->contacts`: soft-deleted ones excluded), by id.
async fn vault_contacts<C: ConnectionTrait>(db: &C, vault_id: Uuid) -> ApiResult<HashMap<Uuid, contacts::Model>> {
    Ok(contacts::Entity::live()
        .filter(contacts::Column::VaultId.eq(vault_id))
        .all(db)
        .await?
        .into_iter()
        .map(|c| (c.id, c))
        .collect())
}

/// Live contacts of the vault among `ids`, by id.
async fn contacts_in<C: ConnectionTrait>(
    db: &C,
    vault_id: Uuid,
    ids: Vec<Uuid>,
) -> ApiResult<HashMap<Uuid, contacts::Model>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(contacts::Entity::live()
        .filter(contacts::Column::VaultId.eq(vault_id))
        .filter(contacts::Column::Id.is_in(ids))
        .all(db)
        .await?
        .into_iter()
        .map(|c| (c.id, c))
        .collect())
}

/// The users of `ids` with their own contact in the vault (`UserSummary`).
type UsersInVault = HashMap<Uuid, (users::Model, Option<contacts::Model>)>;

async fn users_in_vault<C: ConnectionTrait>(db: &C, vault_id: Uuid, ids: Vec<Uuid>) -> ApiResult<UsersInVault> {
    let ids: Vec<Uuid> = ids.into_iter().collect::<HashSet<_>>().into_iter().collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let users = rows_in::<users::Entity, _, _>(db, users::Column::Id, ids.clone()).await?;
    let memberships = user_vault::Entity::find()
        .filter(user_vault::Column::VaultId.eq(vault_id))
        .filter(user_vault::Column::UserId.is_in(ids))
        .all(db)
        .await?;
    let contacts = contacts_in(db, vault_id, memberships.iter().map(|m| m.contact_id).collect()).await?;
    let own: HashMap<Uuid, Uuid> = memberships.into_iter().map(|m| (m.user_id, m.contact_id)).collect();
    Ok(users
        .into_iter()
        .map(|u| {
            let contact = own.get(&u.id).and_then(|c| contacts.get(c)).cloned();
            (u.id, (u, contact))
        })
        .collect())
}

fn user_summary(users: &UsersInVault, id: Option<Uuid>) -> Option<UserSummary> {
    id.and_then(|id| users.get(&id)).map(|(u, c)| UserSummary::new(u, c.clone()))
}

fn mood_parameter(p: &mood_tracking_parameters::Model) -> MoodTrackingParameter {
    MoodTrackingParameter {
        id: p.id,
        vault_id: p.vault_id,
        label: p.label.clone(),
        label_translation_key: p.label_translation_key.clone(),
        hex_color: p.hex_color.clone(),
        position: p.position.map(i64::from),
        created_at: ts(p.created_at),
        updated_at: ts(p.updated_at),
    }
}

fn mood_event(e: mood_tracking_events::Model, p: &mood_tracking_parameters::Model) -> MoodTrackingEvent {
    MoodTrackingEvent {
        id: e.id,
        contact_id: e.contact_id,
        mood_tracking_parameter: mood_parameter(p),
        rated_at: e.rated_at.0.date(),
        note: e.note,
        number_of_hours_slept: e.number_of_hours_slept.map(i64::from),
        created_at: ts(e.created_at),
        updated_at: ts(e.updated_at),
    }
}

/// The vault's mood tracking parameters, by id.
async fn mood_parameters<C: ConnectionTrait>(
    db: &C,
    vault_id: Uuid,
) -> ApiResult<HashMap<Id, mood_tracking_parameters::Model>> {
    Ok(mood_tracking_parameters::Entity::find()
        .filter(mood_tracking_parameters::Column::VaultId.eq(vault_id))
        .all(db)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect())
}

fn date_type(t: &contact_important_date_types::Model) -> ContactImportantDateType {
    ContactImportantDateType {
        id: t.id,
        vault_id: t.vault_id,
        label: t.label.clone(),
        internal_type: t.internal_type.clone(),
        can_be_deleted: t.can_be_deleted,
        created_at: ts(t.created_at),
        updated_at: ts(t.updated_at),
    }
}

fn address_type(t: &address_types::Model) -> AddressType {
    AddressType {
        name: t.name.clone(),
        name_translation_key: t.name_translation_key.clone(),
        id: t.id,
        r#type: t.r#type.clone(),
    }
}

/// The address types of `addresses`, by id.
async fn address_types_of<C: ConnectionTrait>(
    db: &C,
    addresses: &[&addresses::Model],
) -> ApiResult<HashMap<Id, address_types::Model>> {
    let ids: Vec<Id> = addresses.iter().filter_map(|a| a.address_type_id).collect();
    Ok(rows_in::<address_types::Entity, _, _>(db, address_types::Column::Id, ids)
        .await?
        .into_iter()
        .map(|t| (t.id, t))
        .collect())
}

fn address_view(a: &addresses::Model, types: &HashMap<Id, address_types::Model>) -> Address {
    Address {
        id: a.id,
        vault_id: a.vault_id,
        address_type: a.address_type_id.and_then(|id| types.get(&id)).map(address_type),
        line_1: a.line_1.clone(),
        line_2: a.line_2.clone(),
        city: a.city.clone(),
        province: a.province.clone(),
        postal_code: a.postal_code.clone(),
        country: a.country.clone(),
        latitude: a.latitude,
        longitude: a.longitude,
        created_at: ts(a.created_at),
        updated_at: ts(a.updated_at),
    }
}

fn company_view(c: companies::Model) -> Company {
    Company {
        id: c.id,
        vault_id: c.vault_id,
        name: c.name,
        r#type: c.r#type,
        created_at: ts(c.created_at),
        updated_at: ts(c.updated_at),
    }
}

/// `$task->due_at->isPast()`: the due date (midnight UTC) is before now.
fn vault_task(t: contact_tasks::Model, contact: &contacts::Model, now: NaiveDateTime) -> VaultTask {
    VaultTask {
        id: t.id,
        contact_id: t.contact_id,
        author_id: t.author_id,
        author_name: t.author_name,
        label: t.label,
        description: t.description,
        completed: t.completed,
        completed_at: t.completed_at,
        due_at: t.due_at.map(|d| d.0.date()),
        is_late: t.due_at.is_some_and(|d| d.0 < now),
        created_at: ts(t.created_at),
        updated_at: ts(t.updated_at),
        contact: contact.clone().into(),
    }
}

/// `ContactTask::notCompleted()` rows of `contact_ids` (soft-deleted ones
/// excluded), by `due_at` (no date first, as MySQL sorts nulls) then id.
async fn open_tasks<C: ConnectionTrait>(
    db: &C,
    contact_ids: Vec<Uuid>,
    due_until: Option<NaiveDateTime>,
) -> ApiResult<Vec<contact_tasks::Model>> {
    if contact_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut select = contact_tasks::Entity::find()
        .filter(contact_tasks::Column::ContactId.is_in(contact_ids))
        .filter(contact_tasks::Column::DeletedAt.is_null())
        .filter(contact_tasks::Column::Completed.eq(false));
    if let Some(until) = due_until {
        select = select.filter(
            Condition::any()
                .add(contact_tasks::Column::DueAt.is_null())
                .add(contact_tasks::Column::DueAt.lte(Timestamp(until))),
        );
    }
    let mut tasks = select.all(db).await?;
    tasks.sort_by_key(|t| (t.due_at, t.id));
    Ok(tasks)
}

/// Untriggered `contact_reminder_scheduled` rows of the vault members'
/// notification channels for the vault's live contacts, matching `until`,
/// by `scheduled_at` (several per reminder when it goes to several channels).
async fn scheduled_reminders<C: ConnectionTrait>(
    db: &C,
    vault_id: Uuid,
    until: impl IntoCondition,
) -> ApiResult<Vec<UpcomingReminder>> {
    let members: Vec<Uuid> = user_vault::Entity::find()
        .filter(user_vault::Column::VaultId.eq(vault_id))
        .all(db)
        .await?
        .into_iter()
        .map(|m| m.user_id)
        .collect();
    let channels: Vec<Id> =
        rows_in::<user_notification_channels::Entity, _, _>(db, user_notification_channels::Column::UserId, members)
            .await?
            .into_iter()
            .map(|c| c.id)
            .collect();
    if channels.is_empty() {
        return Ok(Vec::new());
    }
    let schedules = contact_reminder_scheduled::Entity::find()
        .filter(contact_reminder_scheduled::Column::UserNotificationChannelId.is_in(channels))
        .filter(contact_reminder_scheduled::Column::TriggeredAt.is_null())
        .filter(until)
        .order_by_asc(contact_reminder_scheduled::Column::ScheduledAt)
        .order_by_asc(contact_reminder_scheduled::Column::Id)
        .all(db)
        .await?;
    let reminder_ids: Vec<Id> = schedules.iter().map(|s| s.contact_reminder_id).collect();
    let reminders: HashMap<Id, contact_reminders::Model> =
        rows_in::<contact_reminders::Entity, _, _>(db, contact_reminders::Column::Id, reminder_ids)
            .await?
            .into_iter()
            .map(|r| (r.id, r))
            .collect();
    let contacts = contacts_in(db, vault_id, reminders.values().map(|r| r.contact_id).collect()).await?;
    Ok(schedules
        .into_iter()
        .filter_map(|s| {
            let r = reminders.get(&s.contact_reminder_id)?;
            let c = contacts.get(&r.contact_id)?;
            Some(UpcomingReminder {
                contact_reminder_id: r.id,
                label: r.label.clone(),
                scheduled_at: s.scheduled_at,
                contact: c.clone().into(),
            })
        })
        .collect())
}

/// Keeps the first occurrence of each reminder.
fn one_per_reminder(reminders: Vec<UpcomingReminder>) -> Vec<UpcomingReminder> {
    let mut seen = HashSet::new();
    reminders.into_iter().filter(|r| seen.insert(r.contact_reminder_id)).collect()
}

// ---------------------------------------------------------------- life metrics

/// `VaultLifeMetricsViewHelper::dto` on the times of the contact's events
/// of `metric`: counts per month of `year`, and of the current week
/// (Monday to Sunday), month and year.
fn life_metric_view(
    metric: life_metrics::Model,
    events: &[NaiveDateTime],
    year: i32,
    now: NaiveDateTime,
) -> LifeMetric {
    let mut per_month = [0i64; 12];
    for e in events.iter().filter(|e| e.year() == year) {
        per_month[e.month0() as usize] += 1;
    }
    let today = now.date();
    let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()));
    let sunday = monday + Duration::days(6);
    let count = |f: &dyn Fn(&NaiveDateTime) -> bool| events.iter().filter(|e| f(e)).count() as i64;
    let mut years: Vec<i64> = events.iter().map(|e| i64::from(e.year())).collect::<HashSet<_>>().into_iter().collect();
    years.sort_unstable_by(|a, b| b.cmp(a));
    LifeMetric {
        id: metric.id,
        vault_id: metric.vault_id,
        label: metric.label,
        stats: LifeMetricStats {
            weekly_events: count(&|e| e.date() >= monday && e.date() <= sunday),
            monthly_events: count(&|e| e.year() == today.year() && e.month() == today.month()),
            yearly_events: count(&|e| e.year() == today.year()),
        },
        years,
        year: i64::from(year),
        months: (1..=12).map(|m| LifeMetricMonth { month: m, events: per_month[(m - 1) as usize] }).collect(),
        max_number_of_events: per_month.iter().copied().max().unwrap_or(0),
        created_at: ts(metric.created_at),
        updated_at: ts(metric.updated_at),
    }
}

/// `VaultLifeMetricsViewHelper::data`: the vault's life metrics by id, with
/// the counts of `contact_id`.
async fn life_metrics_of<C: ConnectionTrait>(
    db: &C,
    vault_id: Uuid,
    contact_id: Uuid,
    year: i32,
) -> ApiResult<Vec<LifeMetric>> {
    let metrics = life_metrics::Entity::find()
        .filter(life_metrics::Column::VaultId.eq(vault_id))
        .order_by_asc(life_metrics::Column::Id)
        .all(db)
        .await?;
    let mut events: HashMap<Id, Vec<NaiveDateTime>> = HashMap::new();
    if !metrics.is_empty() {
        for e in contact_life_metric::Entity::find()
            .filter(contact_life_metric::Column::ContactId.eq(contact_id))
            .filter(contact_life_metric::Column::LifeMetricId.is_in(metrics.iter().map(|m| m.id).collect::<Vec<_>>()))
            .all(db)
            .await?
        {
            if let Some(t) = e.created_at {
                events.entry(e.life_metric_id).or_default().push(t.0);
            }
        }
    }
    let now = now();
    Ok(metrics
        .into_iter()
        .map(|m| {
            let e = events.remove(&m.id).unwrap_or_default();
            life_metric_view(m, &e, year, now)
        })
        .collect())
}

/// One life metric with the current year's counts of `contact_id`.
async fn one_life_metric<C: ConnectionTrait>(
    db: &C,
    metric: life_metrics::Model,
    contact_id: Uuid,
) -> ApiResult<LifeMetric> {
    let events: Vec<NaiveDateTime> = contact_life_metric::Entity::find()
        .filter(contact_life_metric::Column::ContactId.eq(contact_id))
        .filter(contact_life_metric::Column::LifeMetricId.eq(metric.id))
        .all(db)
        .await?
        .into_iter()
        .filter_map(|e| e.created_at.map(|t| t.0))
        .collect();
    let now = now();
    Ok(life_metric_view(metric, &events, now.year(), now))
}

async fn find_life_metric(state: &AppState, vault_id: Uuid, life_metric_id: Id) -> ApiResult<life_metrics::Model> {
    life_metrics::Entity::find_by_id(life_metric_id)
        .filter(life_metrics::Column::VaultId.eq(vault_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

fn current_year() -> i32 {
    Utc::now().year()
}

/// `year` of the reports and life metrics: 1 to 9999, the current year when absent.
fn year_param(year: Option<i64>) -> ApiResult<i32> {
    let mut v = Validator::new();
    v.between("year", year, 1, 9999);
    v.finish()?;
    Ok(year.and_then(|y| i32::try_from(y).ok()).unwrap_or_else(current_year))
}

fn label_param(label: Option<String>) -> ApiResult<String> {
    let label = clean(label);
    let mut v = Validator::new();
    if v.required("label", &label) {
        v.max_len("label", label.as_deref(), 255);
    }
    v.finish()?;
    Ok(label.unwrap_or_default())
}

// ---------------------------------------------------------------- calendar

/// The vault's important dates kept by `keep` (soft-deleted ones and those
/// of deleted contacts excluded), by id, with the hover cards of their
/// contacts and the vault's date types.
struct VaultDates {
    dates: Vec<contact_important_dates::Model>,
    cards: HashMap<Uuid, ContactCard>,
    types: HashMap<Id, contact_important_date_types::Model>,
}

impl VaultDates {
    async fn load<C: ConnectionTrait>(
        db: &C,
        vault_id: Uuid,
        keep: impl Fn(&contact_important_dates::Model) -> bool,
    ) -> ApiResult<VaultDates> {
        let contacts = vault_contacts(db, vault_id).await?;
        let mut dates: Vec<contact_important_dates::Model> = rows_in::<contact_important_dates::Entity, _, _>(
            db,
            contact_important_dates::Column::ContactId,
            contacts.keys().copied().collect(),
        )
        .await?
        .into_iter()
        .filter(|d| d.deleted_at.is_none() && keep(d))
        .collect();
        dates.sort_by_key(|d| d.id);
        let wanted: HashSet<Uuid> = dates.iter().map(|d| d.contact_id).collect();
        let cards = cards_by_id(db, contacts.into_values().filter(|c| wanted.contains(&c.id)).collect()).await?;
        let types = by_id(
            contact_important_date_types::Entity::find()
                .filter(contact_important_date_types::Column::VaultId.eq(vault_id))
                .all(db)
                .await?,
            |t| t.id,
        );
        Ok(VaultDates { dates, cards, types })
    }

    fn view(&self, d: &contact_important_dates::Model, today: NaiveDate) -> Option<CalendarImportantDate> {
        Some(CalendarImportantDate {
            day: d.day.map(i64::from),
            month: d.month.map(i64::from),
            year: d.year.map(i64::from),
            id: d.id,
            contact_id: d.contact_id,
            label: d.label.clone(),
            contact_important_date_type: d
                .contact_important_date_type_id
                .and_then(|t| self.types.get(&t))
                .map(date_type),
            age: age(d.day, d.month, d.year, today),
            created_at: ts(d.created_at),
            updated_at: ts(d.updated_at),
            contact: copy_card(self.cards.get(&d.contact_id)?),
        })
    }
}

/// `VaultCalendarIndexViewHelper::buildMonth` / `getDayInformation` for
/// `days` (consecutive dates, each with whether it is in the shown month).
async fn calendar_days(
    state: &AppState,
    access: &access::VaultAccess,
    user: &users::Model,
    days: Vec<(NaiveDate, bool)>,
) -> ApiResult<Vec<CalendarDay>> {
    let db = &state.db;
    let vault_id = access.vault.id;
    let (Some(first), Some(last)) = (days.first().map(|d| d.0), days.last().map(|d| d.0)) else {
        return Ok(Vec::new());
    };
    let (start, end) = (midnight(first), midnight(last + Duration::days(1)));
    let wanted: HashSet<(i32, i32)> = days.iter().map(|(d, _)| (d.month() as i32, d.day() as i32)).collect();
    let dates = VaultDates::load(
        db,
        vault_id,
        |d| matches!((d.month, d.day), (Some(m), Some(day)) if wanted.contains(&(m, day))),
    )
    .await?;

    let parameters = mood_parameters(db, vault_id).await?;
    let mut moods: HashMap<NaiveDate, Vec<MoodTrackingEvent>> = HashMap::new();
    for e in mood_tracking_events::Entity::find()
        .filter(mood_tracking_events::Column::ContactId.eq(access.membership.contact_id))
        .filter(mood_tracking_events::Column::RatedAt.gte(start))
        .filter(mood_tracking_events::Column::RatedAt.lt(end))
        .order_by_asc(mood_tracking_events::Column::Id)
        .all(db)
        .await?
    {
        if let Some(p) = parameters.get(&e.mood_tracking_parameter_id) {
            moods.entry(e.rated_at.0.date()).or_default().push(mood_event(e, p));
        }
    }

    let journal_ids: Vec<Id> = journals::Entity::find()
        .filter(journals::Column::VaultId.eq(vault_id))
        .all(db)
        .await?
        .into_iter()
        .map(|j| j.id)
        .collect();
    let rows = if journal_ids.is_empty() {
        Vec::new()
    } else {
        posts::Entity::find()
            .filter(posts::Column::JournalId.is_in(journal_ids))
            .filter(posts::Column::WrittenAt.gte(start))
            .filter(posts::Column::WrittenAt.lt(end))
            .order_by_asc(posts::Column::Id)
            .all(db)
            .await?
    };
    let mut posts: HashMap<NaiveDate, Vec<PostSummary>> = HashMap::new();
    for p in PostSummary::load_many(db, rows).await? {
        posts.entry(p.written_at).or_default().push(p);
    }

    let today = user_today(user);
    let utc_today = Utc::now().date_naive();
    Ok(days
        .into_iter()
        .map(|(date, is_in_month)| {
            let mut seen = HashSet::new();
            let important_dates = dates
                .dates
                .iter()
                .filter(|d| d.month == Some(date.month() as i32) && d.day == Some(date.day() as i32))
                .filter(|d| seen.insert(d.contact_id))
                .filter_map(|d| dates.view(d, utc_today))
                .collect();
            CalendarDay {
                date,
                is_today: date == today,
                is_in_month,
                important_dates,
                mood_tracking_events: moods.remove(&date).unwrap_or_default(),
                posts: posts.remove(&date).unwrap_or_default(),
            }
        })
        .collect())
}

fn check_year_month(v: &mut Validator, year: i64, month: i64) {
    v.between("year", Some(year), 1, 9999);
    v.between("month", Some(month), 1, 12);
}

// ---------------------------------------------------------------- reports

/// Groups `addresses` (by id) on the case-insensitive value of `place`:
/// the first stored spelling, and the number of live contacts with an
/// address in the group.
fn places(
    addresses: &[addresses::Model],
    place: impl Fn(&addresses::Model) -> Option<&String>,
    residents: &HashMap<Id, Vec<Uuid>>,
) -> Vec<(String, i64)> {
    let mut groups: Vec<(String, String, HashSet<Uuid>)> = Vec::new();
    for a in addresses {
        let Some(name) = place(a) else { continue };
        let key = name.to_lowercase();
        let index = match groups.iter().position(|g| g.0 == key) {
            Some(i) => i,
            None => {
                groups.push((key, name.clone(), HashSet::new()));
                groups.len() - 1
            }
        };
        groups[index].2.extend(residents.get(&a.id).into_iter().flatten().copied());
    }
    groups.into_iter().map(|(_, name, people)| (name, people.len() as i64)).collect()
}

/// The vault's addresses (by id) and, for each, its live contacts.
async fn vault_addresses<C: ConnectionTrait>(
    db: &C,
    vault_id: Uuid,
) -> ApiResult<(Vec<addresses::Model>, HashMap<Id, Vec<Uuid>>, HashMap<Uuid, contacts::Model>)> {
    let addresses = addresses::Entity::find()
        .filter(addresses::Column::VaultId.eq(vault_id))
        .order_by_asc(addresses::Column::Id)
        .all(db)
        .await?;
    let mut links = rows_in::<contact_address::Entity, _, _>(
        db,
        contact_address::Column::AddressId,
        addresses.iter().map(|a| a.id).collect(),
    )
    .await?;
    links.sort_by_key(|l| (l.address_id, l.contact_id));
    let contacts = contacts_in(db, vault_id, links.iter().map(|l| l.contact_id).collect()).await?;
    let mut residents: HashMap<Id, Vec<Uuid>> = HashMap::new();
    for l in links.into_iter().filter(|l| contacts.contains_key(&l.contact_id)) {
        residents.entry(l.address_id).or_default().push(l.contact_id);
    }
    Ok((addresses, residents, contacts))
}

/// `ReportCitiesShowViewHelper` / `ReportCountriesShowViewHelper`: the
/// addresses whose `place` is `name` (case-insensitive), with their contacts.
async fn place_report(
    state: &AppState,
    vault_id: Uuid,
    field: &str,
    name: Option<String>,
    place: impl Fn(&addresses::Model) -> Option<&String>,
) -> ApiResult<AddressPlaceReport> {
    let name = clean(name);
    let mut v = Validator::new();
    if v.required(field, &name) {
        v.max_len(field, name.as_deref(), 255);
    }
    v.finish()?;
    let name = name.unwrap_or_default();
    let key = name.to_lowercase();
    let db = &state.db;
    let (addresses, residents, contacts) = vault_addresses(db, vault_id).await?;
    let matching: Vec<&addresses::Model> =
        addresses.iter().filter(|a| place(a).is_some_and(|p| p.to_lowercase() == key)).collect();
    let types = address_types_of(db, &matching).await?;
    let people: Vec<contacts::Model> = matching
        .iter()
        .flat_map(|a| residents.get(&a.id).into_iter().flatten())
        .filter_map(|c| contacts.get(c).cloned())
        .collect();
    let cards = cards_by_id(db, people).await?;
    let addresses = matching
        .into_iter()
        .map(|a| {
            let view = address_view(a, &types);
            AddressPlaceReportAddresse {
                id: view.id,
                vault_id: view.vault_id,
                address_type: view.address_type,
                line_1: view.line_1,
                line_2: view.line_2,
                city: view.city,
                province: view.province,
                postal_code: view.postal_code,
                country: view.country,
                latitude: view.latitude,
                longitude: view.longitude,
                created_at: view.created_at,
                updated_at: view.updated_at,
                contacts: residents
                    .get(&a.id)
                    .into_iter()
                    .flatten()
                    .filter_map(|c| cards.get(c))
                    .map(copy_card)
                    .collect(),
            }
        })
        .collect();
    let lang = crate::i18n::current().split(['-', '_']).next().unwrap_or("en").to_lowercase();
    let wikipedia = crate::wikipedia::get_information(state.config.wikipedia_url.as_deref(), &lang, &name).await;
    Ok(AddressPlaceReport { name, addresses, wikipedia })
}

// ---------------------------------------------------------------- files

async fn vault_file(state: &AppState, vault_id: Uuid, file_id: Id) -> ApiResult<files::Model> {
    files::Entity::find_by_id(file_id)
        .filter(files::Column::VaultId.eq(vault_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// `LOWER(column) LIKE pattern`.
fn lower_like(column: impl sea_orm::sea_query::IntoColumnRef, pattern: &str) -> Expr {
    Func::lower(Expr::col(column)).like(pattern)
}

// ---------------------------------------------------------------- handlers

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/dashboard",
    operation_id = "getVaultDashboard",
    tag = "Vaults",
    summary = "Everything the vault dashboard shows (aggregate)",
    description = "Aggregate read (api-design.md §12). The activity tab's feed is paged separately with listVaultFeed. Life events, life metrics and mood tracking are those of the user's own contact in the vault.",
    params(("vault_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "The dashboard data.", body = VaultDashboard), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R015"])), ("x-services" = json!([])))
)]
pub async fn get_vault_dashboard(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
) -> ApiResult<Json<VaultDashboard>> {
    let access = access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let db = &state.db;
    let user_contact = contacts::Entity::find_by_id(access.membership.contact_id)
        .one(db)
        .await?
        .ok_or_else(|| ApiError::internal("the user has no contact in the vault"))?;

    let favorite_ids: Vec<Uuid> = contact_vault_user::Entity::find()
        .filter(contact_vault_user::Column::UserId.eq(id.user.id))
        .filter(contact_vault_user::Column::VaultId.eq(vault_id))
        .filter(contact_vault_user::Column::IsFavorite.eq(true))
        .all(db)
        .await?
        .into_iter()
        .map(|f| f.contact_id)
        .collect();
    let mut favorites: Vec<contacts::Model> = contacts_in(db, vault_id, favorite_ids).await?.into_values().collect();
    favorites.sort_by_key(|c| c.id);

    let last_updated = contacts::Entity::live()
        .filter(contacts::Column::VaultId.eq(vault_id))
        .order_by_with_nulls(contacts::Column::LastUpdatedAt, Order::Desc, NullOrdering::Last)
        .order_by_asc(contacts::Column::Id)
        .limit(5)
        .all(db)
        .await?;

    let now = now();
    // `$currentDate->second = 0` then `addDays(30)`.
    let in_30_days = now.with_second(0).unwrap_or(now) + Duration::days(30);
    let upcoming =
        scheduled_reminders(db, vault_id, contact_reminder_scheduled::Column::ScheduledAt.lte(Timestamp(in_30_days)))
            .await?;

    let contacts = vault_contacts(db, vault_id).await?;
    let due_tasks = open_tasks(db, contacts.keys().copied().collect(), Some(now + Duration::days(30)))
        .await?
        .into_iter()
        .filter_map(|t| {
            let c = contacts.get(&t.contact_id)?;
            Some(vault_task(t, c, now))
        })
        .collect();

    let mut parameters: Vec<mood_tracking_parameters::Model> =
        mood_parameters(db, vault_id).await?.into_values().collect();
    parameters.sort_by_key(|p| (p.position, p.id));

    Ok(Json(VaultDashboard {
        default_activity_tab: access.vault.default_activity_tab.clone(),
        favorites: favorites.into_iter().map(Into::into).collect(),
        last_updated_contacts: last_updated.into_iter().map(Into::into).collect(),
        upcoming_reminders: one_per_reminder(upcoming),
        due_tasks,
        mood_tracking_parameters: parameters.iter().map(mood_parameter).collect(),
        current_date: user_today(&id.user),
        life_events: life_events_module(
            &state,
            &ModuleContext { user: id.user.clone(), vault: access.vault.clone(), contact: user_contact.clone() },
        )
        .await?,
        life_metrics: life_metrics_of(db, vault_id, user_contact.id, current_year()).await?,
        user_contact: user_contact.into(),
    }))
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListVaultFeedQuery {
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/feed",
    operation_id = "listVaultFeed",
    tag = "Vaults",
    summary = "Feed of every contact of the vault, newest first",
    description = "The dashboard's activity tab, 15 per page.",
    params(("vault_id" = uuid::Uuid, Path), ListVaultFeedQuery),
    responses((status = 200, description = "Feed items ordered by `created_at` descending.", body = FeedItemList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R024"])), ("x-services" = json!([])))
)]
pub async fn list_vault_feed(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Query(query): Query<ListVaultFeedQuery>,
) -> ApiResult<Json<FeedItemList>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let contact_ids: Vec<Uuid> = vault_contacts(&state.db, vault_id).await?.into_keys().collect();
    let select = contact_feed_items::Entity::find()
        .filter(contact_feed_items::Column::ContactId.is_in(contact_ids))
        .order_by_desc(contact_feed_items::Column::CreatedAt)
        .order_by_desc(contact_feed_items::Column::Id);
    let (rows, meta) = paginate(&state.db, select, &page_query(query.page, query.per_page), 15).await?;
    Ok(Json(FeedItemList { data: FeedItem::load_many(&state.db, vault_id, rows).await?, meta }))
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/reminders",
    operation_id = "listVaultReminders",
    tag = "Vaults",
    summary = "Reminders scheduled in the next 12 months, by month",
    description = "Untriggered `contact_reminder_scheduled` rows of the vault members' notification channels for the vault's contacts, scheduled up to 365 days from now, grouped into 12 months starting with the current one. A reminder sent to several channels appears once per month.",
    params(("vault_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "12 months, in order.", body = VaultReminderList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R023"])), ("x-services" = json!([])))
)]
pub async fn list_vault_reminders(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
) -> ApiResult<Json<VaultReminderList>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let today = now().date();
    // `whereDate('scheduled_at', '<=', now()->addDays(365))`.
    let until = midnight(today + Duration::days(366));
    let mut schedules =
        scheduled_reminders(&state.db, vault_id, contact_reminder_scheduled::Column::ScheduledAt.lt(until)).await?;
    // F14: each month gets the reminders of that month of that year.
    let data = (0..12)
        .map(|offset| {
            let (year, month) = month_after(today, offset);
            let (this, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut schedules)
                .into_iter()
                .partition(|r| r.scheduled_at.0.year() == year && r.scheduled_at.0.month() == month);
            schedules = rest;
            VaultReminderListDataItem {
                year: i64::from(year),
                month: i64::from(month),
                reminders: one_per_reminder(this),
            }
        })
        .collect();
    Ok(Json(VaultReminderList { data }))
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/tasks",
    operation_id = "listVaultTasks",
    tag = "Vaults",
    summary = "Uncompleted tasks of the vault, grouped by contact",
    description = "Contacts with at least one uncompleted task, sorted by last name (locale collation); each contact's tasks by `due_at` ascending. Completing a task is updateContactTask.",
    params(("vault_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "Tasks grouped by contact.", body = VaultTaskList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R025"])), ("x-services" = json!([])))
)]
pub async fn list_vault_tasks(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
) -> ApiResult<Json<VaultTaskList>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let mut contacts: Vec<contacts::Model> = vault_contacts(&state.db, vault_id).await?.into_values().collect();
    contacts.sort_by_key(|c| c.id);
    crate::text::sort_by_collator(&mut contacts, |c| c.last_name.clone().unwrap_or_default());
    let mut tasks: HashMap<Uuid, Vec<contact_tasks::Model>> = HashMap::new();
    for t in open_tasks(&state.db, contacts.iter().map(|c| c.id).collect(), None).await? {
        tasks.entry(t.contact_id).or_default().push(t);
    }
    let now = now();
    let data = contacts
        .into_iter()
        .filter_map(|c| {
            let tasks = tasks.remove(&c.id)?;
            Some(VaultTaskListDataItem {
                tasks: tasks.into_iter().map(|t| vault_task(t, &c, now)).collect(),
                contact: c.into(),
            })
        })
        .collect();
    Ok(Json(VaultTaskList { data }))
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/calendar/{year}/{month}",
    operation_id = "getVaultCalendarMonth",
    tag = "Vaults",
    summary = "Month grid of the vault calendar (aggregate)",
    description = "Aggregate read (api-design.md §12). The calendar page opens on the current month (R020); the client computes previous/next months.",
    params(("vault_id" = uuid::Uuid, Path), ("year" = i64, Path), ("month" = i64, Path)),
    responses((status = 200, description = "The month grid.", body = CalendarMonth), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R020", "R021"])), ("x-services" = json!([])))
)]
pub async fn get_vault_calendar_month(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, year, month)): Path<(Uuid, i64, i64)>,
) -> ApiResult<Json<CalendarMonth>> {
    let access = access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let mut v = Validator::new();
    check_year_month(&mut v, year, month);
    v.finish()?;
    let (y, m) = (year as i32, month as u32);
    let first = NaiveDate::from_ymd_opt(y, m, 1).ok_or_else(ApiError::not_found)?;
    let last = last_day_of_month(y, m);
    let start = first - Duration::days(i64::from(first.weekday().num_days_from_monday()));
    let end = last + Duration::days(i64::from(6 - last.weekday().num_days_from_monday()));
    let days: Vec<(NaiveDate, bool)> =
        start.iter_days().take_while(|d| *d <= end).map(|d| (d, d.month() == first.month())).collect();
    let mut cells = calendar_days(&state, &access, &id.user, days).await?.into_iter();
    let mut weeks = Vec::new();
    loop {
        let week: Vec<CalendarDay> = cells.by_ref().take(7).collect();
        if week.is_empty() {
            break;
        }
        weeks.push(week);
    }
    Ok(Json(CalendarMonth { year, month, weeks }))
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/calendar/{year}/{month}/{day}",
    operation_id = "getVaultCalendarDay",
    tag = "Vaults",
    summary = "One day of the vault calendar",
    description = "The same data as that day's cell of the month grid; `is_in_month` is true.",
    params(("vault_id" = uuid::Uuid, Path), ("year" = i64, Path), ("month" = i64, Path), ("day" = i64, Path)),
    responses((status = 200, description = "The day.", body = CalendarDay), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R022"])), ("x-services" = json!([])))
)]
pub async fn get_vault_calendar_day(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, year, month, day)): Path<(Uuid, i64, i64, i64)>,
) -> ApiResult<Json<CalendarDay>> {
    let access = access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let mut v = Validator::new();
    check_year_month(&mut v, year, month);
    v.between("day", Some(day), 1, 31);
    let date = NaiveDate::from_ymd_opt(year as i32, month as u32, day as u32);
    if date.is_none() && !v.has("year") && !v.has("month") && !v.has("day") {
        v.fail("day", "date", &[]);
    }
    v.finish()?;
    let date = date.ok_or_else(ApiError::not_found)?;
    let cell = calendar_days(&state, &access, &id.user, vec![(date, true)]).await?.pop();
    cell.map(Json).ok_or_else(|| ApiError::internal("no calendar day"))
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/reports/addresses",
    operation_id = "getVaultAddressReport",
    tag = "Vaults",
    summary = "Cities and countries of the vault's addresses",
    description = "Distinct non-null `city` and `country` values, compared case-insensitively, with the number of contacts living there. The client upper-cases the first letter as today.",
    params(("vault_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "The report.", body = AddressReport), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R027"])), ("x-services" = json!([])))
)]
pub async fn get_vault_address_report(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
) -> ApiResult<Json<AddressReport>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let (addresses, residents, _) = vault_addresses(&state.db, vault_id).await?;
    // F14: a place counts the contacts of all its addresses.
    let cities = places(&addresses, |a| a.city.as_ref(), &residents)
        .into_iter()
        .map(|(city, contacts_count)| AddressReportCity { city, contacts_count })
        .collect();
    let countries = places(&addresses, |a| a.country.as_ref(), &residents)
        .into_iter()
        .map(|(country, contacts_count)| AddressReportCountry { country, contacts_count })
        .collect();
    Ok(Json(AddressReport { cities, countries }))
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct GetVaultCityAddressReportQuery {
    pub city: Option<String>,
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/reports/addresses/by-city",
    operation_id = "getVaultCityAddressReport",
    tag = "Vaults",
    summary = "Addresses in one city, with their contacts",
    description = "Addresses whose `city` matches case-insensitively. The Wikipedia panel of today's page is not part of this response (open question Q1).",
    params(("vault_id" = uuid::Uuid, Path), GetVaultCityAddressReportQuery),
    responses((status = 200, description = "The report.", body = AddressPlaceReport), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R028"])), ("x-services" = json!([])))
)]
pub async fn get_vault_city_address_report(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Query(query): Query<GetVaultCityAddressReportQuery>,
) -> ApiResult<Json<AddressPlaceReport>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    Ok(Json(place_report(&state, vault_id, "city", query.city, |a| a.city.as_ref()).await?))
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct GetVaultCountryAddressReportQuery {
    pub country: Option<String>,
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/reports/addresses/by-country",
    operation_id = "getVaultCountryAddressReport",
    tag = "Vaults",
    summary = "Addresses in one country, with their contacts",
    description = "Addresses whose `country` matches case-insensitively. The Wikipedia panel of today's page is not part of this response (open question Q1).",
    params(("vault_id" = uuid::Uuid, Path), GetVaultCountryAddressReportQuery),
    responses((status = 200, description = "The report.", body = AddressPlaceReport), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R029"])), ("x-services" = json!([])))
)]
pub async fn get_vault_country_address_report(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Query(query): Query<GetVaultCountryAddressReportQuery>,
) -> ApiResult<Json<AddressPlaceReport>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    Ok(Json(place_report(&state, vault_id, "country", query.country, |a| a.country.as_ref()).await?))
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct GetVaultMoodTrackingReportQuery {
    /// Defaults to the current year.
    pub year: Option<i64>,
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/reports/mood-tracking-events",
    operation_id = "getVaultMoodTrackingReport",
    tag = "Vaults",
    summary = "The user's mood for every day of a year",
    description = "Mood tracking events of the user's own contact in the vault.",
    params(("vault_id" = uuid::Uuid, Path), GetVaultMoodTrackingReportQuery),
    responses((status = 200, description = "12 months of days.", body = MoodTrackingReport), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R030"])), ("x-services" = json!([])))
)]
pub async fn get_vault_mood_tracking_report(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Query(query): Query<GetVaultMoodTrackingReportQuery>,
) -> ApiResult<Json<MoodTrackingReport>> {
    let access = access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let year = year_param(query.year)?;
    let db = &state.db;
    let first = NaiveDate::from_ymd_opt(year, 1, 1).ok_or_else(ApiError::not_found)?;
    let next = NaiveDate::from_ymd_opt(year + 1, 1, 1).ok_or_else(ApiError::not_found)?;
    let parameters = mood_parameters(db, vault_id).await?;
    // The latest event of each day (by `rated_at`, then id) wins.
    let mut latest: HashMap<NaiveDate, MoodTrackingReportMonthDayMoodTrackingEvent> = HashMap::new();
    for e in mood_tracking_events::Entity::find()
        .filter(mood_tracking_events::Column::ContactId.eq(access.membership.contact_id))
        .filter(mood_tracking_events::Column::RatedAt.gte(midnight(first)))
        .filter(mood_tracking_events::Column::RatedAt.lt(midnight(next)))
        .order_by_asc(mood_tracking_events::Column::RatedAt)
        .order_by_asc(mood_tracking_events::Column::Id)
        .all(db)
        .await?
    {
        let Some(p) = parameters.get(&e.mood_tracking_parameter_id) else { continue };
        latest.insert(
            e.rated_at.0.date(),
            MoodTrackingReportMonthDayMoodTrackingEvent {
                id: e.id,
                mood_tracking_parameter_id: e.mood_tracking_parameter_id,
                hex_color: p.hex_color.clone(),
            },
        );
    }
    // F14: every day of the month, the last one included.
    let months = (1..=12u32)
        .map(|month| MoodTrackingReportMonth {
            month: i64::from(month),
            days: (1..=last_day_of_month(year, month).day())
                .map(|day| MoodTrackingReportMonthDay {
                    day: i64::from(day),
                    mood_tracking_event: NaiveDate::from_ymd_opt(year, month, day).and_then(|d| latest.remove(&d)),
                })
                .collect(),
        })
        .collect();
    Ok(Json(MoodTrackingReport { year: i64::from(year), months }))
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/reports/important-dates",
    operation_id = "getVaultImportantDateReport",
    tag = "Vaults",
    summary = "Important dates of the next 12 months, by month",
    description = "Every important date of the vault's contacts whose `month` falls in each of the 12 months starting with the current one (dates recur yearly), ordered by month then day.",
    params(("vault_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "12 months, in order.", body = ImportantDateReport), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R031"])), ("x-services" = json!([])))
)]
pub async fn get_vault_important_date_report(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
) -> ApiResult<Json<ImportantDateReport>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let mut dates = VaultDates::load(&state.db, vault_id, |d| d.month.is_some()).await?;
    // `orderBy('month')->orderBy('day')`, no day first as MySQL sorts nulls.
    dates.dates.sort_by_key(|d| (d.month, d.day, d.id));
    let today = Utc::now().date_naive();
    let months = (0..12)
        .map(|offset| {
            let (year, month) = month_after(today, offset);
            ImportantDateReportMonth {
                year: i64::from(year),
                month: i64::from(month),
                important_dates: dates
                    .dates
                    .iter()
                    .filter(|d| d.month == Some(month as i32))
                    .filter_map(|d| dates.view(d, today))
                    .map(Into::into)
                    .collect(),
            }
        })
        .collect();
    Ok(Json(ImportantDateReport { months }))
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListVaultLifeMetricsQuery {
    /// Year of `months`; defaults to the current year.
    pub year: Option<i64>,
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/life-metrics",
    operation_id = "listVaultLifeMetrics",
    tag = "Vaults",
    summary = "The vault's life metrics with the user's counts",
    description = "Same objects as the dashboard's `life_metrics`, for any year.",
    params(("vault_id" = uuid::Uuid, Path), ListVaultLifeMetricsQuery),
    responses((status = 200, description = "Life metrics, ordered by `id`.", body = LifeMetricList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R015"])), ("x-services" = json!([])))
)]
pub async fn list_vault_life_metrics(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Query(query): Query<ListVaultLifeMetricsQuery>,
) -> ApiResult<Json<LifeMetricList>> {
    let access = access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let year = year_param(query.year)?;
    let data = life_metrics_of(&state.db, vault_id, access.membership.contact_id, year).await?;
    Ok(Json(LifeMetricList { data }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/life-metrics",
    operation_id = "createVaultLifeMetric",
    tag = "Vaults",
    summary = "Track a new life metric",
    params(("vault_id" = uuid::Uuid, Path)),
    request_body = LifeMetricCreate,
    responses((status = 201, description = "The created metric (counts are zero).", body = LifeMetric), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R032"])), ("x-services" = json!(["CreateLifeMetric"])))
)]
pub async fn create_vault_life_metric(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Json(body): Json<LifeMetricCreate>,
) -> ApiResult<(StatusCode, Json<LifeMetric>)> {
    let access = access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let label = label_param(body.label)?;
    let metric = CreateLifeMetric { account_id: id.user.account_id, vault_id, author_id: id.user.id, label }
        .execute(&state.db)
        .await?;
    Ok((StatusCode::CREATED, Json(one_life_metric(&state.db, metric, access.membership.contact_id).await?)))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/life-metrics/{life_metric_id}",
    operation_id = "updateVaultLifeMetric",
    tag = "Vaults",
    summary = "Rename a life metric",
    params(("vault_id" = uuid::Uuid, Path), ("life_metric_id" = i64, Path)),
    request_body = LifeMetricUpdate,
    responses((status = 200, description = "The updated metric, with the current year's counts.", body = LifeMetric), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R033"])), ("x-services" = json!(["UpdateLifeMetric"])))
)]
pub async fn update_vault_life_metric(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, life_metric_id)): Path<(Uuid, Id)>,
    Json(body): Json<LifeMetricUpdate>,
) -> ApiResult<Json<LifeMetric>> {
    let access = access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    find_life_metric(&state, vault_id, life_metric_id).await?;
    let label = label_param(body.label)?;
    let metric =
        UpdateLifeMetric { account_id: id.user.account_id, vault_id, author_id: id.user.id, life_metric_id, label }
            .execute(&state.db)
            .await?;
    Ok(Json(one_life_metric(&state.db, metric, access.membership.contact_id).await?))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/life-metrics/{life_metric_id}",
    operation_id = "deleteVaultLifeMetric",
    tag = "Vaults",
    summary = "Delete a life metric and all its recorded events",
    params(("vault_id" = uuid::Uuid, Path), ("life_metric_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R035"])), ("x-services" = json!(["DestroyLifeMetric"])))
)]
pub async fn delete_vault_life_metric(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, life_metric_id)): Path<(Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    find_life_metric(&state, vault_id, life_metric_id).await?;
    DestroyLifeMetric { account_id: id.user.account_id, vault_id, author_id: id.user.id, life_metric_id }
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/life-metrics/{life_metric_id}/increment",
    operation_id = "incrementVaultLifeMetric",
    tag = "Vaults",
    summary = "Record one event of a life metric now",
    description = "Adds a `contact_life_metric` row for the user's own contact in the vault.",
    params(("vault_id" = uuid::Uuid, Path), ("life_metric_id" = i64, Path)),
    responses((status = 200, description = "The metric with updated counts for the current year.", body = LifeMetric), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R034"])), ("x-services" = json!(["IncrementLifeMetric"])))
)]
pub async fn increment_vault_life_metric(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, life_metric_id)): Path<(Uuid, Id)>,
) -> ApiResult<Json<LifeMetric>> {
    let access = access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    find_life_metric(&state, vault_id, life_metric_id).await?;
    let metric =
        IncrementLifeMetric { account_id: id.user.account_id, vault_id, author_id: id.user.id, life_metric_id }
            .execute(&state.db)
            .await?;
    Ok(Json(one_life_metric(&state.db, metric, access.membership.contact_id).await?))
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListVaultFilesQuery {
    pub r#type: Option<String>,
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/files",
    operation_id = "listVaultFiles",
    tag = "Files",
    summary = "List the vault's files, newest first",
    description = "Feeds the files page and its photos/documents/avatars tabs. `counts` is the number of files of each type in the vault, whatever the filter. Uploads go to the owning resource (api-design.md §10).",
    params(("vault_id" = uuid::Uuid, Path), ListVaultFilesQuery),
    responses((status = 200, description = "Files ordered by `created_at` descending.", body = VaultFileList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R166", "R167", "R168", "R169"])), ("x-services" = json!([])))
)]
pub async fn list_vault_files(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Query(query): Query<ListVaultFilesQuery>,
) -> ApiResult<Json<VaultFileList>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let ty = clean(query.r#type);
    let mut v = Validator::new();
    v.one_of("type", ty.as_deref(), &["photo", "document", "avatar"]);
    v.finish()?;
    let db = &state.db;
    let of_vault = || files::Entity::find().filter(files::Column::VaultId.eq(vault_id));
    let mut select = of_vault();
    if let Some(t) = ty {
        select = select.filter(files::Column::Type.eq(t));
    }
    let select = select.order_by_desc(files::Column::CreatedAt).order_by_desc(files::Column::Id);
    let (rows, meta) = paginate(db, select, &page_query(query.page, query.per_page), 25).await?;
    let owners: Vec<Uuid> = rows
        .iter()
        .filter(|f| f.fileable_type.as_deref() == Some(CONTACT_MORPH))
        .filter_map(|f| f.ufileable_id)
        .collect();
    let contacts = contacts_in(db, vault_id, owners).await?;
    let data = rows
        .into_iter()
        .map(|f| VaultFile {
            contact: f
                .ufileable_id
                .filter(|_| f.fileable_type.as_deref() == Some(CONTACT_MORPH))
                .and_then(|c| contacts.get(&c))
                .map(|c| c.clone().into()),
            id: f.id,
            uuid: f.uuid,
            name: f.name,
            mime_type: f.mime_type,
            size: i64::from(f.size),
            r#type: f.r#type,
            created_at: ts(f.created_at),
        })
        .collect();
    let count = |t: &'static str| of_vault().filter(files::Column::Type.eq(t)).count(db);
    let (photo, document, avatar) =
        (count("photo").await? as i64, count("document").await? as i64, count("avatar").await? as i64);
    Ok(Json(VaultFileList {
        data,
        meta,
        counts: VaultFileListCounts { all: photo + document + avatar, photo, document, avatar },
    }))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/files/{file_id}",
    operation_id = "deleteVaultFile",
    tag = "Files",
    summary = "Delete a file",
    description = "Deletes the stored bytes and cached variants (E009). When the file belongs to a contact, sets the contact's `last_updated_at` (X013).",
    params(("vault_id" = uuid::Uuid, Path), ("file_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R170", "E009"])), ("x-services" = json!(["DestroyFile"])))
)]
pub async fn delete_vault_file(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, file_id)): Path<(Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let file = vault_file(&state, vault_id, file_id).await?;
    let tx = state.db.begin().await?;
    DestroyFile { account_id: id.user.account_id, vault_id, author_id: id.user.id, file_id }.execute(&tx).await?;
    tx.commit().await?;
    // E009: the bytes and the cached thumbnail go with the row.
    state.storage.delete(file.vault_id, &file.uuid).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct GetVaultFileContentQuery {
    pub variant: Option<String>,
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/files/{file_id}/content",
    operation_id = "getVaultFileContent",
    tag = "Files",
    summary = "Download a file's bytes",
    description = "Serves the stored file (api-design.md §10). `thumbnail` is a 300×300 centre crop of an image, generated on first request and cached on disk. Range requests are supported for `original`; `If-None-Match` with the current ETag gives 304.",
    params(("vault_id" = uuid::Uuid, Path), ("file_id" = i64, Path), GetVaultFileContentQuery, ("Range" = Option<String>, Header), ("If-None-Match" = Option<String>, Header)),
    responses((status = 200, description = "The bytes. `Content-Type` is the file's `mime_type` (JPEG or PNG for thumbnails).", content_type = "*/*"), (status = 206, description = "The requested byte range of the original.", content_type = "*/*"), (status = 304, description = "Not modified (ETag matched)."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 416, description = "Range not satisfiable."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["X020"])), ("x-services" = json!([])))
)]
pub async fn get_vault_file_content(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, file_id)): Path<(Uuid, Id)>,
    Query(query): Query<GetVaultFileContentQuery>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let file = vault_file(&state, vault_id, file_id).await?;
    let variant = clean(query.variant);
    let mut v = Validator::new();
    v.one_of("variant", variant.as_deref(), &["original", "thumbnail"]);
    v.finish()?;
    let variant = if variant.as_deref() == Some("thumbnail") { Variant::Thumbnail } else { Variant::Original };
    serve(&state, &file, variant, &headers).await
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/companies",
    operation_id = "listVaultCompanies",
    tag = "Vaults",
    summary = "List the vault's companies with their contacts, by name",
    description = "Feeds the companies page and the company picker of the contact's job information form (R091), which marks the contact's `company_id`.",
    params(("vault_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "Companies sorted by name (locale collation).", body = CompanyList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R171", "R091"])), ("x-services" = json!([])))
)]
pub async fn list_vault_companies(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
) -> ApiResult<Json<CompanyList>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let db = &state.db;
    let mut companies = companies::Entity::find()
        .filter(companies::Column::VaultId.eq(vault_id))
        .order_by_asc(companies::Column::Id)
        .all(db)
        .await?;
    crate::text::sort_by_collator(&mut companies, |c| c.name.clone());
    let mut staff: HashMap<Id, Vec<contacts::Model>> = HashMap::new();
    if !companies.is_empty() {
        for c in contacts::Entity::live()
            .filter(contacts::Column::CompanyId.is_in(companies.iter().map(|c| c.id).collect::<Vec<_>>()))
            .order_by_asc(contacts::Column::Id)
            .all(db)
            .await?
        {
            if let Some(company_id) = c.company_id {
                staff.entry(company_id).or_default().push(c);
            }
        }
    }
    let data = companies
        .into_iter()
        .map(|c| CompanyListDataItem {
            contacts: staff.remove(&c.id).unwrap_or_default().into_iter().map(Into::into).collect(),
            id: c.id,
            vault_id: c.vault_id,
            name: c.name,
            r#type: c.r#type,
            created_at: ts(c.created_at),
            updated_at: ts(c.updated_at),
        })
        .collect();
    Ok(Json(CompanyList { data }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/companies",
    operation_id = "createVaultCompany",
    tag = "Vaults",
    summary = "Create a company",
    description = "The job information form calls this before setting the contact's job when the user types a new company name (R092 chained CreateCompany with `type` = `company`).",
    params(("vault_id" = uuid::Uuid, Path)),
    request_body = CompanyCreate,
    responses((status = 201, description = "The created company.", body = Company), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!([])), ("x-services" = json!(["CreateCompany"])))
)]
pub async fn create_vault_company(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Json(body): Json<CompanyCreate>,
) -> ApiResult<(StatusCode, Json<Company>)> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let name = clean(body.name);
    let ty = clean(body.r#type);
    let mut v = Validator::new();
    if v.required("name", &name) {
        v.max_len("name", name.as_deref(), 255);
    }
    v.one_of("type", ty.as_deref(), &["company", "organization", "association"]);
    v.finish()?;
    let company = CreateCompany {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        name: name.unwrap_or_default(),
        r#type: ty,
    }
    .execute(&state.db)
    .await?;
    Ok((StatusCode::CREATED, Json(company_view(company))))
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchVaultQuery {
    /// Search text (LIKE match on the searchable columns).
    pub q: Option<String>,
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/search",
    operation_id = "searchVault",
    tag = "Vaults",
    summary = "Search the vault's contacts, notes and groups",
    description = "LIKE match (X019) on contact first/last/middle name, nickname and maiden name; note title and body; group name. Without `q` every list is empty. The page only searches from 3 characters.",
    params(("vault_id" = uuid::Uuid, Path), SearchVaultQuery),
    responses((status = 200, description = "Matches of each kind.", body = SearchResults), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R207", "R208"])), ("x-services" = json!([])))
)]
pub async fn search_vault(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Query(query): Query<SearchVaultQuery>,
) -> ApiResult<Json<SearchResults>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let q = clean(query.q);
    let mut v = Validator::new();
    v.max_len("q", q.as_deref(), 255);
    v.finish()?;
    let Some(q) = q else {
        return Ok(Json(SearchResults { contacts: Vec::new(), notes: Vec::new(), groups: Vec::new() }));
    };
    // X019: the Scout `database` engine's `LIKE %q%` on the searchable
    // columns, newest first (its order without full-text columns).
    let pattern = format!("%{}%", q.to_lowercase());
    let db = &state.db;

    let name_columns = [
        contacts::Column::FirstName,
        contacts::Column::LastName,
        contacts::Column::MiddleName,
        contacts::Column::Nickname,
        contacts::Column::MaidenName,
    ];
    let contacts = contacts::Entity::live()
        .filter(contacts::Column::VaultId.eq(vault_id))
        .filter(name_columns.into_iter().fold(Condition::any(), |c, col| c.add(lower_like(col, &pattern))))
        .order_by_desc(contacts::Column::Id)
        .all(db)
        .await?;

    let notes = notes::Entity::find()
        .filter(notes::Column::VaultId.eq(vault_id))
        .filter(
            Condition::any()
                .add(lower_like(notes::Column::Title, &pattern))
                .add(lower_like(notes::Column::Body, &pattern)),
        )
        .order_by_desc(notes::Column::Id)
        .all(db)
        .await?;
    let note_contacts = contacts_in(db, vault_id, notes.iter().map(|n| n.contact_id).collect()).await?;
    let emotions = by_id(
        rows_in::<emotions::Entity, _, _>(
            db,
            emotions::Column::Id,
            notes.iter().filter_map(|n| n.emotion_id).collect(),
        )
        .await?,
        |e| e.id,
    );
    let authors = users_in_vault(db, vault_id, notes.iter().filter_map(|n| n.author_id).collect()).await?;
    let notes = notes
        .into_iter()
        .filter_map(|n| {
            let contact = note_contacts.get(&n.contact_id)?;
            Some(SearchResultsNote {
                emotion: n.emotion_id.and_then(|e| emotions.get(&e)).map(|e| Emotion::from(e.clone())),
                author: user_summary(&authors, n.author_id),
                id: n.id,
                contact_id: n.contact_id,
                title: n.title,
                body: n.body,
                created_at: ts(n.created_at),
                updated_at: ts(n.updated_at),
                contact: contact.clone().into(),
            })
        })
        .collect();

    let groups = groups::Entity::find()
        .filter(groups::Column::VaultId.eq(vault_id))
        .filter(groups::Column::DeletedAt.is_null())
        .filter(lower_like(groups::Column::Name, &pattern))
        .order_by_desc(groups::Column::Id)
        .all(db)
        .await?
        .into_iter()
        .map(|g| SearchResultsGroup { id: g.id, name: g.name })
        .collect();

    Ok(Json(SearchResults { contacts: contacts.into_iter().map(Into::into).collect(), notes, groups }))
}

/// The operations of this module.
pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(get_vault_dashboard))
        .routes(routes!(list_vault_feed))
        .routes(routes!(list_vault_reminders))
        .routes(routes!(list_vault_tasks))
        .routes(routes!(get_vault_calendar_month))
        .routes(routes!(get_vault_calendar_day))
        .routes(routes!(get_vault_address_report))
        .routes(routes!(get_vault_city_address_report))
        .routes(routes!(get_vault_country_address_report))
        .routes(routes!(get_vault_mood_tracking_report))
        .routes(routes!(get_vault_important_date_report))
        .routes(routes!(list_vault_life_metrics, create_vault_life_metric))
        .routes(routes!(update_vault_life_metric, delete_vault_life_metric))
        .routes(routes!(increment_vault_life_metric))
        .routes(routes!(list_vault_files))
        .routes(routes!(delete_vault_file))
        .routes(routes!(get_vault_file_content))
        .routes(routes!(list_vault_companies, create_vault_company))
        .routes(routes!(search_vault))
}

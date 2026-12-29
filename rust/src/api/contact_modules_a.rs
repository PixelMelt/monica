//! `/api/v1` operations: contact modules a.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::contact_page::ModuleContext;
use super::personalize::AddressType;
use super::personalize::ContactInformationType;
use super::personalize::Religion;
use super::reference::{Currency, currency_name};
use super::vault_pages::Company;
use super::vault_settings::ContactImportantDateType;
use super::vault_settings::Label;
use super::views::ContactCard;
use crate::db::id::Id;
use crate::db::timestamp::Timestamp;
use crate::db::uuid::Uuid;
use crate::domains::base::{VaultPermission, contact_in_vault};
use crate::domains::contact::manage_contact_addresses::{AssociateAddressToContact, RemoveAddressFromContact};
use crate::domains::contact::manage_contact_important_dates::{
    CreateContactImportantDate, DestroyContactImportantDate, UpdateContactImportantDate,
};
use crate::domains::contact::manage_contact_information::{
    CreateContactInformation, DestroyContactInformation, UpdateContactInformation,
};
use crate::domains::contact::manage_goals::{CreateGoal, DestroyGoal, ToggleStreak, UpdateGoal};
use crate::domains::contact::manage_job_information::{ResetJobInformation, UpdateJobInformation};
use crate::domains::contact::manage_labels::{AssignLabel, RemoveLabel};
use crate::domains::contact::manage_loans::{CreateLoan, DestroyLoan, ToggleLoan, UpdateLoan};
use crate::domains::contact::manage_religion::UpdateReligion;
use crate::domains::contact::manage_reminders::{
    CreateContactReminder, DestroyReminder, TYPE_ONE_TIME, TYPE_RECURRING_DAY, TYPE_RECURRING_MONTH,
    TYPE_RECURRING_YEAR, UpdateContactReminder,
};
use crate::domains::vault::manage_addresses::{CreateAddress, UpdateAddress};
use crate::entities::{
    address_types, addresses, companies, contact_address, contact_important_date_types, contact_important_dates,
    contact_information, contact_information_types, contact_label, contact_loan, contact_reminders, contacts,
    currencies, goals, labels, loans, religions, streaks,
};
use crate::error::{ApiError, ApiResult};
use crate::http::access;
use crate::http::auth::Auth;
use crate::http::json::Json;
use crate::http::state::AppState;
use crate::i18n;
use crate::validate::{Validator, clean};
use axum::extract::Path;
use axum::extract::Query;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{Datelike, Duration, NaiveDate, NaiveTime, Utc};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter};
use sea_orm::{QueryOrder, TransactionTrait};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub type ContactReminderType = String;

#[derive(Serialize, ToSchema)]
pub struct ContactImportantDate {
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
}

#[derive(Serialize, ToSchema)]
pub struct ContactImportantDateList {
    pub data: Vec<ContactImportantDate>,
}

/// The date parts must form a full date (day, month and year, an existing
/// day), a day and month, or a year alone. The form's "I only know an age"
/// sends `year` = current year − age.
#[derive(Deserialize, ToSchema)]
pub struct ContactImportantDateCreate {
    pub label: Option<String>,
    /// One of the vault's date types.
    pub contact_important_date_type_id: Option<i64>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub day: Option<Option<i64>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub month: Option<Option<i64>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub year: Option<Option<i64>>,
}

/// `day`, `month` and `year` are replaced together: send all three or none.
#[derive(Deserialize, ToSchema)]
pub struct ContactImportantDateUpdate {
    pub label: Option<String>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub contact_important_date_type_id: Option<Option<i64>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub day: Option<Option<i64>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub month: Option<Option<i64>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub year: Option<Option<i64>>,
}

/// Important dates block of the contact page (`ModuleImportantDatesViewHelper`).
#[derive(Serialize, ToSchema)]
pub struct ImportantDatesModule {
    pub important_dates: Vec<ContactImportantDate>,
}

#[derive(Serialize, ToSchema)]
pub struct Goal {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub contact_id: Uuid,
    pub name: String,
    /// True on creation; no operation changes it today.
    pub active: bool,
    /// Computed (`GoalHelper::getStreakData`): the longest run of
    /// consecutive days with a streak. 1 when the goal has no streaks, as today.
    pub max_streak: i64,
    /// Computed (`GoalHelper::getStreakData`): when the latest streak is
    /// today (UTC), the number of day-to-day steps in the run ending on it
    /// (a run of n days gives n − 1, as today); otherwise 0.
    pub current_streak: i64,
    /// Computed. Today (UTC) and the 6 days before it, oldest first.
    pub last_7_days: Vec<GoalLast7Day>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

/// A goal with the data of its streak calendar.
#[derive(Serialize, ToSchema)]
pub struct GoalDetail {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub contact_id: Uuid,
    pub name: String,
    /// True on creation; no operation changes it today.
    pub active: bool,
    /// Computed (`GoalHelper::getStreakData`): the longest run of
    /// consecutive days with a streak. 1 when the goal has no streaks, as today.
    pub max_streak: i64,
    /// Computed (`GoalHelper::getStreakData`): when the latest streak is
    /// today (UTC), the number of day-to-day steps in the run ending on it
    /// (a run of n days gives n − 1, as today); otherwise 0.
    pub current_streak: i64,
    /// Computed. Today (UTC) and the 6 days before it, oldest first.
    pub last_7_days: Vec<GoalDetailLast7Day>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
    /// Computed: the first day of the month, one year ago. The calendar starts here.
    pub streaks_from: NaiveDate,
    /// Computed: today (UTC). The calendar ends here.
    pub streaks_to: NaiveDate,
    /// Streaks from `streaks_from` to `streaks_to`, by `happened_at`. Their count is the page's "total streaks".
    pub streaks: Vec<Streak>,
}

/// A day on which the goal was done.
#[derive(Serialize, ToSchema)]
pub struct Streak {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = i64)]
    pub goal_id: Id,
    /// Stored as a datetime at midnight.
    pub happened_at: NaiveDate,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct GoalList {
    pub data: Vec<Goal>,
}

#[derive(Deserialize, ToSchema)]
pub struct GoalCreate {
    pub name: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct GoalUpdate {
    pub name: Option<String>,
}

/// Goals block of the contact page (`ModuleGoalsViewHelper`).
#[derive(Serialize, ToSchema)]
pub struct GoalsModule {
    /// The active goals, as `listContactGoals?active=true`.
    pub goals: Vec<Goal>,
    pub inactive_goals_count: i64,
}

#[derive(Serialize, ToSchema)]
pub struct ContactLabelList {
    pub data: Vec<Label>,
}

/// Labels block of the contact page (`ModuleLabelViewHelper`). The picker
/// loads the vault's labels with `listVaultLabels` when it opens; a label
/// is "taken" when it is in `labels`.
#[derive(Serialize, ToSchema)]
pub struct LabelsModule {
    pub labels: Vec<Label>,
}

#[derive(Serialize, ToSchema)]
pub struct ContactReminder {
    pub day: Option<i64>,
    pub month: Option<i64>,
    pub year: Option<i64>,
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub contact_id: Uuid,
    pub label: String,
    pub r#type: ContactReminderType,
    /// Stored; the web UI offers 1–10 ("every n days/months/years").
    pub frequency_number: Option<i64>,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub last_triggered_at: Option<Timestamp>,
    pub number_times_triggered: i64,
    /// Computed as `ScheduleContactReminderForUser` does: the reminder's
    /// date if it is after today (UTC), else its day and month this year
    /// if that is after today, else next year.
    pub next_occurrence: Option<NaiveDate>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct ContactReminderList {
    pub data: Vec<ContactReminder>,
}

/// A full date must exist (no 31 February). The web UI sends `frequency_number` 1 for `one_time`.
#[derive(Deserialize, ToSchema)]
pub struct ContactReminderCreate {
    pub label: Option<String>,
    pub day: Option<i64>,
    pub month: Option<i64>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub year: Option<Option<i64>>,
    pub r#type: Option<ContactReminderType>,
    pub frequency_number: Option<i64>,
}

#[derive(Deserialize, ToSchema)]
pub struct ContactReminderUpdate {
    pub label: Option<String>,
    pub day: Option<i64>,
    pub month: Option<i64>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub year: Option<Option<i64>>,
    pub r#type: Option<ContactReminderType>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub frequency_number: Option<Option<i64>>,
}

/// Reminders block of the contact page (`ModuleRemindersViewHelper`).
#[derive(Serialize, ToSchema)]
pub struct RemindersModule {
    /// As `listContactReminders`.
    pub reminders: Vec<ContactReminder>,
}

/// A vault address, shared by the contacts linked to it. The client builds
/// the "view on map" link from the user's `default_map_site`.
#[derive(Serialize, ToSchema)]
pub struct Address {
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
}

/// An address as linked to one contact.
#[derive(Serialize, ToSchema)]
pub struct ContactAddress {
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
    /// From the `contact_address` link.
    pub is_past_address: bool,
}

#[derive(Serialize, ToSchema)]
pub struct ContactAddressList {
    pub data: Vec<ContactAddress>,
}

/// Either `address_id` (link an existing vault address, 409 if already
/// linked to this contact) or the address fields (create one), not both.
#[derive(Deserialize, ToSchema)]
pub struct ContactAddressCreate {
    /// An address of the vault.
    pub address_id: Option<i64>,
    pub is_past_address: Option<bool>,
    /// One of the account's address types.
    pub address_type_id: Option<i64>,
    pub line_1: Option<String>,
    pub line_2: Option<String>,
    pub city: Option<String>,
    pub province: Option<String>,
    pub postal_code: Option<String>,
    pub country: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

#[derive(Deserialize, ToSchema)]
pub struct ContactAddressUpdate {
    pub is_past_address: Option<bool>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub address_type_id: Option<Option<i64>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub line_1: Option<Option<String>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub line_2: Option<Option<String>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub city: Option<Option<String>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub province: Option<Option<String>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub postal_code: Option<Option<String>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub country: Option<Option<String>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<f64>)]
    pub latitude: Option<Option<f64>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<f64>)]
    pub longitude: Option<Option<f64>>,
}

/// Addresses block of the contact page (`ModuleContactAddressesViewHelper`).
/// Address types come from `listAddressTypes`.
#[derive(Serialize, ToSchema)]
pub struct AddressesModule {
    /// Links with `is_past_address` false.
    pub active_addresses: Vec<ContactAddress>,
    /// Links with `is_past_address` true.
    pub inactive_addresses: Vec<ContactAddress>,
    /// Every address of the vault, for the "choose an existing address" option.
    pub vault_addresses: Vec<Address>,
}

#[derive(Serialize, ToSchema)]
pub struct ContactInformation {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub contact_id: Uuid,
    /// The account's type (column `type_id`). The client links `data` with
    /// the type's `protocol` (`mailto:`, `tel:`), else with the matching
    /// `social_protocols` prefix of ContactInformationModule.
    pub r#type: ContactInformationType,
    pub data: String,
    /// A kind from ContactInformationModule `kinds` (`work`, `cell`, …), or a custom text shown as stored.
    pub kind: Option<String>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct ContactInformationList {
    pub data: Vec<ContactInformation>,
}

#[derive(Deserialize, ToSchema)]
pub struct ContactInformationCreate {
    /// One of the account's contact information types.
    pub type_id: Option<i64>,
    pub kind: Option<String>,
    pub data: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct ContactInformationUpdate {
    pub type_id: Option<i64>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub kind: Option<Option<String>>,
    pub data: Option<String>,
}

/// Contact information block of the contact page
/// (`ModuleContactInformationViewHelper`). The types for the form come from
/// `listContactInformationTypes`; `groups`, `kinds` and
/// `social_protocols` are the static tables of `config/app.php`.
#[derive(Serialize, ToSchema)]
pub struct ContactInformationModule {
    /// The contact's items grouped by their type's `type` (`email`, `phone`, `IMPP`, `X-SOCIAL-PROFILE`).
    #[schema(value_type = Object)]
    pub contact_information: serde_json::Value,
    /// The groups in display order, with their headings.
    pub groups: Vec<ContactInformationModuleGroup>,
    /// The suggested kinds per group type (`email`, `phone`).
    #[schema(value_type = Object)]
    pub kinds: serde_json::Value,
    /// Link prefixes of the social profile types, matched on the type's `name_translation_key`.
    pub social_protocols: Vec<ContactInformationModuleSocialProtocol>,
}

/// A vault loan; every loaner lent to every loanee.
#[derive(Serialize, ToSchema)]
pub struct Loan {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub vault_id: Uuid,
    /// The values the web UI writes (`Loan::TYPE_DEBT`/`TYPE_LOAN` are unused). `amount_lent` is set only for `monetary`.
    pub r#type: String,
    pub name: String,
    pub description: Option<String>,
    /// In the minor unit of `currency`.
    pub amount_lent: Option<i64>,
    pub currency: Option<Currency>,
    /// Stored as a datetime at midnight.
    pub loaned_at: Option<NaiveDate>,
    pub settled: bool,
    /// Set to now each time `settled` changes.
    #[schema(value_type = Option<String>, format = DateTime)]
    pub settled_at: Option<Timestamp>,
    /// With what the contact hover card shows (`ContactCardHelper`).
    pub loaners: Vec<ContactCard>,
    /// With what the contact hover card shows (`ContactCardHelper`).
    pub loanees: Vec<ContactCard>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct LoanList {
    pub data: Vec<Loan>,
}

#[derive(Deserialize, ToSchema)]
pub struct LoanCreate {
    pub r#type: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    /// In the minor unit of the currency.
    pub amount_lent: Option<i64>,
    pub currency_id: Option<i64>,
    pub loaned_at: Option<NaiveDate>,
    /// Contacts of the vault.
    #[schema(value_type = Option<Vec<uuid::Uuid>>)]
    pub loaner_ids: Option<Vec<Uuid>>,
    /// Contacts of the vault.
    #[schema(value_type = Option<Vec<uuid::Uuid>>)]
    pub loanee_ids: Option<Vec<Uuid>>,
}

#[derive(Deserialize, ToSchema)]
pub struct LoanUpdate {
    pub r#type: Option<String>,
    pub name: Option<String>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub description: Option<Option<String>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub amount_lent: Option<Option<i64>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub currency_id: Option<Option<i64>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<NaiveDate>)]
    pub loaned_at: Option<Option<NaiveDate>>,
    #[schema(value_type = Option<Vec<uuid::Uuid>>)]
    pub loaner_ids: Option<Vec<Uuid>>,
    #[schema(value_type = Option<Vec<uuid::Uuid>>)]
    pub loanee_ids: Option<Vec<Uuid>>,
    pub settled: Option<bool>,
}

/// Loans block of the contact page (`ModuleLoanViewHelper`). Currencies come from the reference endpoints.
#[derive(Serialize, ToSchema)]
pub struct LoansModule {
    /// The unsettled loans, as `listContactLoans?settled=false`.
    pub loans: Vec<Loan>,
}

/// The contact's `company_id` and `job_position` columns.
#[derive(Serialize, ToSchema)]
pub struct JobInformation {
    pub company: Option<Company>,
    pub job_position: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct JobInformationUpdate {
    /// A company of the vault.
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub company_id: Option<Option<i64>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub job_position: Option<Option<String>>,
}

/// Job information block of the contact page (`ModuleCompanyViewHelper`).
/// The company picker uses `listVaultCompanies`.
#[derive(Serialize, ToSchema)]
pub struct CompanyModule {
    pub company: Option<Company>,
    pub job_position: Option<String>,
}

/// The contact's `religion_id` column.
#[derive(Serialize, ToSchema)]
pub struct ContactReligion {
    pub religion: Option<Religion>,
}

#[derive(Deserialize, ToSchema)]
pub struct ContactReligionUpdate {
    /// One of the account's religions; null clears it.
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub religion_id: Option<Option<i64>>,
}

/// Religion block of the contact page (`ModuleReligionViewHelper`). The
/// dropdown uses `listReligions`.
#[derive(Serialize, ToSchema)]
pub struct ReligionsModule {
    pub religion: Option<Religion>,
}

#[derive(Serialize, ToSchema)]
pub struct GoalLast7Day {
    pub date: NaiveDate,
    pub has_streak: bool,
}

#[derive(Serialize, ToSchema)]
pub struct GoalDetailLast7Day {
    pub date: NaiveDate,
    pub has_streak: bool,
}

#[derive(Serialize, ToSchema)]
pub struct ContactInformationModuleGroup {
    pub r#type: String,
    pub name_translation_key: String,
}

#[derive(Serialize, ToSchema)]
pub struct ContactInformationModuleSocialProtocol {
    pub name_translation_key: String,
    /// Prefix put before `data`; empty when there is none (Mastodon).
    pub url: String,
    pub r#type: String,
}

// ---------------------------------------------------------------- shared

fn today() -> NaiveDate {
    Utc::now().date_naive()
}

fn ts(t: Option<Timestamp>) -> Timestamp {
    t.unwrap_or_else(crate::db::now)
}

/// The contact of the path: in the vault and not deleted (404 otherwise).
async fn path_contact(state: &AppState, vault_id: Uuid, contact_id: Uuid) -> ApiResult<contacts::Model> {
    contact_in_vault(&state.db, vault_id, contact_id).await
}

/// Each of `fields` is in the body (`Some`): a key the API requires even
/// when its value may be null.
fn present(v: &mut Validator, fields: &[(&str, bool)]) -> bool {
    let mut all = true;
    for (field, is_present) in fields {
        if !is_present {
            v.fail(field, "required", &[]);
            all = false;
        }
    }
    all
}

/// A string field of a PATCH body: absent keeps `current`; a blank or null
/// value fails `required`.
fn patched_text(v: &mut Validator, field: &str, value: Option<String>, current: &str, max: usize) -> String {
    match value {
        None => current.to_owned(),
        Some(raw) => {
            let value = clean(Some(raw));
            if v.required(field, &value) {
                v.max_len(field, value.as_deref(), max);
            }
            value.unwrap_or_default()
        }
    }
}

/// PHP's `setDate`: a day past the end of the month rolls over.
fn set_date(year: i32, month: u32, day: u32) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(year, month, 1)?.checked_add_signed(Duration::days(i64::from(day) - 1))
}

/// A year as a date input or an age gives it.
const MAX_YEAR: i64 = 9999;

/// The date parts of an important date: a full date that exists, a day and
/// a month, or a year alone.
fn check_date_parts(v: &mut Validator, day: Option<i64>, month: Option<i64>, year: Option<i64>) {
    v.between("day", day, 1, 31);
    v.between("month", month, 1, 12);
    v.between("year", year, 1, MAX_YEAR);
    if v.has("day") || v.has("month") || v.has("year") {
        return;
    }
    match (day, month, year) {
        (Some(d), Some(m), Some(y)) => {
            if NaiveDate::from_ymd_opt(y as i32, m as u32, d as u32).is_none() {
                v.fail("day", "date", &[]);
            }
        }
        (Some(_), Some(_), None) | (None, None, Some(_)) => {}
        (Some(_), None, _) => v.fail("month", "required_with", &[("values", "day")]),
        (None, Some(_), _) => v.fail("day", "required_with", &[("values", "month")]),
        (None, None, None) => v.fail("year", "required_without_all", &[("values", "day / month")]),
    }
}

// ---------------------------------------------------------------- important dates

fn date_type(t: contact_important_date_types::Model) -> ContactImportantDateType {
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

/// `ContactImportantDatesViewHelper::dto` of `rows`, raw.
async fn important_dates<C: ConnectionTrait>(
    db: &C,
    rows: Vec<contact_important_dates::Model>,
) -> ApiResult<Vec<ContactImportantDate>> {
    let ids: Vec<Id> = rows.iter().filter_map(|d| d.contact_important_date_type_id).collect();
    let mut types = HashMap::new();
    if !ids.is_empty() {
        for t in contact_important_date_types::Entity::find()
            .filter(contact_important_date_types::Column::Id.is_in(ids))
            .all(db)
            .await?
        {
            types.insert(t.id, t);
        }
    }
    let today = today();
    Ok(rows
        .into_iter()
        .map(|d| ContactImportantDate {
            day: d.day.map(i64::from),
            month: d.month.map(i64::from),
            year: d.year.map(i64::from),
            age: super::views::age(d.day, d.month, d.year, today),
            contact_important_date_type: d
                .contact_important_date_type_id
                .and_then(|id| types.get(&id).cloned())
                .map(date_type),
            id: d.id,
            contact_id: d.contact_id,
            label: d.label,
            created_at: ts(d.created_at),
            updated_at: ts(d.updated_at),
        })
        .collect())
}

async fn one_important_date<C: ConnectionTrait>(
    db: &C,
    row: contact_important_dates::Model,
) -> ApiResult<ContactImportantDate> {
    important_dates(db, vec![row]).await?.pop().ok_or_else(|| ApiError::internal("one date in, one out"))
}

/// `$contact->importantDates`, by id.
async fn contact_important_dates<C: ConnectionTrait>(db: &C, contact_id: Uuid) -> ApiResult<Vec<ContactImportantDate>> {
    let rows = contact_important_dates::Entity::live()
        .filter(contact_important_dates::Column::ContactId.eq(contact_id))
        .order_by_asc(contact_important_dates::Column::Id)
        .all(db)
        .await?;
    important_dates(db, rows).await
}

/// `contact_important_date_type_id`: null, or a date type of the vault.
async fn date_type_id(state: &AppState, v: &mut Validator, vault_id: Uuid, id: Option<i64>) -> ApiResult<Option<Id>> {
    let Some(id) = id.map(Id) else { return Ok(None) };
    let found = contact_important_date_types::Entity::find_by_id(id)
        .filter(contact_important_date_types::Column::VaultId.eq(vault_id))
        .one(&state.db)
        .await?;
    if found.is_none() {
        v.fail("contact_important_date_type_id", "exists", &[]);
    }
    Ok(Some(id))
}

/// Important dates block of the contact page.
pub async fn important_dates_module(state: &AppState, ctx: &ModuleContext) -> ApiResult<ImportantDatesModule> {
    Ok(ImportantDatesModule { important_dates: contact_important_dates(&state.db, ctx.contact.id).await? })
}

// ---------------------------------------------------------------- goals

/// `GoalHelper::getStreakData` with the Q6 fix, on the goal's streak days
/// (ascending, distinct): the longest run of consecutive days (0 without
/// streaks), and the length of the run ending on the latest streak when
/// that is `today` (else 0).
fn streak_stats(days: &[NaiveDate], today: NaiveDate) -> (i64, i64) {
    let (mut max, mut run) = (0, 0);
    let mut previous: Option<NaiveDate> = None;
    for day in days {
        run = if previous.and_then(|p| p.succ_opt()) == Some(*day) { run + 1 } else { 1 };
        max = max.max(run);
        previous = Some(*day);
    }
    let current = if days.last() == Some(&today) { run } else { 0 };
    (max, current)
}

/// Today and the 6 days before it, oldest first, with whether each has a streak.
fn last_7_days(days: &[NaiveDate], today: NaiveDate) -> Vec<(NaiveDate, bool)> {
    (0..7).rev().map(|i| today - Duration::days(i)).map(|d| (d, days.binary_search(&d).is_ok())).collect()
}

fn streak_day(s: &streaks::Model) -> NaiveDate {
    s.happened_at.0.date()
}

/// The streaks of `goal_ids`, by `happened_at`.
async fn streaks_of<C: ConnectionTrait>(db: &C, goal_ids: Vec<Id>) -> ApiResult<HashMap<Id, Vec<streaks::Model>>> {
    let mut out: HashMap<Id, Vec<streaks::Model>> = HashMap::new();
    if goal_ids.is_empty() {
        return Ok(out);
    }
    for s in streaks::Entity::find()
        .filter(streaks::Column::GoalId.is_in(goal_ids))
        .order_by_asc(streaks::Column::HappenedAt)
        .order_by_asc(streaks::Column::Id)
        .all(db)
        .await?
    {
        out.entry(s.goal_id).or_default().push(s);
    }
    Ok(out)
}

fn distinct_days(streaks: &[streaks::Model]) -> Vec<NaiveDate> {
    let mut days: Vec<NaiveDate> = streaks.iter().map(streak_day).collect();
    days.dedup();
    days
}

fn goal_view(g: goals::Model, streaks: &[streaks::Model], today: NaiveDate) -> Goal {
    let days = distinct_days(streaks);
    let (max_streak, current_streak) = streak_stats(&days, today);
    Goal {
        id: g.id,
        contact_id: g.contact_id,
        name: g.name,
        active: g.active,
        max_streak,
        current_streak,
        last_7_days: last_7_days(&days, today)
            .into_iter()
            .map(|(date, has_streak)| GoalLast7Day { date, has_streak })
            .collect(),
        created_at: ts(g.created_at),
        updated_at: ts(g.updated_at),
    }
}

async fn goals_view<C: ConnectionTrait>(db: &C, rows: Vec<goals::Model>) -> ApiResult<Vec<Goal>> {
    let mut streaks = streaks_of(db, rows.iter().map(|g| g.id).collect()).await?;
    let today = today();
    Ok(rows
        .into_iter()
        .map(|g| {
            let s = streaks.remove(&g.id).unwrap_or_default();
            goal_view(g, &s, today)
        })
        .collect())
}

async fn one_goal<C: ConnectionTrait>(db: &C, goal: goals::Model) -> ApiResult<Goal> {
    goals_view(db, vec![goal]).await?.pop().ok_or_else(|| ApiError::internal("one goal in, one out"))
}

/// `Carbon::now()->subYear()->startOfMonth()`: 29 February overflows into March.
fn streaks_from(today: NaiveDate) -> NaiveDate {
    let year_ago = today
        .with_year(today.year() - 1)
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(today.year() - 1, 3, 1).expect("1 March exists"));
    year_ago.with_day(1).expect("the first of a month exists")
}

/// `GoalShowViewHelper::data`, raw.
async fn goal_detail<C: ConnectionTrait>(db: &C, g: goals::Model) -> ApiResult<GoalDetail> {
    let streaks = streaks_of(db, vec![g.id]).await?.remove(&g.id).unwrap_or_default();
    let today = today();
    let from = streaks_from(today);
    let days = distinct_days(&streaks);
    let (max_streak, current_streak) = streak_stats(&days, today);
    Ok(GoalDetail {
        id: g.id,
        contact_id: g.contact_id,
        name: g.name,
        active: g.active,
        max_streak,
        current_streak,
        last_7_days: last_7_days(&days, today)
            .into_iter()
            .map(|(date, has_streak)| GoalDetailLast7Day { date, has_streak })
            .collect(),
        created_at: ts(g.created_at),
        updated_at: ts(g.updated_at),
        streaks_from: from,
        streaks_to: today,
        streaks: streaks
            .into_iter()
            .filter(|s| (from..=today).contains(&streak_day(s)))
            .map(|s| Streak { id: s.id, goal_id: s.goal_id, happened_at: streak_day(&s), created_at: ts(s.created_at) })
            .collect(),
    })
}

/// The goal of the path: one of the contact's goals.
async fn path_goal(state: &AppState, contact_id: Uuid, goal_id: Id) -> ApiResult<goals::Model> {
    goals::Entity::find_by_id(goal_id)
        .filter(goals::Column::ContactId.eq(contact_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// The goal's streak on `date` (`whereDate('happened_at', $date)`).
async fn streak_on(state: &AppState, goal_id: Id, date: NaiveDate) -> ApiResult<Option<streaks::Model>> {
    let start = Timestamp(date.and_time(NaiveTime::MIN));
    Ok(streaks::Entity::find()
        .filter(streaks::Column::GoalId.eq(goal_id))
        .filter(streaks::Column::HappenedAt.gte(start))
        .filter(streaks::Column::HappenedAt.lt(Timestamp(start.0 + Duration::days(1))))
        .one(&state.db)
        .await?)
}

/// `ToggleStreak` on `date`, when the goal's streak on that day isn't
/// already `wanted` (the PUT and DELETE are idempotent).
async fn set_streak(
    state: &AppState,
    id: &crate::http::session::Identity,
    vault_id: Uuid,
    contact_id: Uuid,
    goal_id: Id,
    date: NaiveDate,
    wanted: bool,
) -> ApiResult<Goal> {
    let contact = path_contact(state, vault_id, contact_id).await?;
    let goal = path_goal(state, contact.id, goal_id).await?;
    if streak_on(state, goal.id, date).await?.is_some() != wanted {
        let tx = state.db.begin().await?;
        ToggleStreak {
            account_id: id.user.account_id,
            vault_id,
            author_id: id.user.id,
            contact_id: contact.id,
            goal_id: Some(goal.id),
            happened_at: date.format("%Y-%m-%d").to_string(),
        }
        .execute(&tx)
        .await?;
        tx.commit().await?;
    }
    one_goal(&state.db, goal).await
}

/// Goals block of the contact page: the active goals and how many are inactive.
pub async fn goals_module(state: &AppState, ctx: &ModuleContext) -> ApiResult<GoalsModule> {
    let rows = goals::Entity::find()
        .filter(goals::Column::ContactId.eq(ctx.contact.id))
        .order_by_asc(goals::Column::Id)
        .all(&state.db)
        .await?;
    let (active, inactive): (Vec<_>, Vec<_>) = rows.into_iter().partition(|g| g.active);
    Ok(GoalsModule { goals: goals_view(&state.db, active).await?, inactive_goals_count: inactive.len() as i64 })
}

// ---------------------------------------------------------------- labels

fn label_view(l: labels::Model) -> Label {
    Label {
        id: l.id,
        vault_id: l.vault_id,
        name: l.name,
        slug: l.slug,
        description: l.description,
        bg_color: l.bg_color,
        text_color: l.text_color,
        contacts_count: None,
        created_at: ts(l.created_at),
        updated_at: ts(l.updated_at),
    }
}

/// `$contact->labels`, by id.
async fn contact_labels<C: ConnectionTrait>(db: &C, contact_id: Uuid) -> ApiResult<Vec<Label>> {
    let ids: Vec<Id> = contact_label::Entity::find()
        .filter(contact_label::Column::ContactId.eq(contact_id))
        .all(db)
        .await?
        .into_iter()
        .map(|l| l.label_id)
        .collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows =
        labels::Entity::find().filter(labels::Column::Id.is_in(ids)).order_by_asc(labels::Column::Id).all(db).await?;
    Ok(rows.into_iter().map(label_view).collect())
}

/// Labels block of the contact page.
pub async fn labels_module(state: &AppState, ctx: &ModuleContext) -> ApiResult<LabelsModule> {
    Ok(LabelsModule { labels: contact_labels(&state.db, ctx.contact.id).await? })
}

// ---------------------------------------------------------------- reminders

const REMINDER_TYPES: [&str; 4] = [TYPE_ONE_TIME, TYPE_RECURRING_DAY, TYPE_RECURRING_MONTH, TYPE_RECURRING_YEAR];

/// The date `ScheduleContactReminderForUser` schedules the reminder on:
/// its date (year 1900 when it has none) if it is after `today`, else its
/// day and month this year if that is after `today`, else next year.
fn next_occurrence(day: Option<i32>, month: Option<i32>, year: Option<i32>, today: NaiveDate) -> Option<NaiveDate> {
    let (Some(month @ 0..=12), Some(day @ 0..=31)) = (month, day) else { return None };
    let year = year.filter(|y| *y != 0).unwrap_or(1900);
    // `Carbon::parse`: month 0 and day 0 roll back like PHP's `setDate`.
    let first = NaiveDate::from_ymd_opt(year + (month - 1).div_euclid(12), ((month - 1).rem_euclid(12) + 1) as u32, 1)?;
    let mut date = first.checked_add_signed(Duration::days(i64::from(day) - 1))?;
    if date <= today {
        date = set_date(today.year(), date.month(), date.day())?;
        if date <= today {
            date = set_date(today.year() + 1, date.month(), date.day())?;
        }
    }
    Some(date)
}

fn reminder_view(r: contact_reminders::Model, today: NaiveDate) -> ContactReminder {
    ContactReminder {
        next_occurrence: next_occurrence(r.day, r.month, r.year, today),
        day: r.day.map(i64::from),
        month: r.month.map(i64::from),
        year: r.year.map(i64::from),
        id: r.id,
        contact_id: r.contact_id,
        label: r.label,
        r#type: r.r#type,
        frequency_number: r.frequency_number.map(i64::from),
        last_triggered_at: r.last_triggered_at,
        number_times_triggered: i64::from(r.number_times_triggered),
        created_at: ts(r.created_at),
        updated_at: ts(r.updated_at),
    }
}

/// `$contact->reminders()->orderBy('month')->orderBy('day')`.
async fn contact_reminders_list<C: ConnectionTrait>(db: &C, contact_id: Uuid) -> ApiResult<Vec<ContactReminder>> {
    let rows = contact_reminders::Entity::find()
        .filter(contact_reminders::Column::ContactId.eq(contact_id))
        .order_by_asc(contact_reminders::Column::Month)
        .order_by_asc(contact_reminders::Column::Day)
        .order_by_asc(contact_reminders::Column::Id)
        .all(db)
        .await?;
    let today = today();
    Ok(rows.into_iter().map(|r| reminder_view(r, today)).collect())
}

/// The reminder's date: day 1–31, month 1–12, an optional year, and a full
/// date that exists.
fn check_reminder_date(v: &mut Validator, day: Option<i64>, month: Option<i64>, year: Option<i64>) {
    v.between("day", day, 1, 31);
    v.between("month", month, 1, 12);
    v.between("year", year, 1, MAX_YEAR);
    if let (Some(d), Some(m), Some(y)) = (day, month, year)
        && !v.has("day")
        && !v.has("month")
        && !v.has("year")
        && NaiveDate::from_ymd_opt(y as i32, m as u32, d as u32).is_none()
    {
        v.fail("day", "date", &[]);
    }
}

/// Reminders block of the contact page.
pub async fn reminders_module(state: &AppState, ctx: &ModuleContext) -> ApiResult<RemindersModule> {
    Ok(RemindersModule { reminders: contact_reminders_list(&state.db, ctx.contact.id).await? })
}

// ---------------------------------------------------------------- addresses

fn address_type_view(t: address_types::Model) -> AddressType {
    AddressType { name: t.name, name_translation_key: t.name_translation_key, id: t.id, r#type: t.r#type }
}

async fn address_types_of<C: ConnectionTrait>(
    db: &C,
    rows: &[addresses::Model],
) -> ApiResult<HashMap<Id, address_types::Model>> {
    let ids: Vec<Id> = rows.iter().filter_map(|a| a.address_type_id).collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(address_types::Entity::find()
        .filter(address_types::Column::Id.is_in(ids))
        .all(db)
        .await?
        .into_iter()
        .map(|t| (t.id, t))
        .collect())
}

fn address_view(a: addresses::Model, types: &HashMap<Id, address_types::Model>) -> Address {
    Address {
        id: a.id,
        vault_id: a.vault_id,
        address_type: a.address_type_id.and_then(|id| types.get(&id).cloned()).map(address_type_view),
        line_1: a.line_1,
        line_2: a.line_2,
        city: a.city,
        province: a.province,
        postal_code: a.postal_code,
        country: a.country,
        latitude: a.latitude,
        longitude: a.longitude,
        created_at: ts(a.created_at),
        updated_at: ts(a.updated_at),
    }
}

fn contact_address_view(
    a: addresses::Model,
    is_past_address: bool,
    types: &HashMap<Id, address_types::Model>,
) -> ContactAddress {
    let a = address_view(a, types);
    ContactAddress {
        id: a.id,
        vault_id: a.vault_id,
        address_type: a.address_type,
        line_1: a.line_1,
        line_2: a.line_2,
        city: a.city,
        province: a.province,
        postal_code: a.postal_code,
        country: a.country,
        latitude: a.latitude,
        longitude: a.longitude,
        created_at: a.created_at,
        updated_at: a.updated_at,
        is_past_address,
    }
}

/// `$contact->addresses()` (optionally `wherePivot('is_past_address', …)`), by id.
async fn contact_addresses<C: ConnectionTrait>(
    db: &C,
    contact_id: Uuid,
    is_past_address: Option<bool>,
) -> ApiResult<Vec<ContactAddress>> {
    let mut links = contact_address::Entity::find().filter(contact_address::Column::ContactId.eq(contact_id));
    if let Some(p) = is_past_address {
        links = links.filter(contact_address::Column::IsPastAddress.eq(p));
    }
    let past: HashMap<Id, bool> = links.all(db).await?.into_iter().map(|l| (l.address_id, l.is_past_address)).collect();
    if past.is_empty() {
        return Ok(Vec::new());
    }
    let rows = addresses::Entity::find()
        .filter(addresses::Column::Id.is_in(past.keys().copied().collect::<Vec<_>>()))
        .order_by_asc(addresses::Column::Id)
        .all(db)
        .await?;
    let types = address_types_of(db, &rows).await?;
    Ok(rows
        .into_iter()
        .map(|a| {
            let p = past.get(&a.id).copied().unwrap_or(false);
            contact_address_view(a, p, &types)
        })
        .collect())
}

/// The link of the path: the contact is linked to the address (404 otherwise).
async fn path_address_link(state: &AppState, contact_id: Uuid, address_id: Id) -> ApiResult<contact_address::Model> {
    contact_address::Entity::find()
        .filter(contact_address::Column::ContactId.eq(contact_id))
        .filter(contact_address::Column::AddressId.eq(address_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

async fn one_contact_address<C: ConnectionTrait>(
    db: &C,
    contact_id: Uuid,
    address_id: Id,
) -> ApiResult<ContactAddress> {
    contact_addresses(db, contact_id, None)
        .await?
        .into_iter()
        .find(|a| a.id == address_id)
        .ok_or_else(ApiError::not_found)
}

/// `address_type_id`: null, or an address type of the account.
async fn address_type_id(
    state: &AppState,
    v: &mut Validator,
    account_id: Uuid,
    id: Option<i64>,
) -> ApiResult<Option<Id>> {
    let Some(id) = id.map(Id) else { return Ok(None) };
    let found = address_types::Entity::find_by_id(id)
        .filter(address_types::Column::AccountId.eq(account_id))
        .one(&state.db)
        .await?;
    if found.is_none() {
        v.fail("address_type_id", "exists", &[]);
    }
    Ok(Some(id))
}

/// The text fields of an address: trimmed, at most 255 characters.
fn address_text(v: &mut Validator, field: &str, value: Option<String>) -> Option<String> {
    let value = clean(value);
    v.max_len(field, value.as_deref(), 255);
    value
}

fn check_coordinates(v: &mut Validator, latitude: Option<f64>, longitude: Option<f64>) {
    if latitude.is_some_and(|l| !(-90.0..=90.0).contains(&l)) {
        v.fail("latitude", "between.numeric", &[("min", "-90"), ("max", "90")]);
    }
    if longitude.is_some_and(|l| !(-180.0..=180.0).contains(&l)) {
        v.fail("longitude", "between.numeric", &[("min", "-180"), ("max", "180")]);
    }
}

/// Addresses block of the contact page.
pub async fn addresses_module(state: &AppState, ctx: &ModuleContext) -> ApiResult<AddressesModule> {
    let vault = addresses::Entity::find()
        .filter(addresses::Column::VaultId.eq(ctx.contact.vault_id))
        .order_by_asc(addresses::Column::Id)
        .all(&state.db)
        .await?;
    let types = address_types_of(&state.db, &vault).await?;
    Ok(AddressesModule {
        active_addresses: contact_addresses(&state.db, ctx.contact.id, Some(false)).await?,
        inactive_addresses: contact_addresses(&state.db, ctx.contact.id, Some(true)).await?,
        vault_addresses: vault.into_iter().map(|a| address_view(a, &types)).collect(),
    })
}

// ---------------------------------------------------------------- contact information

/// `config('app.contact_information_groups')`, in display order.
const INFORMATION_GROUPS: [(&str, &str); 4] = [
    ("email", "Email address"),
    ("phone", "Phone number"),
    ("IMPP", "Instant messaging"),
    ("X-SOCIAL-PROFILE", "Social profile"),
];

/// `config('app.contact_information_kinds')`.
const INFORMATION_KINDS: [(&str, &[(&str, &str)]); 2] = [
    ("email", &[("work", "🏢 Work"), ("home", "🏡 Home"), ("personal", "🧑🏼 Personal"), ("other", "❔ Other")]),
    (
        "phone",
        &[
            ("work", "🏢 Work"),
            ("home", "🏡 Home"),
            ("cell", "📱 Mobile"),
            ("fax", "📠 Fax"),
            ("pager", "📟 Pager"),
            ("other", "❔ Other"),
        ],
    ),
];

/// `config('app.social_protocols')`: name translation key, link prefix, type.
const SOCIAL_PROTOCOLS: [(&str, &str, &str); 11] = [
    ("Facebook", "https://www.facebook.com/", "X-SOCIAL-PROFILE"),
    ("Whatsapp", "https://wa.me/", "X-SOCIAL-PROFILE"),
    ("Telegram", "https://t.me/", "IMPP"),
    ("LinkedIn", "https://www.linkedin.com/in/", "X-SOCIAL-PROFILE"),
    ("Instagram", "https://www.instagram.com/", "X-SOCIAL-PROFILE"),
    ("Twitter", "https://twitter.com/", "IMPP"),
    ("Hangouts", "https://hangouts.google.com/chat/person/", "IMPP"),
    ("Mastodon", "", "X-SOCIAL-PROFILE"),
    ("Bluesky", "https://bsky.app/profile/", "X-SOCIAL-PROFILE"),
    ("Threads", "https://www.threads.net/@", "X-SOCIAL-PROFILE"),
    ("GitHub", "https://github.com/", "X-SOCIAL-PROFILE"),
];

fn information_type_view(t: contact_information_types::Model) -> ContactInformationType {
    ContactInformationType {
        name: t.name,
        name_translation_key: t.name_translation_key,
        id: t.id,
        protocol: t.protocol,
        r#type: t.r#type,
        can_be_deleted: t.can_be_deleted,
    }
}

/// `rows` with their type (a row whose type is gone is left out).
async fn with_types<C: ConnectionTrait>(
    db: &C,
    rows: Vec<contact_information::Model>,
) -> ApiResult<Vec<(contact_information::Model, contact_information_types::Model)>> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let types: HashMap<Id, contact_information_types::Model> = contact_information_types::Entity::find()
        .filter(contact_information_types::Column::Id.is_in(rows.iter().map(|r| r.type_id).collect::<Vec<_>>()))
        .all(db)
        .await?
        .into_iter()
        .map(|t| (t.id, t))
        .collect();
    Ok(rows.into_iter().filter_map(|r| types.get(&r.type_id).cloned().map(|t| (r, t))).collect())
}

fn information_view(i: contact_information::Model, t: contact_information_types::Model) -> ContactInformation {
    ContactInformation {
        id: i.id,
        contact_id: i.contact_id,
        r#type: information_type_view(t),
        data: i.data,
        kind: i.kind,
        created_at: ts(i.created_at),
        updated_at: ts(i.updated_at),
    }
}

/// `$contact->contactInformations` with their types, by id.
async fn contact_informations<C: ConnectionTrait>(
    db: &C,
    contact_id: Uuid,
) -> ApiResult<Vec<(contact_information::Model, contact_information_types::Model)>> {
    let rows = contact_information::Entity::find()
        .filter(contact_information::Column::ContactId.eq(contact_id))
        .order_by_asc(contact_information::Column::Id)
        .all(db)
        .await?;
    with_types(db, rows).await
}

async fn one_information<C: ConnectionTrait>(db: &C, row: contact_information::Model) -> ApiResult<ContactInformation> {
    let (i, t) = with_types(db, vec![row]).await?.pop().ok_or_else(ApiError::not_found)?;
    Ok(information_view(i, t))
}

/// `type_id`: a contact information type of the account.
async fn information_type_id(state: &AppState, v: &mut Validator, account_id: Uuid, id: i64) -> ApiResult<Id> {
    let found = contact_information_types::Entity::find_by_id(Id(id))
        .filter(contact_information_types::Column::AccountId.eq(account_id))
        .one(&state.db)
        .await?;
    if found.is_none() {
        v.fail("type_id", "exists", &[]);
    }
    Ok(Id(id))
}

/// Contact information block of the contact page
/// (`ModuleContactInformationViewHelper::data`): the contact's items by
/// group, and the static tables of `config/app.php` untranslated (the kinds
/// in the order of their names in the request locale, as `sortByCollator`).
pub async fn contact_information_module(state: &AppState, ctx: &ModuleContext) -> ApiResult<ContactInformationModule> {
    let mut grouped: BTreeMap<String, Vec<ContactInformation>> = BTreeMap::new();
    for (i, t) in contact_informations(&state.db, ctx.contact.id).await? {
        grouped.entry(t.r#type.clone().unwrap_or_default()).or_default().push(information_view(i, t));
    }
    let locale = i18n::current();
    let mut kinds = serde_json::Map::new();
    for (group, list) in INFORMATION_KINDS {
        let mut list = list.to_vec();
        crate::text::sort_by_collator(&mut list, |(_, key)| i18n::t(&locale, key, &[]));
        let items = list.into_iter().map(|(id, key)| serde_json::json!({"id": id, "name_translation_key": key}));
        kinds.insert(group.to_owned(), serde_json::Value::Array(items.collect()));
    }
    Ok(ContactInformationModule {
        contact_information: serde_json::to_value(grouped).map_err(ApiError::internal)?,
        groups: INFORMATION_GROUPS
            .iter()
            .map(|(t, key)| ContactInformationModuleGroup {
                r#type: (*t).to_owned(),
                name_translation_key: (*key).to_owned(),
            })
            .collect(),
        kinds: serde_json::Value::Object(kinds),
        social_protocols: SOCIAL_PROTOCOLS
            .iter()
            .map(|(key, url, t)| ContactInformationModuleSocialProtocol {
                name_translation_key: (*key).to_owned(),
                url: (*url).to_owned(),
                r#type: (*t).to_owned(),
            })
            .collect(),
    })
}

// ---------------------------------------------------------------- loans

const LOAN_TYPES: [&str; 2] = ["object", "monetary"];

/// `ModuleLoanViewHelper::dtoLoan` of `rows`, raw: the distinct loaners and
/// loanees (not deleted, by id) with their hover cards.
async fn loans_view<C: ConnectionTrait>(db: &C, rows: Vec<loans::Model>) -> ApiResult<Vec<Loan>> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let links = contact_loan::Entity::find()
        .filter(contact_loan::Column::LoanId.is_in(rows.iter().map(|l| l.id).collect::<Vec<_>>()))
        .all(db)
        .await?;
    let currency_ids: Vec<Id> = rows.iter().filter_map(|l| l.currency_id).collect();
    let currencies: HashMap<Id, currencies::Model> = if currency_ids.is_empty() {
        HashMap::new()
    } else {
        currencies::Entity::find()
            .filter(currencies::Column::Id.is_in(currency_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|c| (c.id, c))
            .collect()
    };
    let mut out = Vec::new();
    for l in rows {
        let party = |pick: fn(&contact_loan::Model) -> Uuid| {
            let mut ids: Vec<Uuid> = links.iter().filter(|x| x.loan_id == l.id).map(pick).collect();
            ids.sort();
            ids.dedup();
            ids
        };
        let (loaner_ids, loanee_ids) = (party(|x| x.loaner_id), party(|x| x.loanee_id));
        let people: HashMap<Uuid, contacts::Model> = contacts::Entity::live()
            .filter(contacts::Column::Id.is_in(loaner_ids.iter().chain(&loanee_ids).copied().collect::<Vec<_>>()))
            .all(db)
            .await?
            .into_iter()
            .map(|c| (c.id, c))
            .collect();
        let loaners: Vec<contacts::Model> = loaner_ids.iter().filter_map(|i| people.get(i).cloned()).collect();
        let loanees: Vec<contacts::Model> = loanee_ids.iter().filter_map(|i| people.get(i).cloned()).collect();
        let split = loaners.len();
        let mut cards = ContactCard::load_many(db, loaners.into_iter().chain(loanees).collect()).await?;
        let loanees = cards.split_off(split);
        out.push(Loan {
            id: l.id,
            vault_id: l.vault_id,
            r#type: l.r#type,
            name: l.name,
            description: l.description,
            amount_lent: l.amount_lent.map(i64::from),
            currency: l.currency_id.and_then(|id| currencies.get(&id)).map(|c| Currency {
                id: c.id,
                code: c.code.clone(),
                name: currency_name(&c.code),
            }),
            loaned_at: l.loaned_at.map(|t| t.0.date()),
            settled: l.settled,
            settled_at: l.settled_at,
            loaners: cards,
            loanees,
            created_at: ts(l.created_at),
            updated_at: ts(l.updated_at),
        });
    }
    Ok(out)
}

async fn one_loan<C: ConnectionTrait>(db: &C, loan: loans::Model) -> ApiResult<Loan> {
    loans_view(db, vec![loan]).await?.pop().ok_or_else(|| ApiError::internal("one loan in, one out"))
}

/// The ids of the loans `contact_id` is a loaner or a loanee in.
async fn loan_ids_of<C: ConnectionTrait>(db: &C, contact_id: Uuid) -> ApiResult<Vec<Id>> {
    let mut ids: Vec<Id> = contact_loan::Entity::find()
        .filter(
            Condition::any()
                .add(contact_loan::Column::LoanerId.eq(contact_id))
                .add(contact_loan::Column::LoaneeId.eq(contact_id)),
        )
        .all(db)
        .await?
        .into_iter()
        .map(|l| l.loan_id)
        .collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

/// `loansAsLoaner` and `loansAsLoanee`, `sortBy('loaned_at')->unique('id')`
/// (loans without a date first), optionally only (un)settled ones.
async fn contact_loans<C: ConnectionTrait>(db: &C, contact_id: Uuid, settled: Option<bool>) -> ApiResult<Vec<Loan>> {
    let ids = loan_ids_of(db, contact_id).await?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut select = loans::Entity::find().filter(loans::Column::Id.is_in(ids));
    if let Some(s) = settled {
        select = select.filter(loans::Column::Settled.eq(s));
    }
    let mut rows = select.all(db).await?;
    rows.sort_by_key(|l| (l.loaned_at, l.id));
    loans_view(db, rows).await
}

/// F17: the loan of the path is a loan of the vault the contact of the path
/// is a loaner or a loanee in.
async fn path_loan(state: &AppState, vault_id: Uuid, contact_id: Uuid, loan_id: Id) -> ApiResult<loans::Model> {
    if !loan_ids_of(&state.db, contact_id).await?.contains(&loan_id) {
        return Err(ApiError::not_found());
    }
    loans::Entity::find_by_id(loan_id)
        .filter(loans::Column::VaultId.eq(vault_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// `loaner_ids` / `loanee_ids`: at least one, distinct, contacts of the vault.
async fn check_parties(
    state: &AppState,
    v: &mut Validator,
    field: &str,
    ids: Option<&[Uuid]>,
    vault_id: Uuid,
) -> ApiResult<()> {
    let Some(ids) = ids.filter(|i| !i.is_empty()) else {
        v.fail(field, "required", &[]);
        return Ok(());
    };
    let mut seen = HashSet::new();
    for (i, id) in ids.iter().enumerate() {
        if !seen.insert(*id) {
            v.fail(&format!("{field}[{i}]"), "distinct", &[]);
        } else if contacts::Entity::live()
            .filter(contacts::Column::Id.eq(*id))
            .filter(contacts::Column::VaultId.eq(vault_id))
            .one(&state.db)
            .await?
            .is_none()
        {
            v.fail(&format!("{field}[{i}]"), "exists", &[]);
        }
    }
    Ok(())
}

/// `currency_id`: null, or a currency.
async fn check_currency(state: &AppState, v: &mut Validator, id: Option<i64>) -> ApiResult<()> {
    if let Some(id) = id
        && currencies::Entity::find_by_id(Id(id)).one(&state.db).await?.is_none()
    {
        v.fail("currency_id", "exists", &[]);
    }
    Ok(())
}

/// `amount_lent` fits the column.
fn check_amount(v: &mut Validator, amount: Option<i64>) {
    v.between("amount_lent", amount, i64::from(i32::MIN), i64::from(i32::MAX));
}

/// Loans block of the contact page: the unsettled loans.
pub async fn loans_module(state: &AppState, ctx: &ModuleContext) -> ApiResult<LoansModule> {
    Ok(LoansModule { loans: contact_loans(&state.db, ctx.contact.id, Some(false)).await? })
}

// ---------------------------------------------------------------- job information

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

/// The contact's company (of its vault) and job position.
async fn job_information<C: ConnectionTrait>(db: &C, contact: &contacts::Model) -> ApiResult<JobInformation> {
    let company = match contact.company_id {
        Some(id) => companies::Entity::find_by_id(id)
            .filter(companies::Column::VaultId.eq(contact.vault_id))
            .one(db)
            .await?
            .map(company_view),
        None => None,
    };
    Ok(JobInformation { company, job_position: contact.job_position.clone() })
}

/// Job information block of the contact page.
pub async fn company_module(state: &AppState, ctx: &ModuleContext) -> ApiResult<CompanyModule> {
    let j = job_information(&state.db, &ctx.contact).await?;
    Ok(CompanyModule { company: j.company, job_position: j.job_position })
}

// ---------------------------------------------------------------- religion

/// The contact's religion (of the vault's account).
async fn contact_religion<C: ConnectionTrait>(
    db: &C,
    contact: &contacts::Model,
    account_id: Uuid,
) -> ApiResult<Option<Religion>> {
    let Some(id) = contact.religion_id else { return Ok(None) };
    Ok(religions::Entity::find_by_id(id).filter(religions::Column::AccountId.eq(account_id)).one(db).await?.map(|r| {
        Religion { id: r.id, name: r.name, translation_key: r.translation_key, position: r.position.map(i64::from) }
    }))
}

/// Religion block of the contact page.
pub async fn religions_module(state: &AppState, ctx: &ModuleContext) -> ApiResult<ReligionsModule> {
    Ok(ReligionsModule { religion: contact_religion(&state.db, &ctx.contact, ctx.vault.account_id).await? })
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/contacts/{contact_id}/important-dates",
    operation_id = "listContactImportantDates",
    tag = "Contact modules",
    summary = "List a contact's important dates",
    description = "Feeds the important dates page (R061) and module, ordered by id. The page's type dropdown comes from `listVaultContactImportantDateTypes`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "The contact's important dates.", body = ContactImportantDateList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R061"])), ("x-services" = json!([])))
)]
pub async fn list_contact_important_dates(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<ContactImportantDateList>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    Ok(Json(ContactImportantDateList { data: contact_important_dates(&state.db, contact.id).await? }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/contacts/{contact_id}/important-dates",
    operation_id = "createContactImportantDate",
    tag = "Contact modules",
    summary = "Add an important date to a contact",
    description = "Also sets the contact's `last_updated_at` and writes an `important_date_created` feed item (X012, X013). The form's \"Create a reminder\" option is a second call, `createContactReminder`, with the same label and date parts, `type` `recurring_year` or `one_time` and `frequency_number` 1.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    request_body = ContactImportantDateCreate,
    responses((status = 201, description = "The created date.", body = ContactImportantDate), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R062"])), ("x-services" = json!(["CreateContactImportantDate"])))
)]
pub async fn create_contact_important_date(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<ContactImportantDateCreate>,
) -> ApiResult<(StatusCode, Json<ContactImportantDate>)> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let label = clean(body.label);
    let mut v = Validator::new();
    if v.required("label", &label) {
        v.max_len("label", label.as_deref(), 255);
    }
    let type_id = date_type_id(&state, &mut v, vault_id, body.contact_important_date_type_id).await?;
    let (day, month, year) = (body.day.flatten(), body.month.flatten(), body.year.flatten());
    if present(&mut v, &[("day", body.day.is_some()), ("month", body.month.is_some()), ("year", body.year.is_some())]) {
        check_date_parts(&mut v, day, month, year);
    }
    v.finish()?;
    let tx = state.db.begin().await?;
    let date = CreateContactImportantDate {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        contact_important_date_type_id: type_id,
        label: label.unwrap_or_default(),
        day: day.map(|d| d as i32),
        month: month.map(|m| m as i32),
        year: year.map(|y| y as i32),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(one_important_date(&state.db, date).await?)))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/contacts/{contact_id}/important-dates/{important_date_id}",
    operation_id = "updateContactImportantDate",
    tag = "Contact modules",
    summary = "Edit an important date",
    description = "Writes an `important_date_updated` feed item and sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("important_date_id" = i64, Path)),
    request_body = ContactImportantDateUpdate,
    responses((status = 200, description = "The updated date.", body = ContactImportantDate), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R063"])), ("x-services" = json!(["UpdateContactImportantDate"])))
)]
pub async fn update_contact_important_date(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, important_date_id)): Path<(Uuid, Uuid, Id)>,
    Json(body): Json<ContactImportantDateUpdate>,
) -> ApiResult<Json<ContactImportantDate>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let current = contact_important_dates::Entity::live()
        .filter(contact_important_dates::Column::Id.eq(important_date_id))
        .filter(contact_important_dates::Column::ContactId.eq(contact.id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut v = Validator::new();
    let label = patched_text(&mut v, "label", body.label, &current.label, 255);
    let type_id = match body.contact_important_date_type_id {
        Some(t) => date_type_id(&state, &mut v, vault_id, t).await?,
        None => current.contact_important_date_type_id,
    };
    let parts = [("day", body.day), ("month", body.month), ("year", body.year)];
    let (day, month, year) = if parts.iter().any(|(_, p)| p.is_some()) {
        let given = parts.iter().filter(|(_, p)| p.is_some()).map(|(f, _)| *f).collect::<Vec<_>>().join(" / ");
        for (field, part) in &parts {
            if part.is_none() {
                v.fail(field, "required_with", &[("values", &given)]);
            }
        }
        let (d, m, y) = (body.day.flatten(), body.month.flatten(), body.year.flatten());
        if parts.iter().all(|(_, p)| p.is_some()) {
            check_date_parts(&mut v, d, m, y);
        }
        (d, m, y)
    } else {
        (current.day.map(i64::from), current.month.map(i64::from), current.year.map(i64::from))
    };
    v.finish()?;
    let tx = state.db.begin().await?;
    let date = UpdateContactImportantDate {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        contact_important_date_id: current.id,
        contact_important_date_type_id: type_id,
        label,
        day: day.map(|d| d as i32),
        month: month.map(|m| m as i32),
        year: year.map(|y| y as i32),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(one_important_date(&state.db, date).await?))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/contacts/{contact_id}/important-dates/{important_date_id}",
    operation_id = "deleteContactImportantDate",
    tag = "Contact modules",
    summary = "Delete an important date",
    description = "Soft-deletes the row (kept for CalDAV sync) and writes an `important_date_destroyed` feed item. Reminders created alongside are kept.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("important_date_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R064"])), ("x-services" = json!(["DestroyContactImportantDate"])))
)]
pub async fn delete_contact_important_date(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, important_date_id)): Path<(Uuid, Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let tx = state.db.begin().await?;
    DestroyContactImportantDate {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        contact_important_date_id: important_date_id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListContactGoalsQuery {
    /// Only active (`true`) or inactive (`false`) goals.
    pub active: Option<bool>,
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/contacts/{contact_id}/goals",
    operation_id = "listContactGoals",
    tag = "Contact modules",
    summary = "List a contact's goals",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ListContactGoalsQuery),
    responses((status = 200, description = "Goals, ordered by id.", body = GoalList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!([])), ("x-services" = json!([])))
)]
pub async fn list_contact_goals(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Query(query): Query<ListContactGoalsQuery>,
) -> ApiResult<Json<GoalList>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let mut select =
        goals::Entity::find().filter(goals::Column::ContactId.eq(contact.id)).order_by_asc(goals::Column::Id);
    if let Some(active) = query.active {
        select = select.filter(goals::Column::Active.eq(active));
    }
    Ok(Json(GoalList { data: goals_view(&state.db, select.all(&state.db).await?).await? }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/contacts/{contact_id}/goals",
    operation_id = "createContactGoal",
    tag = "Contact modules",
    summary = "Add a goal to a contact",
    description = "New goals are active. Writes a `goal_created` feed item and sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    request_body = GoalCreate,
    responses((status = 201, description = "The created goal.", body = Goal), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R070"])), ("x-services" = json!(["CreateGoal"])))
)]
pub async fn create_contact_goal(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<GoalCreate>,
) -> ApiResult<(StatusCode, Json<Goal>)> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let name = clean(body.name);
    let mut v = Validator::new();
    if v.required("name", &name) {
        v.max_len("name", name.as_deref(), 255);
    }
    v.finish()?;
    let tx = state.db.begin().await?;
    let goal =
        CreateGoal { account_id: id.user.account_id, vault_id, author_id: id.user.id, contact_id: contact.id, name }
            .execute(&tx)
            .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(one_goal(&state.db, goal).await?)))
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/contacts/{contact_id}/goals/{goal_id}",
    operation_id = "getContactGoal",
    tag = "Contact modules",
    summary = "Get a goal with its streaks of the last year",
    description = "Feeds the goal page (R069) and its streak calendar.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("goal_id" = i64, Path)),
    responses((status = 200, description = "The goal.", body = GoalDetail), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R069"])), ("x-services" = json!([])))
)]
pub async fn get_contact_goal(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, goal_id)): Path<(Uuid, Uuid, Id)>,
) -> ApiResult<Json<GoalDetail>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let goal = path_goal(&state, contact.id, goal_id).await?;
    Ok(Json(goal_detail(&state.db, goal).await?))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/contacts/{contact_id}/goals/{goal_id}",
    operation_id = "updateContactGoal",
    tag = "Contact modules",
    summary = "Rename a goal",
    description = "Writes a `goal_updated` feed item and sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("goal_id" = i64, Path)),
    request_body = GoalUpdate,
    responses((status = 200, description = "The updated goal.", body = Goal), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R071"])), ("x-services" = json!(["UpdateGoal"])))
)]
pub async fn update_contact_goal(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, goal_id)): Path<(Uuid, Uuid, Id)>,
    Json(body): Json<GoalUpdate>,
) -> ApiResult<Json<Goal>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let goal = path_goal(&state, contact.id, goal_id).await?;
    let mut v = Validator::new();
    let name = patched_text(&mut v, "name", body.name, &goal.name, 255);
    v.finish()?;
    let tx = state.db.begin().await?;
    let goal = UpdateGoal {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        goal_id: Some(goal.id),
        name: Some(name),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(one_goal(&state.db, goal).await?))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/contacts/{contact_id}/goals/{goal_id}",
    operation_id = "deleteContactGoal",
    tag = "Contact modules",
    summary = "Delete a goal and its streaks",
    description = "Writes a `goal_destroyed` feed item and sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("goal_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R073"])), ("x-services" = json!(["DestroyGoal"])))
)]
pub async fn delete_contact_goal(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, goal_id)): Path<(Uuid, Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let goal = path_goal(&state, contact.id, goal_id).await?;
    let tx = state.db.begin().await?;
    DestroyGoal {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        goal_id: goal.id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    put,
    path = "/vaults/{vault_id}/contacts/{contact_id}/goals/{goal_id}/streaks/{date}",
    operation_id = "setContactGoalStreak",
    tag = "Contact modules",
    summary = "Mark a day as done for a goal",
    description = "Idempotent; replaces the R072 toggle together with `deleteContactGoalStreak`. Sets `last_updated_at`. Returns the goal so the module can redraw its streak stats.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("goal_id" = i64, Path), ("date" = NaiveDate, Path)),
    responses((status = 200, description = "The goal with recomputed streak stats.", body = Goal), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R072"])), ("x-services" = json!(["ToggleStreak"])))
)]
pub async fn set_contact_goal_streak(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, goal_id, date)): Path<(Uuid, Uuid, Id, NaiveDate)>,
) -> ApiResult<Json<Goal>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    Ok(Json(set_streak(&state, &id, vault_id, contact_id, goal_id, date, true).await?))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/contacts/{contact_id}/goals/{goal_id}/streaks/{date}",
    operation_id = "deleteContactGoalStreak",
    tag = "Contact modules",
    summary = "Unmark a day for a goal",
    description = "Idempotent. Sets `last_updated_at`. Returns 200 with the goal rather than 204, so the module can redraw its streak stats in one call as R072 does today.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("goal_id" = i64, Path), ("date" = NaiveDate, Path)),
    responses((status = 200, description = "The goal with recomputed streak stats.", body = Goal), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R072"])), ("x-services" = json!(["ToggleStreak"])))
)]
pub async fn delete_contact_goal_streak(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, goal_id, date)): Path<(Uuid, Uuid, Id, NaiveDate)>,
) -> ApiResult<Json<Goal>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    Ok(Json(set_streak(&state, &id, vault_id, contact_id, goal_id, date, false).await?))
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/contacts/{contact_id}/labels",
    operation_id = "listContactLabels",
    tag = "Contact modules",
    summary = "List the labels assigned to a contact",
    description = "The vault's labels (for the picker) come from `listVaultLabels`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "The contact's labels.", body = ContactLabelList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!([])), ("x-services" = json!([])))
)]
pub async fn list_contact_labels(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<ContactLabelList>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    Ok(Json(ContactLabelList { data: contact_labels(&state.db, contact.id).await? }))
}

#[utoipa::path(
    put,
    path = "/vaults/{vault_id}/contacts/{contact_id}/labels/{label_id}",
    operation_id = "assignContactLabel",
    tag = "Contact modules",
    summary = "Assign a vault label to a contact",
    description = "Idempotent. Writes a `label_assigned` feed item and sets `last_updated_at`. R074 (type a new name in the module) becomes `createVaultLabel` with `bg_color` `bg-neutral-200` and `text_color` `text-neutral-800`, then this call.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("label_id" = i64, Path)),
    responses((status = 200, description = "The assigned label.", body = Label), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R074", "R075"])), ("x-services" = json!(["AssignLabel"])))
)]
pub async fn assign_contact_label(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, label_id)): Path<(Uuid, Uuid, Id)>,
) -> ApiResult<Json<Label>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let tx = state.db.begin().await?;
    let label = AssignLabel {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        label_id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(label_view(label)))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/contacts/{contact_id}/labels/{label_id}",
    operation_id = "unassignContactLabel",
    tag = "Contact modules",
    summary = "Remove a label from a contact",
    description = "The label stays in the vault. Writes a `label_removed` feed item and sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("label_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R076"])), ("x-services" = json!(["RemoveLabel"])))
)]
pub async fn unassign_contact_label(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, label_id)): Path<(Uuid, Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let tx = state.db.begin().await?;
    RemoveLabel { account_id: id.user.account_id, vault_id, author_id: id.user.id, contact_id: contact.id, label_id }
        .execute(&tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/contacts/{contact_id}/reminders",
    operation_id = "listContactReminders",
    tag = "Contact modules",
    summary = "List a contact's reminders",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "Reminders, ordered by `month` then `day`.", body = ContactReminderList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!([])), ("x-services" = json!([])))
)]
pub async fn list_contact_reminders(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<ContactReminderList>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    Ok(Json(ContactReminderList { data: contact_reminders_list(&state.db, contact.id).await? }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/contacts/{contact_id}/reminders",
    operation_id = "createContactReminder",
    tag = "Contact modules",
    summary = "Add a reminder to a contact",
    description = "Schedules the reminder on the notification channels of every user of the vault (`contact_reminder_scheduled`) and sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    request_body = ContactReminderCreate,
    responses((status = 201, description = "The created reminder.", body = ContactReminder), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R077"])), ("x-services" = json!(["CreateContactReminder", "ScheduleContactReminderForUser"])))
)]
pub async fn create_contact_reminder(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<ContactReminderCreate>,
) -> ApiResult<(StatusCode, Json<ContactReminder>)> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let label = clean(body.label);
    let year = body.year.flatten();
    let mut v = Validator::new();
    if v.required("label", &label) {
        v.max_len("label", label.as_deref(), 255);
    }
    v.required("day", &body.day);
    v.required("month", &body.month);
    present(&mut v, &[("year", body.year.is_some())]);
    check_reminder_date(&mut v, body.day, body.month, year);
    if v.required("type", &body.r#type) {
        v.one_of("type", body.r#type.as_deref(), &REMINDER_TYPES);
    }
    v.between("frequency_number", body.frequency_number, 1, i64::from(i32::MAX));
    v.finish()?;
    let tx = state.db.begin().await?;
    let reminder = CreateContactReminder {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        label: label.unwrap_or_default(),
        day: body.day.map(|d| d as i32),
        month: body.month.map(|m| m as i32),
        year: year.map(|y| y as i32),
        r#type: body.r#type.unwrap_or_default(),
        frequency_number: body.frequency_number.map(|f| f as i32),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(reminder_view(reminder, today()))))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/contacts/{contact_id}/reminders/{reminder_id}",
    operation_id = "updateContactReminder",
    tag = "Contact modules",
    summary = "Edit a reminder",
    description = "Drops the reminder's scheduled notifications and schedules it again for every user of the vault.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("reminder_id" = i64, Path)),
    request_body = ContactReminderUpdate,
    responses((status = 200, description = "The updated reminder.", body = ContactReminder), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R078"])), ("x-services" = json!(["UpdateContactReminder", "ScheduleContactReminderForUser"])))
)]
pub async fn update_contact_reminder(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, reminder_id)): Path<(Uuid, Uuid, Id)>,
    Json(body): Json<ContactReminderUpdate>,
) -> ApiResult<Json<ContactReminder>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let current = contact_reminders::Entity::find_by_id(reminder_id)
        .filter(contact_reminders::Column::ContactId.eq(contact.id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut v = Validator::new();
    let label = patched_text(&mut v, "label", body.label, &current.label, 255);
    let day = body.day.or(current.day.map(i64::from));
    let month = body.month.or(current.month.map(i64::from));
    let year = body.year.unwrap_or(current.year.map(i64::from));
    check_reminder_date(&mut v, day, month, year);
    let r#type = match body.r#type {
        Some(t) => {
            v.one_of("type", Some(&t), &REMINDER_TYPES);
            t
        }
        None => current.r#type.clone(),
    };
    let frequency_number = match body.frequency_number {
        Some(f) => {
            v.between("frequency_number", f, 1, i64::from(i32::MAX));
            f
        }
        None => current.frequency_number.map(i64::from),
    };
    v.finish()?;
    let tx = state.db.begin().await?;
    let reminder = UpdateContactReminder {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        contact_reminder_id: current.id,
        label,
        day: day.map(|d| d as i32),
        month: month.map(|m| m as i32),
        year: year.map(|y| y as i32),
        r#type,
        frequency_number: frequency_number.map(|f| f as i32),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(reminder_view(reminder, today())))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/contacts/{contact_id}/reminders/{reminder_id}",
    operation_id = "deleteContactReminder",
    tag = "Contact modules",
    summary = "Delete a reminder",
    description = "Its scheduled notifications go with it.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("reminder_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R079"])), ("x-services" = json!(["DestroyReminder"])))
)]
pub async fn delete_contact_reminder(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, reminder_id)): Path<(Uuid, Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let tx = state.db.begin().await?;
    DestroyReminder {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        contact_reminder_id: reminder_id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListContactAddressesQuery {
    pub is_past_address: Option<bool>,
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/contacts/{contact_id}/addresses",
    operation_id = "listContactAddresses",
    tag = "Contact modules",
    summary = "List a contact's addresses",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ListContactAddressesQuery),
    responses((status = 200, description = "The contact's addresses, ordered by id.", body = ContactAddressList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!([])), ("x-services" = json!([])))
)]
pub async fn list_contact_addresses(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Query(query): Query<ListContactAddressesQuery>,
) -> ApiResult<Json<ContactAddressList>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    Ok(Json(ContactAddressList { data: contact_addresses(&state.db, contact.id, query.is_past_address).await? }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/contacts/{contact_id}/addresses",
    operation_id = "createContactAddress",
    tag = "Contact modules",
    summary = "Add a new or existing vault address to a contact",
    description = "With `address_id`, links an existing address of the vault; otherwise creates the vault address from the body and links it. Composite because an address must not exist without a contact (deleting the last link deletes the address) and addresses have no vault-level endpoint. No geocoding. Writes an `address_created` feed item and sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    request_body = ContactAddressCreate,
    responses((status = 201, description = "The linked address.", body = ContactAddress), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 409, description = "State or uniqueness conflict (`conflict`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R080"])), ("x-services" = json!(["CreateAddress", "AssociateAddressToContact"])))
)]
pub async fn create_contact_address(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<ContactAddressCreate>,
) -> ApiResult<(StatusCode, Json<ContactAddress>)> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let is_past_address = body.is_past_address.unwrap_or(false);
    let (account_id, author_id) = (id.user.account_id, id.user.id);
    let mut v = Validator::new();
    let tx;
    let address_id = if let Some(address_id) = body.address_id.map(Id) {
        let fields = [
            ("address_type_id", body.address_type_id.is_some()),
            ("line_1", body.line_1.is_some()),
            ("line_2", body.line_2.is_some()),
            ("city", body.city.is_some()),
            ("province", body.province.is_some()),
            ("postal_code", body.postal_code.is_some()),
            ("country", body.country.is_some()),
            ("latitude", body.latitude.is_some()),
            ("longitude", body.longitude.is_some()),
        ];
        for (field, given) in fields {
            if given {
                v.fail(field, "missing_with", &[("values", "address id")]);
            }
        }
        let in_vault = addresses::Entity::find_by_id(address_id)
            .filter(addresses::Column::VaultId.eq(vault_id))
            .one(&state.db)
            .await?
            .is_some();
        if !in_vault {
            v.fail("address_id", "exists", &[]);
        }
        v.finish()?;
        if path_address_link(&state, contact.id, address_id).await.is_ok() {
            return Err(ApiError::conflict("The address is already linked to the contact."));
        }
        tx = state.db.begin().await?;
        address_id
    } else {
        let address_type_id = address_type_id(&state, &mut v, account_id, body.address_type_id).await?;
        let line_1 = address_text(&mut v, "line_1", body.line_1);
        let line_2 = address_text(&mut v, "line_2", body.line_2);
        let city = address_text(&mut v, "city", body.city);
        let province = address_text(&mut v, "province", body.province);
        let postal_code = address_text(&mut v, "postal_code", body.postal_code);
        let country = address_text(&mut v, "country", body.country);
        check_coordinates(&mut v, body.latitude, body.longitude);
        v.finish()?;
        tx = state.db.begin().await?;
        CreateAddress {
            account_id,
            vault_id,
            author_id,
            address_type_id,
            line_1,
            line_2,
            city,
            province,
            postal_code,
            country,
            latitude: body.latitude,
            longitude: body.longitude,
        }
        .execute(&tx)
        .await?
        .id
    };
    AssociateAddressToContact { account_id, vault_id, author_id, contact_id: contact.id, address_id, is_past_address }
        .execute(&tx)
        .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(one_contact_address(&state.db, contact.id, address_id).await?)))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/contacts/{contact_id}/addresses/{address_id}",
    operation_id = "updateContactAddress",
    tag = "Contact modules",
    summary = "Edit an address and the contact's link to it",
    description = "Address fields change the shared vault address, so every contact linked to it sees the change; `is_past_address` changes only this contact's link.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("address_id" = i64, Path)),
    request_body = ContactAddressUpdate,
    responses((status = 200, description = "The updated address.", body = ContactAddress), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R081"])), ("x-services" = json!(["UpdateAddress"])))
)]
pub async fn update_contact_address(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, address_id)): Path<(Uuid, Uuid, Id)>,
    Json(body): Json<ContactAddressUpdate>,
) -> ApiResult<Json<ContactAddress>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let link = path_address_link(&state, contact.id, address_id).await?;
    let address = addresses::Entity::find_by_id(address_id)
        .filter(addresses::Column::VaultId.eq(vault_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let fields_given = body.address_type_id.is_some()
        || body.line_1.is_some()
        || body.line_2.is_some()
        || body.city.is_some()
        || body.province.is_some()
        || body.postal_code.is_some()
        || body.country.is_some()
        || body.latitude.is_some()
        || body.longitude.is_some();
    let mut v = Validator::new();
    let address_type_id = match body.address_type_id {
        Some(t) => address_type_id(&state, &mut v, id.user.account_id, t).await?,
        None => address.address_type_id,
    };
    let mut text = |field: &str, value: Option<Option<String>>, current: &Option<String>| match value {
        Some(value) => address_text(&mut v, field, value),
        None => current.clone(),
    };
    let line_1 = text("line_1", body.line_1, &address.line_1);
    let line_2 = text("line_2", body.line_2, &address.line_2);
    let city = text("city", body.city, &address.city);
    let province = text("province", body.province, &address.province);
    let postal_code = text("postal_code", body.postal_code, &address.postal_code);
    let country = text("country", body.country, &address.country);
    let latitude = body.latitude.unwrap_or(address.latitude);
    let longitude = body.longitude.unwrap_or(address.longitude);
    check_coordinates(&mut v, latitude, longitude);
    v.finish()?;
    let tx = state.db.begin().await?;
    if fields_given {
        UpdateAddress {
            account_id: id.user.account_id,
            vault_id,
            author_id: id.user.id,
            address_id,
            address_type_id,
            line_1,
            line_2,
            city,
            province,
            postal_code,
            country,
            latitude,
            longitude,
        }
        .execute(&tx)
        .await?;
    }
    if let Some(is_past_address) = body.is_past_address {
        // `ContactModuleAddressController@update`: `updateExistingPivot`.
        let mut link: contact_address::ActiveModel = link.into();
        link.is_past_address = Set(is_past_address);
        link.update(&tx).await?;
    }
    tx.commit().await?;
    Ok(Json(one_contact_address(&state.db, contact.id, address_id).await?))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/contacts/{contact_id}/addresses/{address_id}",
    operation_id = "deleteContactAddress",
    tag = "Contact modules",
    summary = "Remove an address from a contact",
    description = "Unlinks the address; deletes it when no other contact is linked to it. Writes an `address_destroyed` feed item and sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("address_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R082"])), ("x-services" = json!(["RemoveAddressFromContact"])))
)]
pub async fn delete_contact_address(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, address_id)): Path<(Uuid, Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    path_address_link(&state, contact.id, address_id).await?;
    let tx = state.db.begin().await?;
    RemoveAddressFromContact {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        address_id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/contacts/{contact_id}/contact-information",
    operation_id = "listContactInformation",
    tag = "Contact modules",
    summary = "List a contact's emails, phones and profiles",
    description = "The types for the form come from `listContactInformationTypes`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "Contact information, ordered by id.", body = ContactInformationList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!([])), ("x-services" = json!([])))
)]
pub async fn list_contact_information(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<ContactInformationList>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let data = contact_informations(&state.db, contact.id).await?;
    Ok(Json(ContactInformationList { data: data.into_iter().map(|(i, t)| information_view(i, t)).collect() }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/contacts/{contact_id}/contact-information",
    operation_id = "createContactInformation",
    tag = "Contact modules",
    summary = "Add an email, phone or profile to a contact",
    description = "Writes a `contact_information_created` feed item and sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    request_body = ContactInformationCreate,
    responses((status = 201, description = "The created item.", body = ContactInformation), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R084"])), ("x-services" = json!(["CreateContactInformation"])))
)]
pub async fn create_contact_information(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<ContactInformationCreate>,
) -> ApiResult<(StatusCode, Json<ContactInformation>)> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let data = clean(body.data);
    let kind = clean(body.kind);
    let mut v = Validator::new();
    let type_id = match body.type_id {
        Some(t) => Some(information_type_id(&state, &mut v, id.user.account_id, t).await?),
        None => {
            v.fail("type_id", "required", &[]);
            None
        }
    };
    if v.required("data", &data) {
        v.max_len("data", data.as_deref(), 255);
    }
    v.max_len("kind", kind.as_deref(), 255);
    v.finish()?;
    let tx = state.db.begin().await?;
    let info = CreateContactInformation {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        contact_information_type_id: type_id.unwrap_or(Id(0)),
        contact_information_kind: kind,
        data: data.unwrap_or_default(),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(one_information(&state.db, info).await?)))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/contacts/{contact_id}/contact-information/{contact_information_id}",
    operation_id = "updateContactInformation",
    tag = "Contact modules",
    summary = "Edit an email, phone or profile",
    description = "Writes a `contact_information_updated` feed item and sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("contact_information_id" = i64, Path)),
    request_body = ContactInformationUpdate,
    responses((status = 200, description = "The updated item.", body = ContactInformation), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R085"])), ("x-services" = json!(["UpdateContactInformation"])))
)]
pub async fn update_contact_information(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, contact_information_id)): Path<(Uuid, Uuid, Id)>,
    Json(body): Json<ContactInformationUpdate>,
) -> ApiResult<Json<ContactInformation>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let current = contact_information::Entity::find_by_id(contact_information_id)
        .filter(contact_information::Column::ContactId.eq(contact.id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut v = Validator::new();
    let type_id = match body.type_id {
        Some(t) => information_type_id(&state, &mut v, id.user.account_id, t).await?,
        None => current.type_id,
    };
    let kind = match body.kind {
        Some(k) => {
            let k = clean(k);
            v.max_len("kind", k.as_deref(), 255);
            k
        }
        None => current.kind.clone(),
    };
    let data = patched_text(&mut v, "data", body.data, &current.data, 255);
    v.finish()?;
    let tx = state.db.begin().await?;
    let info = UpdateContactInformation {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        contact_information_type_id: type_id,
        contact_information_id: current.id,
        contact_information_kind: kind,
        data,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(one_information(&state.db, info).await?))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/contacts/{contact_id}/contact-information/{contact_information_id}",
    operation_id = "deleteContactInformation",
    tag = "Contact modules",
    summary = "Delete an email, phone or profile",
    description = "Writes a `contact_information_destroyed` feed item and sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("contact_information_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R086"])), ("x-services" = json!(["DestroyContactInformation"])))
)]
pub async fn delete_contact_information(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, contact_information_id)): Path<(Uuid, Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let tx = state.db.begin().await?;
    DestroyContactInformation {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        contact_information_id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListContactLoansQuery {
    pub settled: Option<bool>,
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/contacts/{contact_id}/loans",
    operation_id = "listContactLoans",
    tag = "Contact modules",
    summary = "List the loans a contact is a loaner or loanee in",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ListContactLoansQuery),
    responses((status = 200, description = "Loans, ordered by `loaned_at`.", body = LoanList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!([])), ("x-services" = json!([])))
)]
pub async fn list_contact_loans(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Query(query): Query<ListContactLoansQuery>,
) -> ApiResult<Json<LoanList>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    Ok(Json(LoanList { data: contact_loans(&state.db, contact.id, query.settled).await? }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/contacts/{contact_id}/loans",
    operation_id = "createContactLoan",
    tag = "Contact modules",
    summary = "Record a loan",
    description = "The loan belongs to the vault and links every loaner to every loanee (`contact_loan`). The contact of the path must be one of them. Sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    request_body = LoanCreate,
    responses((status = 201, description = "The created loan.", body = Loan), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R087"])), ("x-services" = json!(["CreateLoan"])))
)]
pub async fn create_contact_loan(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<LoanCreate>,
) -> ApiResult<(StatusCode, Json<Loan>)> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let name = clean(body.name);
    let description = clean(body.description);
    let mut v = Validator::new();
    if v.required("type", &body.r#type) {
        v.one_of("type", body.r#type.as_deref(), &LOAN_TYPES);
    }
    if v.required("name", &name) {
        v.max_len("name", name.as_deref(), 255);
    }
    v.max_len("description", description.as_deref(), 65535);
    check_amount(&mut v, body.amount_lent);
    check_currency(&state, &mut v, body.currency_id).await?;
    check_parties(&state, &mut v, "loaner_ids", body.loaner_ids.as_deref(), vault_id).await?;
    check_parties(&state, &mut v, "loanee_ids", body.loanee_ids.as_deref(), vault_id).await?;
    let (loaner_ids, loanee_ids) = (body.loaner_ids.unwrap_or_default(), body.loanee_ids.unwrap_or_default());
    if !loaner_ids.is_empty()
        && !loanee_ids.is_empty()
        && !loaner_ids.contains(&contact.id)
        && !loanee_ids.contains(&contact.id)
    {
        // The contact of the path takes part in the loan.
        v.fail("loaner_ids", "in", &[]);
    }
    v.finish()?;
    let tx = state.db.begin().await?;
    let loan = CreateLoan {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        currency_id: body.currency_id.map(Id),
        r#type: body.r#type.unwrap_or_default(),
        name: name.unwrap_or_default(),
        description,
        loaner_ids,
        loanee_ids,
        amount_lent: body.amount_lent.map(|a| a as i32),
        loaned_at: body.loaned_at.map(|d| d.format("%Y-%m-%d").to_string()),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(one_loan(&state.db, loan).await?)))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/contacts/{contact_id}/loans/{loan_id}",
    operation_id = "updateContactLoan",
    tag = "Contact modules",
    summary = "Edit a loan, or mark it settled or unsettled",
    description = "Sending `loaner_ids`/`loanee_ids` replaces the links. Changing `settled` replaces the R089 toggle and sets `settled_at` to now. Sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("loan_id" = i64, Path)),
    request_body = LoanUpdate,
    responses((status = 200, description = "The updated loan.", body = Loan), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R088", "R089"])), ("x-services" = json!(["UpdateLoan", "ToggleLoan"])))
)]
pub async fn update_contact_loan(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, loan_id)): Path<(Uuid, Uuid, Id)>,
    Json(body): Json<LoanUpdate>,
) -> ApiResult<Json<Loan>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let loan = path_loan(&state, vault_id, contact.id, loan_id).await?;
    let edit = body.r#type.is_some()
        || body.name.is_some()
        || body.description.is_some()
        || body.amount_lent.is_some()
        || body.currency_id.is_some()
        || body.loaned_at.is_some()
        || body.loaner_ids.is_some()
        || body.loanee_ids.is_some();
    let mut v = Validator::new();
    let r#type = match body.r#type {
        Some(t) => {
            v.one_of("type", Some(&t), &LOAN_TYPES);
            t
        }
        None => loan.r#type.clone(),
    };
    let name = patched_text(&mut v, "name", body.name, &loan.name, 255);
    let description = match body.description {
        Some(d) => {
            let d = clean(d);
            v.max_len("description", d.as_deref(), 65535);
            d
        }
        None => loan.description.clone(),
    };
    let amount_lent = match body.amount_lent {
        Some(a) => {
            check_amount(&mut v, a);
            a
        }
        None => loan.amount_lent.map(i64::from),
    };
    let currency_id = match body.currency_id {
        Some(c) => {
            check_currency(&state, &mut v, c).await?;
            c.map(Id)
        }
        None => loan.currency_id,
    };
    let loaned_at = body.loaned_at.unwrap_or(loan.loaned_at.map(|t| t.0.date()));
    let links = contact_loan::Entity::find().filter(contact_loan::Column::LoanId.eq(loan.id)).all(&state.db).await?;
    let current = |pick: fn(&contact_loan::Model) -> Uuid| {
        let mut ids: Vec<Uuid> = links.iter().map(pick).collect();
        ids.sort();
        ids.dedup();
        ids
    };
    let loaner_ids = match body.loaner_ids {
        Some(ids) => {
            check_parties(&state, &mut v, "loaner_ids", Some(&ids), vault_id).await?;
            ids
        }
        None => current(|l| l.loaner_id),
    };
    let loanee_ids = match body.loanee_ids {
        Some(ids) => {
            check_parties(&state, &mut v, "loanee_ids", Some(&ids), vault_id).await?;
            ids
        }
        None => current(|l| l.loanee_id),
    };
    v.finish()?;
    let tx = state.db.begin().await?;
    if edit {
        UpdateLoan {
            account_id: id.user.account_id,
            vault_id,
            author_id: id.user.id,
            contact_id: contact.id,
            loan_id: loan.id,
            currency_id,
            r#type,
            name,
            description,
            loaner_ids,
            loanee_ids,
            amount_lent: amount_lent.map(|a| a as i32),
            loaned_at: loaned_at.map(|d| d.format("%Y-%m-%d").to_string()),
        }
        .execute(&tx)
        .await?;
    }
    if let Some(settled) = body.settled
        && settled != loan.settled
    {
        ToggleLoan {
            account_id: id.user.account_id,
            vault_id,
            author_id: id.user.id,
            contact_id: contact.id,
            loan_id: loan.id,
        }
        .execute(&tx)
        .await?;
    }
    tx.commit().await?;
    let loan = loans::Entity::find_by_id(loan.id).one(&state.db).await?.ok_or_else(ApiError::not_found)?;
    Ok(Json(one_loan(&state.db, loan).await?))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/contacts/{contact_id}/loans/{loan_id}",
    operation_id = "deleteContactLoan",
    tag = "Contact modules",
    summary = "Delete a loan",
    description = "Deletes it for every contact involved. Sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("loan_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R090"])), ("x-services" = json!(["DestroyLoan"])))
)]
pub async fn delete_contact_loan(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, loan_id)): Path<(Uuid, Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let loan = path_loan(&state, vault_id, contact.id, loan_id).await?;
    let tx = state.db.begin().await?;
    DestroyLoan {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        loan_id: loan.id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    put,
    path = "/vaults/{vault_id}/contacts/{contact_id}/job-information",
    operation_id = "setContactJobInformation",
    tag = "Contact modules",
    summary = "Set a contact's company and job position",
    description = "A new company typed in the form is `createVaultCompany` first, then this call with its id. Writes a `job_information_updated` feed item and sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    request_body = JobInformationUpdate,
    responses((status = 200, description = "The contact's job information.", body = JobInformation), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R092"])), ("x-services" = json!(["UpdateJobInformation"])))
)]
pub async fn set_contact_job_information(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<JobInformationUpdate>,
) -> ApiResult<Json<JobInformation>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let mut v = Validator::new();
    present(&mut v, &[("company_id", body.company_id.is_some()), ("job_position", body.job_position.is_some())]);
    let company_id = body.company_id.flatten().map(Id);
    if let Some(company_id) = company_id {
        let in_vault = companies::Entity::find_by_id(company_id)
            .filter(companies::Column::VaultId.eq(vault_id))
            .one(&state.db)
            .await?
            .is_some();
        if !in_vault {
            v.fail("company_id", "exists", &[]);
        }
    }
    let job_position = clean(body.job_position.flatten());
    v.max_len("job_position", job_position.as_deref(), 255);
    v.finish()?;
    let tx = state.db.begin().await?;
    let contact = UpdateJobInformation {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        company_id,
        job_position,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(job_information(&state.db, &contact).await?))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/contacts/{contact_id}/job-information",
    operation_id = "deleteContactJobInformation",
    tag = "Contact modules",
    summary = "Clear a contact's company and job position",
    description = "The company stays in the vault. Writes a `job_information_updated` feed item.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R093"])), ("x-services" = json!(["ResetJobInformation"])))
)]
pub async fn delete_contact_job_information(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let tx = state.db.begin().await?;
    ResetJobInformation { account_id: id.user.account_id, vault_id, author_id: id.user.id, contact_id: contact.id }
        .execute(&tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    put,
    path = "/vaults/{vault_id}/contacts/{contact_id}/religion",
    operation_id = "setContactReligion",
    tag = "Contact modules",
    summary = "Set or clear a contact's religion",
    description = "Writes a `religion_updated` feed item and sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    request_body = ContactReligionUpdate,
    responses((status = 200, description = "The contact's religion.", body = ContactReligion), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R094"])), ("x-services" = json!(["UpdateReligion"])))
)]
pub async fn set_contact_religion(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<ContactReligionUpdate>,
) -> ApiResult<Json<ContactReligion>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let contact = path_contact(&state, vault_id, contact_id).await?;
    let mut v = Validator::new();
    present(&mut v, &[("religion_id", body.religion_id.is_some())]);
    let religion_id = body.religion_id.flatten().map(Id);
    if let Some(religion_id) = religion_id {
        let in_account = religions::Entity::find_by_id(religion_id)
            .filter(religions::Column::AccountId.eq(id.user.account_id))
            .one(&state.db)
            .await?
            .is_some();
        if !in_account {
            v.fail("religion_id", "exists", &[]);
        }
    }
    v.finish()?;
    let tx = state.db.begin().await?;
    let contact = UpdateReligion {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        religion_id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(ContactReligion { religion: contact_religion(&state.db, &contact, id.user.account_id).await? }))
}

/// The operations of this module.
pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_contact_important_dates, create_contact_important_date))
        .routes(routes!(update_contact_important_date, delete_contact_important_date))
        .routes(routes!(list_contact_goals, create_contact_goal))
        .routes(routes!(get_contact_goal, update_contact_goal, delete_contact_goal))
        .routes(routes!(set_contact_goal_streak, delete_contact_goal_streak))
        .routes(routes!(list_contact_labels))
        .routes(routes!(assign_contact_label, unassign_contact_label))
        .routes(routes!(list_contact_reminders, create_contact_reminder))
        .routes(routes!(update_contact_reminder, delete_contact_reminder))
        .routes(routes!(list_contact_addresses, create_contact_address))
        .routes(routes!(update_contact_address, delete_contact_address))
        .routes(routes!(list_contact_information, create_contact_information))
        .routes(routes!(update_contact_information, delete_contact_information))
        .routes(routes!(list_contact_loans, create_contact_loan))
        .routes(routes!(update_contact_loan, delete_contact_loan))
        .routes(routes!(set_contact_job_information, delete_contact_job_information))
        .routes(routes!(set_contact_religion))
}

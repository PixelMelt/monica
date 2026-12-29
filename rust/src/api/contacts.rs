//! `/api/v1` operations: contacts.

use std::collections::{HashMap, HashSet};

use super::base::File;
use super::base::FileUpload;
use super::contact_modules_a::Address;
use super::contact_modules_a::ContactInformation;
use super::contact_modules_a::Goal;
use super::contact_modules_a::GoalLast7Day;
use super::contact_modules_b::MoodTrackingEvent;
use super::contact_modules_b::Pet;
use super::contact_notes::{Authors, Note, page_query};
use super::contact_page::ModuleContext;
use super::journals::PostSummary;
use super::paging::{PageQuery, PaginationMeta, paginate};
use super::personalize::Gender;
use super::personalize::Pronoun;
use super::schemas::ContactSummary;
use super::schemas::UserSummary;
use super::vault_settings::Label;
use super::views::ContactCard;
use crate::db::id::Id;
use crate::db::timestamp::Timestamp;
use crate::db::uuid::Uuid;
use crate::domains::base::contact_in_vault;
use crate::domains::contact::manage_avatar::{DestroyAvatar, UpdatePhotoAsAvatar};
use crate::domains::contact::manage_contact::{
    CreateContact, DestroyContact, MoveContactToAnotherVault, ToggleArchiveContact, ToggleFavoriteContact,
    UpdateContact, UpdateContactTemplate, UpdateContactView,
};
use crate::domains::contact::manage_documents::UploadFile;
use crate::domains::contact::manage_quick_facts::{
    CreateQuickFact, DestroyQuickFact, ToggleQuickFactModule, UpdateQuickFact,
};
use crate::entities::{
    address_types, addresses, contact_feed_items, contact_information, contact_information_types, contact_label,
    contact_post, contact_vault_user, contacts, files, genders, goals, labels, mood_tracking_events,
    mood_tracking_parameters, notes, pet_categories, pets, posts, pronouns, quick_facts, relationship_group_types,
    relationship_types, relationships, streaks, templates, vault_quick_facts_templates, vaults,
};
use crate::error::{ApiError, ApiResult, Code};
use crate::http::access;
use crate::http::auth::Auth;
use crate::http::files::{Accept, Variant};
use crate::http::json::Json;
use crate::http::state::AppState;
use crate::validate::{Validator, clean};
use axum::extract::Multipart;
use axum::extract::Path;
use axum::extract::Query;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{Duration, NaiveDate, Utc};
use sea_orm::sea_query::{BinOper, Expr, Func};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

/// `files.fileable_type` of a contact's files (the Eloquent class name).
const CONTACT_CLASS: &str = "App\\Models\\Contact";

/// `Cache-Control` of the avatar: its URL doesn't change with the avatar.
const AVATAR_CACHE: &str = "private, no-cache";

fn ts(t: Option<Timestamp>) -> Timestamp {
    t.unwrap_or_else(crate::db::now)
}

fn raw(id: Option<Id>) -> Option<i64> {
    id.map(|i| i.0)
}

/// The full read model; `ContactSummary` is the embedded form. Archived
/// contacts have `listed: false` (R051).
#[derive(Serialize, ToSchema)]
pub struct Contact {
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
    pub gender_id: Option<i64>,
    pub pronoun_id: Option<i64>,
    /// Null until a template is chosen (R055).
    pub template_id: Option<i64>,
    pub company_id: Option<i64>,
    pub religion_id: Option<i64>,
    pub job_position: Option<String>,
    /// False for the contacts that represent vault users.
    pub can_be_deleted: bool,
    /// Whether the quick facts block is expanded.
    pub show_quick_facts: bool,
    /// Computed: favorite of the current user (`contact_vault_user.is_favorite`).
    pub is_favorite: bool,
    #[schema(value_type = Option<String>, format = DateTime)]
    pub last_updated_at: Option<Timestamp>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

impl Contact {
    /// The read model of `c` for the user `user_id`.
    pub async fn load<C: ConnectionTrait>(db: &C, user_id: Uuid, c: contacts::Model) -> ApiResult<Contact> {
        let is_favorite = is_favorite(db, user_id, &c).await?;
        Ok(Contact {
            id: c.id,
            vault_id: c.vault_id,
            first_name: c.first_name,
            middle_name: c.middle_name,
            last_name: c.last_name,
            nickname: c.nickname,
            maiden_name: c.maiden_name,
            prefix: c.prefix,
            suffix: c.suffix,
            avatar_file_id: raw(c.file_id),
            listed: c.listed,
            gender_id: raw(c.gender_id),
            pronoun_id: raw(c.pronoun_id),
            template_id: raw(c.template_id),
            company_id: raw(c.company_id),
            religion_id: raw(c.religion_id),
            job_position: c.job_position,
            can_be_deleted: c.can_be_deleted,
            show_quick_facts: c.show_quick_facts,
            is_favorite,
            last_updated_at: c.last_updated_at,
            created_at: ts(c.created_at),
            updated_at: ts(c.updated_at),
        })
    }
}

/// `contact_vault_user.is_favorite` of the user for the contact in its vault.
async fn is_favorite<C: ConnectionTrait>(db: &C, user_id: Uuid, c: &contacts::Model) -> ApiResult<bool> {
    Ok(contact_vault_user::Entity::find_by_id((c.id, c.vault_id, user_id))
        .one(db)
        .await?
        .is_some_and(|e| e.is_favorite))
}

#[derive(Serialize, ToSchema)]
pub struct ContactList {
    pub data: Vec<ContactSummary>,
    pub meta: PaginationMeta,
}

#[derive(Serialize, ToSchema)]
pub struct MostConsultedContactList {
    pub data: Vec<ContactSummary>,
}

#[derive(Deserialize, ToSchema)]
pub struct ContactCreate {
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub middle_name: Option<String>,
    pub nickname: Option<String>,
    pub maiden_name: Option<String>,
    pub prefix: Option<String>,
    pub suffix: Option<String>,
    /// One of the account's genders.
    pub gender_id: Option<i64>,
    /// One of the account's pronouns.
    pub pronoun_id: Option<i64>,
    /// One of the account's templates; default: the vault's `default_template_id`.
    pub template_id: Option<i64>,
    pub listed: Option<bool>,
}

/// Field groups and what they trigger:
/// names, `gender_id`, `pronoun_id` → UpdateContact (`last_updated_at`,
/// feed `information_updated`); `listed` → archive/unarchive
/// (`last_updated_at`, feed `archived`/`unarchived`); `is_favorite` → for
/// the current user (`last_updated_at`, feed `favorited`/`unfavorited`);
/// `show_quick_facts`; `template_id` (`last_updated_at`). A boolean equal
/// to the stored value changes nothing.
#[derive(Deserialize, ToSchema)]
pub struct ContactUpdate {
    pub first_name: Option<String>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub last_name: Option<Option<String>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub middle_name: Option<Option<String>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub nickname: Option<Option<String>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub maiden_name: Option<Option<String>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub prefix: Option<Option<String>>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub suffix: Option<Option<String>>,
    /// One of the account's genders.
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub gender_id: Option<Option<i64>>,
    /// One of the account's pronouns.
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub pronoun_id: Option<Option<i64>>,
    /// False archives the contact.
    pub listed: Option<bool>,
    pub is_favorite: Option<bool>,
    pub show_quick_facts: Option<bool>,
    /// One of the account's templates.
    pub template_id: Option<i64>,
}

#[derive(Deserialize, ToSchema)]
pub struct ContactMove {
    #[schema(value_type = Option<uuid::Uuid>)]
    pub other_vault_id: Option<Uuid>,
}

#[derive(Serialize, ToSchema)]
pub struct QuickFact {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub contact_id: Uuid,
    #[schema(value_type = i64)]
    pub vault_quick_facts_template_id: Id,
    pub content: String,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

impl From<quick_facts::Model> for QuickFact {
    fn from(q: quick_facts::Model) -> Self {
        QuickFact {
            id: q.id,
            contact_id: q.contact_id,
            vault_quick_facts_template_id: q.vault_quick_facts_template_id,
            content: q.content,
            created_at: ts(q.created_at),
            updated_at: ts(q.updated_at),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct QuickFactList {
    pub data: Vec<QuickFact>,
}

#[derive(Deserialize, ToSchema)]
pub struct QuickFactCreate {
    /// One of the vault's quick fact templates.
    pub vault_quick_facts_template_id: Option<i64>,
    pub content: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct QuickFactUpdate {
    pub content: Option<String>,
}

/// One entry of a contact's feed (also used by the vault feed). Exactly
/// one object field is present for the actions that have one, and it is
/// null when that object was deleted since (then `description` says what
/// it was): `label` for label_*, `address` for address_*,
/// `contact_information` for contact_information_*, `pet` for pet_*,
/// `note` for note_*, `goal` for goal_*, `mood_tracking_event` for
/// mood_tracking_event_*. Other actions carry no object.
#[derive(Serialize, ToSchema)]
pub struct FeedItem {
    #[schema(value_type = i64)]
    pub id: Id,
    pub action: String,
    /// Null when the author was deleted.
    pub author: Option<UserSummary>,
    pub contact: ContactCard,
    /// Text stored with the item (e.g. the label name or a note excerpt).
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Label>)]
    pub label: Option<Option<Label>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Address>)]
    pub address: Option<Option<Address>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<ContactInformation>)]
    pub contact_information: Option<Option<ContactInformation>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Pet>)]
    pub pet: Option<Option<Pet>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Note>)]
    pub note: Option<Option<Note>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<Goal>)]
    pub goal: Option<Option<Goal>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<MoodTrackingEvent>)]
    pub mood_tracking_event: Option<Option<MoodTrackingEvent>>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
}

/// The object a feed action is about (`ModuleFeedViewHelper::getData`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Feedable {
    Label,
    Address,
    ContactInformation,
    Pet,
    Note,
    Goal,
    MoodTrackingEvent,
}

impl Feedable {
    fn of(action: &str) -> Option<Feedable> {
        Some(match action {
            "label_assigned" | "label_removed" => Feedable::Label,
            "address_created" | "address_updated" | "address_destroyed" => Feedable::Address,
            "contact_information_created" | "contact_information_updated" | "contact_information_destroyed" => {
                Feedable::ContactInformation
            }
            "pet_created" | "pet_updated" | "pet_destroyed" => Feedable::Pet,
            "note_created" | "note_updated" | "note_destroyed" => Feedable::Note,
            "goal_created" | "goal_updated" | "goal_destroyed" => Feedable::Goal,
            "mood_tracking_event_added" | "mood_tracking_event_updated" | "mood_tracking_event_deleted" => {
                Feedable::MoodTrackingEvent
            }
            _ => return None,
        })
    }

    /// `feedable_type` of the object (the Eloquent class name).
    fn class(self) -> &'static str {
        match self {
            Feedable::Label => "App\\Models\\Label",
            Feedable::Address => "App\\Models\\Address",
            Feedable::ContactInformation => "App\\Models\\ContactInformation",
            Feedable::Pet => "App\\Models\\Pet",
            Feedable::Note => "App\\Models\\Note",
            Feedable::Goal => "App\\Models\\Goal",
            Feedable::MoodTrackingEvent => "App\\Models\\MoodTrackingEvent",
        }
    }
}

impl FeedItem {
    /// `ModuleFeedViewHelper::data` of feed items shown in `vault_id`, in
    /// their order: the author (with their contact in the vault), the
    /// contact's hover card and the object of the action, null when it was
    /// deleted since. Items whose contact no longer exists are left out.
    pub async fn load_many<C: ConnectionTrait>(
        db: &C,
        vault_id: Uuid,
        items: Vec<contact_feed_items::Model>,
    ) -> ApiResult<Vec<FeedItem>> {
        let authors = Authors::load(db, vault_id, items.iter().filter_map(|i| i.author_id)).await?;
        let contact_ids: HashSet<Uuid> = items.iter().map(|i| i.contact_id).collect();
        let mut contacts: HashMap<Uuid, contacts::Model> = HashMap::new();
        if !contact_ids.is_empty() {
            for c in contacts::Entity::find()
                .filter(contacts::Column::Id.is_in(contact_ids.into_iter().collect::<Vec<_>>()))
                .all(db)
                .await?
            {
                contacts.insert(c.id, c);
            }
        }
        let items: Vec<_> = items.into_iter().filter(|i| contacts.contains_key(&i.contact_id)).collect();
        let cards = ContactCard::load_many(db, items.iter().map(|i| contacts[&i.contact_id].clone()).collect()).await?;
        let today = Utc::now().date_naive();

        let mut out = Vec::with_capacity(items.len());
        for (item, contact) in items.into_iter().zip(cards) {
            let kind = Feedable::of(&item.action);
            let object_id =
                kind.and_then(|k| item.feedable_id.filter(|_| item.feedable_type.as_deref() == Some(k.class())));
            let mut f = FeedItem {
                id: item.id,
                author: authors.summary(item.author_id),
                contact,
                description: item.description,
                label: None,
                address: None,
                contact_information: None,
                pet: None,
                note: None,
                goal: None,
                mood_tracking_event: None,
                created_at: ts(item.created_at),
                action: item.action,
            };
            match kind {
                Some(Feedable::Label) => f.label = Some(feed_label(db, object_id).await?),
                Some(Feedable::Address) => f.address = Some(feed_address(db, object_id).await?),
                Some(Feedable::ContactInformation) => {
                    f.contact_information = Some(feed_contact_information(db, object_id).await?)
                }
                Some(Feedable::Pet) => f.pet = Some(feed_pet(db, object_id).await?),
                Some(Feedable::Note) => f.note = Some(feed_note(db, vault_id, object_id).await?),
                Some(Feedable::Goal) => f.goal = Some(feed_goal(db, object_id, today).await?),
                Some(Feedable::MoodTrackingEvent) => {
                    f.mood_tracking_event = Some(feed_mood_tracking_event(db, object_id).await?)
                }
                None => {}
            }
            out.push(f);
        }
        Ok(out)
    }
}

async fn feed_label<C: ConnectionTrait>(db: &C, id: Option<Id>) -> ApiResult<Option<Label>> {
    let Some(id) = id else { return Ok(None) };
    Ok(labels::Entity::find_by_id(id).one(db).await?.map(|l| Label {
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
    }))
}

async fn feed_address<C: ConnectionTrait>(db: &C, id: Option<Id>) -> ApiResult<Option<Address>> {
    let Some(a) = (match id {
        Some(id) => addresses::Entity::find_by_id(id).one(db).await?,
        None => None,
    }) else {
        return Ok(None);
    };
    let address_type = match a.address_type_id {
        Some(t) => address_types::Entity::find_by_id(t).one(db).await?.map(Into::into),
        None => None,
    };
    Ok(Some(Address {
        id: a.id,
        vault_id: a.vault_id,
        address_type,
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
    }))
}

async fn feed_contact_information<C: ConnectionTrait>(db: &C, id: Option<Id>) -> ApiResult<Option<ContactInformation>> {
    let Some(i) = (match id {
        Some(id) => contact_information::Entity::find_by_id(id).one(db).await?,
        None => None,
    }) else {
        return Ok(None);
    };
    let Some(t) = contact_information_types::Entity::find_by_id(i.type_id).one(db).await? else { return Ok(None) };
    Ok(Some(ContactInformation {
        id: i.id,
        contact_id: i.contact_id,
        r#type: t.into(),
        data: i.data,
        kind: i.kind,
        created_at: ts(i.created_at),
        updated_at: ts(i.updated_at),
    }))
}

async fn feed_pet<C: ConnectionTrait>(db: &C, id: Option<Id>) -> ApiResult<Option<Pet>> {
    let Some(p) = (match id {
        Some(id) => pets::Entity::find_by_id(id).one(db).await?,
        None => None,
    }) else {
        return Ok(None);
    };
    let Some(category) = pet_categories::Entity::find_by_id(p.pet_category_id).one(db).await? else { return Ok(None) };
    Ok(Some(Pet {
        id: p.id,
        contact_id: p.contact_id,
        name: p.name,
        pet_category: category.into(),
        created_at: ts(p.created_at),
        updated_at: ts(p.updated_at),
    }))
}

async fn feed_note<C: ConnectionTrait>(db: &C, vault_id: Uuid, id: Option<Id>) -> ApiResult<Option<Note>> {
    let Some(n) = (match id {
        Some(id) => notes::Entity::find_by_id(id).one(db).await?,
        None => None,
    }) else {
        return Ok(None);
    };
    Ok(Note::load_many(db, vault_id, vec![n]).await?.pop())
}

async fn feed_goal<C: ConnectionTrait>(db: &C, id: Option<Id>, today: NaiveDate) -> ApiResult<Option<Goal>> {
    let Some(g) = (match id {
        Some(id) => goals::Entity::find_by_id(id).one(db).await?,
        None => None,
    }) else {
        return Ok(None);
    };
    let mut days: Vec<NaiveDate> = streaks::Entity::find()
        .filter(streaks::Column::GoalId.eq(g.id))
        .order_by_asc(streaks::Column::HappenedAt)
        .all(db)
        .await?
        .into_iter()
        .map(|s| s.happened_at.0.date())
        .collect();
    days.dedup();
    let (max_streak, current_streak) = streak_data(&days, today);
    Ok(Some(Goal {
        id: g.id,
        contact_id: g.contact_id,
        name: g.name,
        active: g.active,
        max_streak,
        current_streak,
        last_7_days: (0..7)
            .rev()
            .map(|back| {
                let date = today - Duration::days(back);
                GoalLast7Day { date, has_streak: days.contains(&date) }
            })
            .collect(),
        created_at: ts(g.created_at),
        updated_at: ts(g.updated_at),
    }))
}

/// `GoalHelper::getStreakData` with the Q6 fix (as listContactGoals
/// computes it), on the goal's streak days (ascending, distinct):
/// `(max_streak, current_streak)`, the longest run of consecutive days (0
/// without streaks) and the run ending on the latest streak when that is
/// `today` (else 0).
fn streak_data(days: &[NaiveDate], today: NaiveDate) -> (i64, i64) {
    let (mut max, mut run) = (0, 0);
    let mut previous: Option<NaiveDate> = None;
    for day in days {
        run = if previous.and_then(|p| p.succ_opt()) == Some(*day) { run + 1 } else { 1 };
        max = std::cmp::max(max, run);
        previous = Some(*day);
    }
    (max, if days.last() == Some(&today) { run } else { 0 })
}

async fn feed_mood_tracking_event<C: ConnectionTrait>(db: &C, id: Option<Id>) -> ApiResult<Option<MoodTrackingEvent>> {
    let Some(e) = (match id {
        Some(id) => mood_tracking_events::Entity::find_by_id(id).one(db).await?,
        None => None,
    }) else {
        return Ok(None);
    };
    let Some(p) = mood_tracking_parameters::Entity::find_by_id(e.mood_tracking_parameter_id).one(db).await? else {
        return Ok(None);
    };
    Ok(Some(MoodTrackingEvent {
        id: e.id,
        contact_id: e.contact_id,
        mood_tracking_parameter: p.into(),
        rated_at: e.rated_at.0.date(),
        note: e.note,
        number_of_hours_slept: e.number_of_hours_slept.map(i64::from),
        created_at: ts(e.created_at),
        updated_at: ts(e.updated_at),
    }))
}

#[derive(Serialize, ToSchema)]
pub struct FeedItemList {
    pub data: Vec<FeedItem>,
    pub meta: PaginationMeta,
}

/// The name block, with the current user's favorite star.
#[derive(Serialize, ToSchema)]
pub struct ContactNamesModule {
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
    /// For the current user.
    pub is_favorite: bool,
}

/// The image itself comes from getContactAvatar.
#[derive(Serialize, ToSchema)]
pub struct AvatarModule {
    /// Null when the generated avatar is shown.
    pub avatar_file_id: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct GenderPronounModule {
    pub gender: Option<Gender>,
    pub pronoun: Option<Pronoun>,
}

/// Partners (relationship types of type `love` in the account's `love`
/// group) and children (types of type `child` in the `family` group),
/// matched in either direction of the relationship.
#[derive(Serialize, ToSchema)]
pub struct FamilySummaryModule {
    pub love_relationships: Vec<FamilySummaryMember>,
    pub family_relationships: Vec<FamilySummaryMember>,
}

#[derive(Serialize, ToSchema)]
pub struct FamilySummaryMember {
    #[schema(value_type = i64)]
    pub relationship_id: Id,
    #[schema(value_type = i64)]
    pub relationship_type_id: Id,
    /// The other contact; the client links to it only when `listed`.
    pub contact: ContactCard,
}

/// The first page of listContactFeedItems; further pages come from that endpoint.
#[derive(Serialize, ToSchema)]
pub struct FeedModule {
    pub feed_items: Vec<FeedItem>,
    pub meta: PaginationMeta,
}

#[derive(Serialize, ToSchema)]
pub struct PostsModule {
    /// Every post the contact is part of, newest `created_at` first.
    pub posts: Vec<PostSummary>,
}

// ---------------------------------------------------------------- module data

/// `ModuleContactNameViewHelper::data`.
pub async fn contact_names_module(state: &AppState, ctx: &ModuleContext) -> ApiResult<ContactNamesModule> {
    let c = ctx.contact.clone();
    let is_favorite = is_favorite(&state.db, ctx.user.id, &c).await?;
    Ok(ContactNamesModule {
        id: c.id,
        vault_id: c.vault_id,
        first_name: c.first_name,
        middle_name: c.middle_name,
        last_name: c.last_name,
        nickname: c.nickname,
        maiden_name: c.maiden_name,
        prefix: c.prefix,
        suffix: c.suffix,
        avatar_file_id: raw(c.file_id),
        listed: c.listed,
        is_favorite,
    })
}

/// `ModuleAvatarViewHelper::data`: the uploaded avatar's file, if any.
pub async fn avatar_module(state: &AppState, ctx: &ModuleContext) -> ApiResult<AvatarModule> {
    Ok(AvatarModule { avatar_file_id: avatar_file(&state.db, &ctx.contact).await?.map(|f| f.id.0) })
}

/// `ModuleGenderPronounViewHelper::data`.
pub async fn gender_pronoun_module(state: &AppState, ctx: &ModuleContext) -> ApiResult<GenderPronounModule> {
    let gender = match ctx.contact.gender_id {
        Some(g) => genders::Entity::find_by_id(g).one(&state.db).await?.map(Into::into),
        None => None,
    };
    let pronoun = match ctx.contact.pronoun_id {
        Some(p) => pronouns::Entity::find_by_id(p).one(&state.db).await?.map(Into::into),
        None => None,
    };
    Ok(GenderPronounModule { gender, pronoun })
}

/// `ModuleFamilySummaryViewHelper::data`.
pub async fn family_summary_module(state: &AppState, ctx: &ModuleContext) -> ApiResult<FamilySummaryModule> {
    let account_id = ctx.vault.account_id;
    Ok(FamilySummaryModule {
        // `RelationshipType::TYPE_LOVE` is the stored value `family`.
        love_relationships: family_members(&state.db, account_id, &ctx.contact, "love", "family").await?,
        family_relationships: family_members(&state.db, account_id, &ctx.contact, "family", "child").await?,
    })
}

/// `getRelations`: the relationships of `contact` (either side) whose type
/// is a `relationship_type` type of the account's `group_type` group, with
/// the other contact (left out when it was deleted).
async fn family_members<C: ConnectionTrait>(
    db: &C,
    account_id: Uuid,
    contact: &contacts::Model,
    group_type: &str,
    relationship_type: &str,
) -> ApiResult<Vec<FamilySummaryMember>> {
    let Some(group) = relationship_group_types::Entity::find()
        .filter(relationship_group_types::Column::AccountId.eq(account_id))
        .filter(relationship_group_types::Column::Type.eq(group_type))
        .order_by_asc(relationship_group_types::Column::Id)
        .one(db)
        .await?
    else {
        return Ok(Vec::new());
    };
    let types = relationship_types::Entity::find()
        .filter(relationship_types::Column::RelationshipGroupTypeId.eq(group.id))
        .filter(relationship_types::Column::Type.eq(relationship_type))
        .order_by_asc(relationship_types::Column::Id)
        .all(db)
        .await?;
    let mut found = Vec::new();
    for t in types {
        let rows = relationships::Entity::find()
            .filter(relationships::Column::RelationshipTypeId.eq(t.id))
            .filter(
                Condition::any()
                    .add(relationships::Column::ContactId.eq(contact.id))
                    .add(relationships::Column::RelatedContactId.eq(contact.id)),
            )
            .order_by_asc(relationships::Column::Id)
            .all(db)
            .await?;
        for r in rows {
            let other_id = if r.contact_id == contact.id { r.related_contact_id } else { r.contact_id };
            if let Some(other) = contacts::Entity::live().filter(contacts::Column::Id.eq(other_id)).one(db).await? {
                found.push((r, other));
            }
        }
    }
    let cards = ContactCard::load_many(db, found.iter().map(|(_, c)| c.clone()).collect()).await?;
    Ok(found
        .into_iter()
        .zip(cards)
        .map(|((r, _), contact)| FamilySummaryMember {
            relationship_id: r.id,
            relationship_type_id: r.relationship_type_id,
            contact,
        })
        .collect())
}

/// The contact's feed, newest first.
fn feed_of(contact_id: Uuid) -> sea_orm::Select<contact_feed_items::Entity> {
    contact_feed_items::Entity::find()
        .filter(contact_feed_items::Column::ContactId.eq(contact_id))
        .order_by_desc(contact_feed_items::Column::CreatedAt)
        .order_by_desc(contact_feed_items::Column::Id)
}

/// The first page of the contact's feed (the PHP module loaded it from
/// `contact.feed.show`).
pub async fn feed_module(state: &AppState, ctx: &ModuleContext) -> ApiResult<FeedModule> {
    let (items, meta) = paginate(&state.db, feed_of(ctx.contact.id), &PageQuery::default(), 15).await?;
    Ok(FeedModule { feed_items: FeedItem::load_many(&state.db, ctx.vault.id, items).await?, meta })
}

/// `ModulePostsViewHelper::data`: the contact's posts, newest `created_at` first.
pub async fn posts_module(state: &AppState, ctx: &ModuleContext) -> ApiResult<PostsModule> {
    let ids: Vec<Id> = contact_post::Entity::find()
        .filter(contact_post::Column::ContactId.eq(ctx.contact.id))
        .all(&state.db)
        .await?
        .into_iter()
        .map(|cp| cp.post_id)
        .collect();
    if ids.is_empty() {
        return Ok(PostsModule { posts: Vec::new() });
    }
    let rows = posts::Entity::find()
        .filter(posts::Column::Id.is_in(ids))
        .order_by_desc(posts::Column::CreatedAt)
        .order_by_desc(posts::Column::Id)
        .all(&state.db)
        .await?;
    Ok(PostsModule { posts: PostSummary::load_many(&state.db, rows).await? })
}

/// The contact's uploaded avatar (`$contact->file`).
async fn avatar_file<C: ConnectionTrait>(db: &C, contact: &contacts::Model) -> ApiResult<Option<files::Model>> {
    Ok(match contact.file_id {
        Some(id) => files::Entity::find_by_id(id).one(db).await?,
        None => None,
    })
}

/// The files that belong to the contact (photos, documents, avatar).
async fn files_of<C: ConnectionTrait>(db: &C, contact_id: Uuid) -> ApiResult<Vec<files::Model>> {
    Ok(files::Entity::find()
        .filter(files::Column::FileableType.eq(CONTACT_CLASS))
        .filter(files::Column::UfileableId.eq(contact_id))
        .all(db)
        .await?)
}

/// `exists` on a gender, pronoun or template of the account.
async fn check_account_rows(
    state: &AppState,
    v: &mut Validator,
    account_id: Uuid,
    gender_id: Option<Id>,
    pronoun_id: Option<Id>,
    template_id: Option<Id>,
) -> ApiResult<()> {
    if let Some(g) = gender_id
        && genders::Entity::find_by_id(g)
            .filter(genders::Column::AccountId.eq(account_id))
            .one(&state.db)
            .await?
            .is_none()
    {
        v.fail("gender_id", "exists", &[]);
    }
    if let Some(p) = pronoun_id
        && pronouns::Entity::find_by_id(p)
            .filter(pronouns::Column::AccountId.eq(account_id))
            .one(&state.db)
            .await?
            .is_none()
    {
        v.fail("pronoun_id", "exists", &[]);
    }
    if let Some(t) = template_id
        && templates::Entity::find_by_id(t)
            .filter(templates::Column::AccountId.eq(account_id))
            .one(&state.db)
            .await?
            .is_none()
    {
        v.fail("template_id", "exists", &[]);
    }
    Ok(())
}

/// `max:255` on the name fields.
fn check_names(v: &mut Validator, names: [(&str, Option<&str>); 7]) {
    for (field, value) in names {
        v.max_len(field, value, 255);
    }
}

// ---------------------------------------------------------------- contacts

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListContactsQuery {
    pub page: Option<i64>,
    pub per_page: Option<i64>,
    /// Search text (LIKE match on the searchable columns).
    pub q: Option<String>,
    /// Only contacts with this label.
    #[param(value_type = Option<i64>)]
    pub label_id: Option<Id>,
    /// `true` for listed contacts, `false` for archived/unlisted ones.
    pub listed: Option<bool>,
    /// `last_updated`: `last_updated_at` newest first. `asc`/`desc`: by the
    /// first name part of the user's `name_order` (e.g. `last_name`).
    /// `first_name`: `first_name` then `last_name`, A to Z. `created_at`:
    /// oldest first. Default: the user's `contact_sort_order`
    /// (saved with PATCH /me/preferences).
    pub sort: Option<String>,
}

/// `preg_replace('/^%([a-z_]+)%.*$/', '$1', $name_order)`: the contact
/// column of the first name part; `first_name` when it names no column.
fn name_order_column(name_order: &str) -> contacts::Column {
    let part = name_order
        .strip_prefix('%')
        .and_then(|rest| rest.split_once('%'))
        .map(|(part, _)| part)
        .filter(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
    match part {
        Some("last_name") => contacts::Column::LastName,
        Some("middle_name") => contacts::Column::MiddleName,
        Some("nickname") => contacts::Column::Nickname,
        Some("maiden_name") => contacts::Column::MaidenName,
        Some("prefix") => contacts::Column::Prefix,
        Some("suffix") => contacts::Column::Suffix,
        _ => contacts::Column::FirstName,
    }
}

/// X019, the Scout `database` engine on `Contact::toSearchableArray`: `q`
/// anywhere in one of the name columns, ignoring case (`ilike` on Postgres).
fn search(q: &str) -> Condition {
    use sea_orm::sea_query::ExprTrait;
    let pattern = format!("%{q}%");
    [
        contacts::Column::FirstName,
        contacts::Column::LastName,
        contacts::Column::MiddleName,
        contacts::Column::Nickname,
        contacts::Column::MaidenName,
    ]
    .into_iter()
    .fold(Condition::any(), |any, col| {
        let lower = Func::lower(Expr::col(col));
        any.add(ExprTrait::binary(lower, BinOper::Like, Func::lower(Expr::val(pattern.clone()))))
    })
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/contacts",
    operation_id = "listContacts",
    tag = "Contacts",
    summary = "List a vault's contacts",
    description = "Feeds the contact list (R036, `listed=true`), the list filtered by a label (R037; the SPA sends `sort=created_at&per_page=10` to keep today's order) and the contact pickers (R210; `q`, `sort=first_name`, `per_page=5`). Absent filters don't filter: unlisted (archived) contacts are included unless `listed` is given.",
    params(("vault_id" = uuid::Uuid, Path), ListContactsQuery),
    responses((status = 200, description = "Contacts.", body = ContactList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R036", "R037", "R210"])), ("x-services" = json!([])))
)]
pub async fn list_contacts(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Query(query): Query<ListContactsQuery>,
) -> ApiResult<Json<ContactList>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let mut v = Validator::new();
    v.one_of("sort", query.sort.as_deref(), &["last_updated", "asc", "desc", "first_name", "created_at"]);
    if let Some(label_id) = query.label_id
        && labels::Entity::find_by_id(label_id)
            .filter(labels::Column::VaultId.eq(vault_id))
            .one(&state.db)
            .await?
            .is_none()
    {
        v.fail("label_id", "exists", &[]);
    }
    v.finish()?;

    let mut select = contacts::Entity::live().filter(contacts::Column::VaultId.eq(vault_id));
    if let Some(listed) = query.listed {
        select = select.filter(contacts::Column::Listed.eq(listed));
    }
    if let Some(label_id) = query.label_id {
        let labelled: Vec<Uuid> = contact_label::Entity::find()
            .filter(contact_label::Column::LabelId.eq(label_id))
            .all(&state.db)
            .await?
            .into_iter()
            .map(|l| l.contact_id)
            .collect();
        select = select.filter(contacts::Column::Id.is_in(labelled));
    }
    if let Some(q) = clean(query.q) {
        select = select.filter(search(&q));
    }
    let sort = query.sort.unwrap_or_else(|| id.user.contact_sort_order.clone());
    select = match sort.as_str() {
        "asc" => select.order_by_asc(name_order_column(&id.user.name_order)),
        "desc" => select.order_by_desc(name_order_column(&id.user.name_order)),
        "first_name" => select.order_by_asc(contacts::Column::FirstName).order_by_asc(contacts::Column::LastName),
        "created_at" => select.order_by_asc(contacts::Column::CreatedAt),
        _ => select.order_by_desc(contacts::Column::LastUpdatedAt),
    }
    .order_by_asc(contacts::Column::Id);
    let (rows, meta) = paginate(&state.db, select, &page_query(query.page, query.per_page), 25).await?;
    Ok(Json(ContactList { data: rows.into_iter().map(Into::into).collect(), meta }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/contacts",
    operation_id = "createContact",
    tag = "Contacts",
    summary = "Create a contact",
    description = "Without `template_id` the vault's `default_template_id` is used. Sets `last_updated_at` and writes a `contact_created` feed item.",
    params(("vault_id" = uuid::Uuid, Path)),
    request_body = ContactCreate,
    responses((status = 201, description = "The created contact.", body = Contact), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R040"])), ("x-services" = json!(["CreateContact"])))
)]
pub async fn create_contact(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Json(body): Json<ContactCreate>,
) -> ApiResult<(StatusCode, Json<Contact>)> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let first_name = clean(body.first_name);
    let last_name = clean(body.last_name);
    let middle_name = clean(body.middle_name);
    let nickname = clean(body.nickname);
    let maiden_name = clean(body.maiden_name);
    let prefix = clean(body.prefix);
    let suffix = clean(body.suffix);
    let (gender_id, pronoun_id, template_id) =
        (body.gender_id.map(Id), body.pronoun_id.map(Id), body.template_id.map(Id));
    let mut v = Validator::new();
    check_names(
        &mut v,
        [
            ("first_name", first_name.as_deref()),
            ("last_name", last_name.as_deref()),
            ("middle_name", middle_name.as_deref()),
            ("nickname", nickname.as_deref()),
            ("maiden_name", maiden_name.as_deref()),
            ("prefix", prefix.as_deref()),
            ("suffix", suffix.as_deref()),
        ],
    );
    check_account_rows(&state, &mut v, id.user.account_id, gender_id, pronoun_id, template_id).await?;
    v.finish()?;
    let tx = state.db.begin().await?;
    let contact = CreateContact {
        account_id: id.user.account_id,
        id: None,
        vault_id,
        author_id: id.user.id,
        first_name,
        last_name,
        middle_name,
        nickname,
        maiden_name,
        prefix,
        suffix,
        gender_id,
        pronoun_id,
        template_id,
        listed: body.listed.unwrap_or(true),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(Contact::load(&state.db, id.user.id, contact).await?)))
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/contacts/most-consulted",
    operation_id = "listMostConsultedContacts",
    tag = "Contacts",
    summary = "The current user's 5 most viewed contacts in the vault",
    description = "Ordered by `contact_vault_user.number_of_views` descending (X014). Shown by the contact pickers before the user types.",
    params(("vault_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "At most 5 contacts; not paginated.", body = MostConsultedContactList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R209", "X014"])), ("x-services" = json!([])))
)]
pub async fn list_most_consulted_contacts(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
) -> ApiResult<Json<MostConsultedContactList>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let rows = contact_vault_user::Entity::find()
        .filter(contact_vault_user::Column::VaultId.eq(vault_id))
        .filter(contact_vault_user::Column::UserId.eq(id.user.id))
        .find_also_related(contacts::Entity)
        .filter(contacts::Column::DeletedAt.is_null())
        .order_by_desc(contact_vault_user::Column::NumberOfViews)
        .order_by_asc(contact_vault_user::Column::ContactId)
        .limit(5)
        .all(&state.db)
        .await?;
    Ok(Json(MostConsultedContactList { data: rows.into_iter().filter_map(|(_, c)| c).map(Into::into).collect() }))
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/contacts/{contact_id}",
    operation_id = "getContact",
    tag = "Contacts",
    summary = "Get a contact",
    description = "Supplies the contact for the edit names page (R042, with listGenders/listPronouns), the move page (R053, with the user's vaults) and the template picker (R055, with listTemplates). Doesn't count a view.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "The contact.", body = Contact), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R042", "R053", "R055"])), ("x-services" = json!([])))
)]
pub async fn get_contact(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Contact>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    Ok(Json(Contact::load(&state.db, id.user.id, contact).await?))
}

/// A PATCH value: the sent one (trimmed, empty as null), else the stored one.
fn patched(sent: Option<Option<String>>, stored: &Option<String>) -> Option<String> {
    match sent {
        Some(v) => clean(v),
        None => stored.clone(),
    }
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/contacts/{contact_id}",
    operation_id = "updateContact",
    tag = "Contacts",
    summary = "Update a contact's names, flags or template",
    description = "Each field group runs today's service with its side effects (see `ContactUpdate`). Replaces the toggles R048, R051, R052 and the template change R056 with explicit values.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    request_body = ContactUpdate,
    responses((status = 200, description = "The updated contact.", body = Contact), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R043", "R048", "R051", "R052", "R056"])), ("x-services" = json!(["UpdateContact", "ToggleArchiveContact", "ToggleFavoriteContact", "ToggleQuickFactModule", "UpdateContactTemplate"])))
)]
pub async fn update_contact(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<ContactUpdate>,
) -> ApiResult<Json<Contact>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    let (account_id, author_id) = (id.user.account_id, id.user.id);

    let names_sent = body.first_name.is_some()
        || body.last_name.is_some()
        || body.middle_name.is_some()
        || body.nickname.is_some()
        || body.maiden_name.is_some()
        || body.prefix.is_some()
        || body.suffix.is_some()
        || body.gender_id.is_some()
        || body.pronoun_id.is_some();
    let first_name = match body.first_name {
        Some(f) => clean(Some(f)),
        None => contact.first_name.clone(),
    };
    let last_name = patched(body.last_name, &contact.last_name);
    let middle_name = patched(body.middle_name, &contact.middle_name);
    let nickname = patched(body.nickname, &contact.nickname);
    let maiden_name = patched(body.maiden_name, &contact.maiden_name);
    let prefix = patched(body.prefix, &contact.prefix);
    let suffix = patched(body.suffix, &contact.suffix);
    let sent_gender = body.gender_id.map(|g| g.map(Id));
    let sent_pronoun = body.pronoun_id.map(|p| p.map(Id));
    let template_id = body.template_id.map(Id);

    let mut v = Validator::new();
    if names_sent {
        v.required("first_name", &first_name);
        check_names(
            &mut v,
            [
                ("first_name", first_name.as_deref()),
                ("last_name", last_name.as_deref()),
                ("middle_name", middle_name.as_deref()),
                ("nickname", nickname.as_deref()),
                ("maiden_name", maiden_name.as_deref()),
                ("prefix", prefix.as_deref()),
                ("suffix", suffix.as_deref()),
            ],
        );
    }
    check_account_rows(&state, &mut v, account_id, sent_gender.flatten(), sent_pronoun.flatten(), template_id).await?;
    v.finish()?;

    let tx = state.db.begin().await?;
    let mut current = contact;
    if names_sent {
        current = UpdateContact {
            account_id,
            vault_id,
            author_id,
            contact_id,
            first_name: first_name.unwrap_or_default(),
            last_name,
            middle_name,
            nickname,
            maiden_name,
            gender_id: sent_gender.unwrap_or(current.gender_id),
            pronoun_id: sent_pronoun.unwrap_or(current.pronoun_id),
            suffix,
            prefix,
        }
        .execute(&tx)
        .await?;
    }
    if body.listed.is_some_and(|l| l != current.listed) {
        current = ToggleArchiveContact { account_id, vault_id, author_id, contact_id }.execute(&tx).await?;
    }
    if let Some(favorite) = body.is_favorite
        && favorite != is_favorite(&tx, author_id, &current).await?
    {
        current = ToggleFavoriteContact { account_id, vault_id, author_id, contact_id }.execute(&tx).await?;
    }
    if body.show_quick_facts.is_some_and(|s| s != current.show_quick_facts) {
        ToggleQuickFactModule { account_id, vault_id, author_id, contact_id }.execute(&tx).await?;
    }
    if let Some(template_id) = template_id {
        UpdateContactTemplate { account_id, vault_id, author_id, contact_id, template_id }.execute(&tx).await?;
    }
    tx.commit().await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    Ok(Json(Contact::load(&state.db, author_id, contact).await?))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/contacts/{contact_id}",
    operation_id = "deleteContact",
    tag = "Contacts",
    summary = "Delete a contact",
    description = "Deletes the contact's files (and their bytes, E009), then soft-deletes the contact. 409 when `can_be_deleted` is false (a user's own contact).",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 409, description = "State or uniqueness conflict (`conflict`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R044"])), ("x-services" = json!(["DestroyContact"])))
)]
pub async fn delete_contact(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    let files = files_of(&state.db, contact.id).await?;
    let tx = state.db.begin().await?;
    DestroyContact { account_id: id.user.account_id, vault_id, author_id: id.user.id, contact_id: contact.id }
        .execute(&tx)
        .await?;
    tx.commit().await?;
    for f in files {
        state.storage.delete(f.vault_id, &f.uuid).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/contacts/{contact_id}/view",
    operation_id = "recordContactView",
    tag = "Contacts",
    summary = "Count one view of a contact by the current user",
    description = "Increments `contact_vault_user.number_of_views`, which orders `listMostConsultedContacts`. Today R041 does this on every page load; the SPA calls it when it opens the contact page. Not counted for a contact without a template, as today.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R041"])), ("x-services" = json!(["UpdateContactView"])))
)]
pub async fn record_contact_view(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    // R041 redirects a contact without a template to the template picker
    // before counting the view.
    if contact.template_id.is_some() {
        let tx = state.db.begin().await?;
        UpdateContactView { account_id: id.user.account_id, vault_id, author_id: id.user.id, contact_id: contact.id }
            .execute(&tx)
            .await?;
        tx.commit().await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/contacts/{contact_id}/move",
    operation_id = "moveContact",
    tag = "Contacts",
    summary = "Move a contact to another vault of the account",
    description = "Needs edit rights in both vaults (403 otherwise). The contact's company moves along when it has no other contact; otherwise it is copied into the target vault. Sets `last_updated_at`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    request_body = ContactMove,
    responses((status = 200, description = "The contact, now in the target vault.", body = Contact), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R054"])), ("x-services" = json!(["MoveContactToAnotherVault"])))
)]
pub async fn move_contact(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<ContactMove>,
) -> ApiResult<Json<Contact>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    let mut v = Validator::new();
    if v.required("other_vault_id", &body.other_vault_id)
        && let Some(other) = body.other_vault_id
        && vaults::Entity::find_by_id(other)
            .filter(vaults::Column::AccountId.eq(id.user.account_id))
            .one(&state.db)
            .await?
            .is_none()
    {
        v.fail("other_vault_id", "exists", &[]);
    }
    v.finish()?;
    let tx = state.db.begin().await?;
    let moved = MoveContactToAnotherVault {
        account_id: id.user.account_id,
        vault_id,
        other_vault_id: body.other_vault_id.unwrap_or_default(),
        author_id: id.user.id,
        contact_id: contact.id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(Contact::load(&state.db, id.user.id, moved).await?))
}

// ---------------------------------------------------------------- avatar

/// An `If-None-Match` header that matches `etag`.
fn not_modified(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v == "*" || v.split(',').any(|t| t.trim() == etag))
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/contacts/{contact_id}/avatar",
    operation_id = "getContactAvatar",
    tag = "Contacts",
    summary = "The contact's avatar image",
    description = "The uploaded avatar's 300×300 `thumbnail` variant when the contact has one, else the MultiAvatar SVG generated from `first_name + ' ' + last_name`, or from a random name when `first_name` is null, as `AvatarHelper` does (X021). The URL doesn't change with the avatar, so it is served with an `ETag` and `Cache-Control: private, no-cache`.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "The image.", content_type = "image/jpeg"), (status = 304, description = "Not modified (`If-None-Match` matched)."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["X021"])), ("x-services" = json!([])))
)]
pub async fn get_contact_avatar(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    let cache = HeaderValue::from_static(AVATAR_CACHE);
    if let Some(file) = avatar_file(&state.db, &contact).await? {
        match crate::http::files::serve(&state, &file, Variant::Thumbnail, &headers).await {
            Ok(mut res) => {
                res.headers_mut().insert(header::CACHE_CONTROL, cache);
                return Ok(res);
            }
            // The bytes are gone: the generated avatar, as for no file.
            Err(e) if e.code == Code::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    // `AvatarHelper::generateRandomAvatar`: a random name when there is no
    // first name.
    let name = match &contact.first_name {
        Some(first) => format!("{first} {}", contact.last_name.as_deref().unwrap_or_default()),
        None => crate::crypto::random_string(16),
    };
    let svg = crate::multiavatar::svg(&name);
    let etag = format!("\"svg-{}\"", &crate::crypto::sha256_hex(svg.as_bytes())[..32]);
    if not_modified(&headers, &etag) {
        return Ok((
            StatusCode::NOT_MODIFIED,
            [(header::ETAG, etag), (header::CACHE_CONTROL, AVATAR_CACHE.to_owned())],
        )
            .into_response());
    }
    Ok((
        [
            (header::CONTENT_TYPE, "image/svg+xml".to_owned()),
            (header::ETAG, etag),
            (header::CACHE_CONTROL, AVATAR_CACHE.to_owned()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
        ],
        svg,
    )
        .into_response())
}

#[utoipa::path(
    put,
    path = "/vaults/{vault_id}/contacts/{contact_id}/avatar",
    operation_id = "setContactAvatar",
    tag = "Contacts",
    summary = "Upload a photo as the contact's avatar",
    description = "Stores the file (type `avatar`) and sets it as the avatar in one call (api-design.md §10). The previous avatar file is deleted. Sets `last_updated_at` and writes a `changed_avatar` feed item. JPEG, PNG, GIF or WebP only.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    request_body(content_type = "multipart/form-data", content = FileUpload),
    responses((status = 200, description = "The stored avatar file.", body = File), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 413, description = "Upload above the per-file limit (`payload_too_large`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R058"])), ("x-services" = json!(["UploadFile", "UpdatePhotoAsAvatar"])))
)]
pub async fn set_contact_avatar(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    multipart: Multipart,
) -> ApiResult<Json<File>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    let upload = crate::http::files::receive(&state, multipart, Accept::Images).await?;
    let previous = avatar_file(&state.db, &contact).await?;
    let key = state.storage.put(vault_id, &upload.bytes).await.map_err(ApiError::internal)?;
    let stored = async {
        let tx = state.db.begin().await?;
        let file = UploadFile {
            account_id: id.user.account_id,
            vault_id,
            author_id: id.user.id,
            uuid: key.clone(),
            name: upload.name.clone(),
            mime_type: upload.mime_type.clone(),
            size: upload.size(),
            r#type: "avatar".into(),
        }
        .execute(&tx)
        .await?;
        UpdatePhotoAsAvatar {
            account_id: id.user.account_id,
            vault_id,
            author_id: id.user.id,
            contact_id: contact.id,
            file_id: Some(file.id),
        }
        .execute(&tx)
        .await?;
        tx.commit().await?;
        Ok::<_, ApiError>(file)
    }
    .await;
    match stored {
        Ok(file) => {
            if let Some(old) = previous {
                state.storage.delete(old.vault_id, &old.uuid).await;
            }
            Ok(Json(file.into()))
        }
        Err(e) => {
            state.storage.delete(vault_id, &key).await;
            Err(e)
        }
    }
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/contacts/{contact_id}/avatar",
    operation_id = "deleteContactAvatar",
    tag = "Contacts",
    summary = "Remove the uploaded avatar",
    description = "Deletes the avatar file; the contact falls back to the generated avatar. Sets `last_updated_at` and writes a `changed_avatar` feed item.",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R059"])), ("x-services" = json!(["DestroyAvatar"])))
)]
pub async fn delete_contact_avatar(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    let previous = avatar_file(&state.db, &contact).await?;
    let tx = state.db.begin().await?;
    DestroyAvatar { account_id: id.user.account_id, vault_id, author_id: id.user.id, contact_id: contact.id }
        .execute(&tx)
        .await?;
    tx.commit().await?;
    if let Some(old) = previous {
        state.storage.delete(old.vault_id, &old.uuid).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- quick facts

async fn quick_fact_of(state: &AppState, contact_id: Uuid, quick_fact_id: Id) -> ApiResult<quick_facts::Model> {
    quick_facts::Entity::find_by_id(quick_fact_id)
        .filter(quick_facts::Column::ContactId.eq(contact_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// `'content' => 'required|string|max:255'`.
fn check_content(v: &mut Validator, content: &Option<String>) {
    if v.required("content", content) {
        v.max_len("content", content.as_deref(), 255);
    }
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListContactQuickFactsQuery {
    /// Only the facts of this quick fact template.
    #[param(value_type = Option<i64>)]
    pub vault_quick_facts_template_id: Option<Id>,
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/contacts/{contact_id}/quick-facts",
    operation_id = "listContactQuickFacts",
    tag = "Contacts",
    summary = "List a contact's quick facts",
    description = "The quick facts block loads one template's facts at a time (R046).",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ListContactQuickFactsQuery),
    responses((status = 200, description = "Quick facts, oldest first; not paginated.", body = QuickFactList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R046"])), ("x-services" = json!([])))
)]
pub async fn list_contact_quick_facts(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Query(query): Query<ListContactQuickFactsQuery>,
) -> ApiResult<Json<QuickFactList>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    let mut select = quick_facts::Entity::find().filter(quick_facts::Column::ContactId.eq(contact.id));
    if let Some(template_id) = query.vault_quick_facts_template_id {
        // R046: `$contact->vault->quickFactsTemplateEntries()->findOrFail($templateId)`.
        vault_quick_facts_templates::Entity::find_by_id(template_id)
            .filter(vault_quick_facts_templates::Column::VaultId.eq(vault_id))
            .one(&state.db)
            .await?
            .ok_or_else(ApiError::not_found)?;
        select = select.filter(quick_facts::Column::VaultQuickFactsTemplateId.eq(template_id));
    }
    let rows = select.order_by_asc(quick_facts::Column::Id).all(&state.db).await?;
    Ok(Json(QuickFactList { data: rows.into_iter().map(Into::into).collect() }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/contacts/{contact_id}/quick-facts",
    operation_id = "createContactQuickFact",
    tag = "Contacts",
    summary = "Add a quick fact",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    request_body = QuickFactCreate,
    responses((status = 201, description = "The created quick fact.", body = QuickFact), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R047"])), ("x-services" = json!(["CreateQuickFact"])))
)]
pub async fn create_contact_quick_fact(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<QuickFactCreate>,
) -> ApiResult<(StatusCode, Json<QuickFact>)> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    let template_id = body.vault_quick_facts_template_id.map(Id);
    let content = clean(body.content);
    let mut v = Validator::new();
    if v.required("vault_quick_facts_template_id", &template_id)
        && let Some(t) = template_id
        && vault_quick_facts_templates::Entity::find_by_id(t)
            .filter(vault_quick_facts_templates::Column::VaultId.eq(vault_id))
            .one(&state.db)
            .await?
            .is_none()
    {
        v.fail("vault_quick_facts_template_id", "exists", &[]);
    }
    check_content(&mut v, &content);
    v.finish()?;
    let tx = state.db.begin().await?;
    let fact = CreateQuickFact {
        account_id: id.user.account_id,
        author_id: id.user.id,
        contact_id: contact.id,
        vault_id,
        vault_quick_facts_template_id: template_id.unwrap_or(Id(0)),
        content: content.unwrap_or_default(),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(fact.into())))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/contacts/{contact_id}/quick-facts/{quick_fact_id}",
    operation_id = "updateContactQuickFact",
    tag = "Contacts",
    summary = "Edit a quick fact",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("quick_fact_id" = i64, Path)),
    request_body = QuickFactUpdate,
    responses((status = 200, description = "The updated quick fact.", body = QuickFact), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R049"])), ("x-services" = json!(["UpdateQuickFact"])))
)]
pub async fn update_contact_quick_fact(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, quick_fact_id)): Path<(Uuid, Uuid, Id)>,
    Json(body): Json<QuickFactUpdate>,
) -> ApiResult<Json<QuickFact>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    let fact = quick_fact_of(&state, contact.id, quick_fact_id).await?;
    let Some(sent) = body.content else { return Ok(Json(fact.into())) };
    let content = clean(Some(sent));
    let mut v = Validator::new();
    check_content(&mut v, &content);
    v.finish()?;
    let tx = state.db.begin().await?;
    let fact = UpdateQuickFact {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        quick_fact_id: fact.id,
        content: content.unwrap_or_default(),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(fact.into()))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/contacts/{contact_id}/quick-facts/{quick_fact_id}",
    operation_id = "deleteContactQuickFact",
    tag = "Contacts",
    summary = "Delete a quick fact",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("quick_fact_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R050"])), ("x-services" = json!(["DestroyQuickFact"])))
)]
pub async fn delete_contact_quick_fact(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, quick_fact_id)): Path<(Uuid, Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    let fact = quick_fact_of(&state, contact.id, quick_fact_id).await?;
    let tx = state.db.begin().await?;
    DestroyQuickFact {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        quick_fact_id: fact.id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- feed

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListContactFeedItemsQuery {
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/contacts/{contact_id}/feed",
    operation_id = "listContactFeedItems",
    tag = "Contacts",
    summary = "A contact's activity feed, newest first",
    description = "Feed items written by the services (X012), ordered by `created_at` descending, 15 per page (\"load previous entries\" asks for the next page).",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ListContactFeedItemsQuery),
    responses((status = 200, description = "Feed items.", body = FeedItemList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R060", "X012"])), ("x-services" = json!([])))
)]
pub async fn list_contact_feed_items(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Query(query): Query<ListContactFeedItemsQuery>,
) -> ApiResult<Json<FeedItemList>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    let (items, meta) = paginate(&state.db, feed_of(contact.id), &page_query(query.page, query.per_page), 15).await?;
    Ok(Json(FeedItemList { data: FeedItem::load_many(&state.db, vault_id, items).await?, meta }))
}

/// The operations of this module.
pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_contacts, create_contact))
        .routes(routes!(list_most_consulted_contacts))
        .routes(routes!(get_contact, update_contact, delete_contact))
        .routes(routes!(record_contact_view))
        .routes(routes!(move_contact))
        .routes(routes!(get_contact_avatar, set_contact_avatar, delete_contact_avatar))
        .routes(routes!(list_contact_quick_facts, create_contact_quick_fact))
        .routes(routes!(update_contact_quick_fact, delete_contact_quick_fact))
        .routes(routes!(list_contact_feed_items))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_sort_column_from_the_name_order() {
        use sea_orm::IdenStatic;
        let column = |order: &str| name_order_column(order).as_str();
        assert_eq!(column("%first_name% %last_name%"), "first_name");
        assert_eq!(column("%last_name% %first_name%"), "last_name");
        assert_eq!(column("%nickname%"), "nickname");
        assert_eq!(column("Mr %last_name%"), "first_name");
    }

    #[test]
    fn computes_streaks_like_the_goals_module() {
        let d = |m, day| NaiveDate::from_ymd_opt(2026, m, day).unwrap();
        let today = d(3, 10);
        assert_eq!(streak_data(&[], today), (0, 0));
        assert_eq!(streak_data(&[d(3, 8), d(3, 9), d(3, 10)], today), (3, 3));
        assert_eq!(streak_data(&[d(3, 1), d(3, 2), d(3, 5)], today), (2, 0));
        assert_eq!(streak_data(&[d(3, 1), d(3, 9), d(3, 10)], today), (2, 2));
    }
}

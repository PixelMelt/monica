//! `/api/v1` operations: journals.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::base::File;
use super::base::FileUpload;
use super::contact_modules_b::MoodTrackingEvent;
use super::vault_settings::{MoodTrackingParameter, Tag};
use super::views::ContactCard;
use crate::db::id::Id;
use crate::db::timestamp::Timestamp;
use crate::db::uuid::Uuid;
use crate::domains::base::{VaultPermission, value_or_null};
use crate::domains::contact::manage_documents::{DestroyFile, UploadFile};
use crate::domains::settings::manage_storage;
use crate::domains::vault::manage_journals::{
    AddContactToPost, AddPhotoToPost, AddPostToSliceOfLife, AssignTag, CreateJournal, CreateJournalMetric, CreatePost,
    CreatePostMetric, CreateSliceOfLife, DestroyJournal, DestroyJournalMetric, DestroyPost, DestroyPostMetric,
    DestroySliceOfLife, IncrementPostReadCounter, RemoveContactFromPost, RemovePostFromSliceOfLife,
    RemoveSliceOfLifeCoverImage, RemoveTag, SetSliceOfLifeCoverImage, UpdateJournal, UpdatePost, UpdatePostSection,
    UpdateSliceOfLife,
};
use crate::domains::vault::manage_vault_settings::CreateTag;
use crate::entities::{
    contact_post, contacts, files, journal_metrics, journals, mood_tracking_events, mood_tracking_parameters,
    post_metrics, post_sections, post_tag, post_templates, posts, slice_of_lives, tags,
};
use crate::error::{ApiError, ApiResult};
use crate::http::access::{self, VaultAccess};
use crate::http::auth::Auth;
use crate::http::files::{Accept, Upload, receive};
use crate::http::json::Json;
use crate::http::session::Identity;
use crate::http::state::AppState;
use crate::validate::{Validator, clean};
use axum::extract::Multipart;
use axum::extract::Path;
use axum::extract::Query;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{Datelike, NaiveDate, NaiveTime, Utc};
use sea_orm::{ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, TransactionTrait};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

#[derive(Serialize, ToSchema)]
pub struct Journal {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = uuid::Uuid)]
    pub vault_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    /// Computed. `written_at` of the journal's latest post; null when it has none.
    pub last_post_written_at: Option<NaiveDate>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct JournalList {
    pub data: Vec<Journal>,
}

/// The journal page for one year (api-design.md §12).
#[derive(Serialize, ToSchema)]
pub struct JournalOverview {
    pub journal: Journal,
    /// The year shown.
    pub year: i64,
    /// Always 12 entries, December first.
    pub months: Vec<JournalOverviewMonth>,
    /// Every year with at least one post in the journal, descending.
    pub years: Vec<JournalOverviewYear>,
    /// Tags assigned to at least one post of the journal, by name.
    pub tags: Vec<JournalOverviewTag>,
    /// All slices of life of the journal, by id.
    pub slices: Vec<SliceOfLife>,
}

/// A post in a list: the journal page, a slice of life page, the contact
/// page's posts module and the calendar.
#[derive(Serialize, ToSchema)]
pub struct PostSummary {
    #[schema(value_type = i64)]
    pub id: Id,
    pub journal: PostSummaryJournal,
    pub slice_of_life_id: Option<i64>,
    /// Null when untitled (the client shows its "Undefined" label).
    pub title: Option<String>,
    pub published: bool,
    pub written_at: NaiveDate,
    /// Computed. The first section (by position) with content, cut to 200
    /// characters with `...` appended when cut (as `Str::limit`); null
    /// when no section has content. Markdown, unrendered.
    pub excerpt: Option<String>,
    /// Computed. The post's first photo (lowest id), or null.
    pub first_photo: Option<File>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

/// A post with everything its show and edit pages display.
#[derive(Serialize, ToSchema)]
pub struct Post {
    #[schema(value_type = i64)]
    pub id: Id,
    pub journal: PostJournal,
    pub slice_of_life: Option<SliceOfLife>,
    /// Null when untitled (the client shows its "Undefined" label).
    pub title: Option<String>,
    pub published: bool,
    /// The column is a datetime; the API uses its date.
    pub written_at: NaiveDate,
    pub view_count: i64,
    /// Computed. Words in all section contents.
    pub word_count: i64,
    /// Computed. `max(1, round(word_count / 200))`.
    pub time_to_read_in_minute: i64,
    /// All sections, by `position`. The show page hides those whose `content` is null.
    pub sections: Vec<PostSection>,
    /// The post's tags, by name.
    pub tags: Vec<Tag>,
    /// Contacts mentioned in the post, with what the show page's hover card shows (`ContactCardHelper`).
    pub contacts: Vec<ContactCard>,
    /// The post's photos, by id.
    pub photos: Vec<File>,
    /// One entry per metric of the journal (by id), with this post's values.
    pub metrics: Vec<PostMetricItem>,
    /// Computed, per requesting user: the mood tracking events of the
    /// user's own contact in this vault rated on `written_at`'s date. Null
    /// when the user has no contact in the vault.
    pub mood_tracking_events: Option<Vec<MoodTrackingEvent>>,
    /// Computed. The latest post of the journal written on an earlier day, or null.
    pub previous_post: Option<PostNeighbour>,
    /// Computed. The earliest post of the journal written on a later day, or null.
    pub next_post: Option<PostNeighbour>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

/// The previous or next post, for the show page's navigation.
#[derive(Serialize, ToSchema)]
pub struct PostNeighbour {
    #[schema(value_type = i64)]
    pub id: Id,
    pub title: Option<String>,
    pub written_at: NaiveDate,
}

#[derive(Serialize, ToSchema)]
pub struct PostSection {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = i64)]
    pub post_id: Id,
    pub position: i64,
    /// Copied from the post template section when the post was created.
    pub label: String,
    /// Markdown
    pub content: Option<String>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct PostMetric {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = i64)]
    pub post_id: Id,
    #[schema(value_type = i64)]
    pub journal_metric_id: Id,
    pub value: i64,
    pub label: Option<String>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct JournalMetric {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = i64)]
    pub journal_id: Id,
    pub label: String,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct JournalMetricList {
    pub data: Vec<JournalMetric>,
}

#[derive(Serialize, ToSchema)]
pub struct SliceOfLife {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = i64)]
    pub journal_id: Id,
    pub name: String,
    pub description: Option<String>,
    /// Cover image, served by GET /vaults/{vault_id}/files/{file_id}/content.
    pub file_cover_image_id: Option<i64>,
    /// Computed. Earliest `written_at` of the slice's posts (today's `date_range` start).
    pub oldest_post_written_at: Option<NaiveDate>,
    /// Computed. Latest `written_at` of the slice's posts (today's `date_range` end).
    pub newest_post_written_at: Option<NaiveDate>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
}

#[derive(Serialize, ToSchema)]
pub struct SliceOfLifeDetail {
    #[schema(value_type = i64)]
    pub id: Id,
    #[schema(value_type = i64)]
    pub journal_id: Id,
    pub name: String,
    pub description: Option<String>,
    /// Cover image, served by GET /vaults/{vault_id}/files/{file_id}/content.
    pub file_cover_image_id: Option<i64>,
    /// Computed. Earliest `written_at` of the slice's posts (today's `date_range` start).
    pub oldest_post_written_at: Option<NaiveDate>,
    /// Computed. Latest `written_at` of the slice's posts (today's `date_range` end).
    pub newest_post_written_at: Option<NaiveDate>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: Timestamp,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: Timestamp,
    pub journal: SliceOfLifeDetailJournal,
    /// The slice's posts, `written_at` descending.
    pub posts: Vec<PostSummary>,
    /// Computed. Distinct contacts mentioned in those posts, with what the hover card shows (`ContactCardHelper`).
    pub contacts: Vec<ContactCard>,
}

#[derive(Serialize, ToSchema)]
pub struct SliceOfLifeList {
    pub data: Vec<SliceOfLife>,
}

#[derive(Serialize, ToSchema)]
pub struct JournalPhoto {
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
    /// The post the photo belongs to.
    #[schema(value_type = i64)]
    pub post_id: Id,
}

#[derive(Serialize, ToSchema)]
pub struct JournalPhotoList {
    pub data: Vec<JournalPhoto>,
}

#[derive(Deserialize, ToSchema)]
pub struct JournalCreate {
    pub name: Option<String>,
    pub description: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct JournalUpdate {
    pub name: Option<String>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub description: Option<Option<String>>,
}

#[derive(Deserialize, ToSchema)]
pub struct PostCreate {
    /// One of the account's post templates (`listPostTemplates`); otherwise 422.
    pub post_template_id: Option<i64>,
    pub title: Option<String>,
    /// Defaults to today (UTC).
    pub written_at: Option<NaiveDate>,
    pub published: Option<bool>,
}

#[derive(Deserialize, ToSchema)]
pub struct PostUpdate {
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub title: Option<Option<String>>,
    pub written_at: Option<NaiveDate>,
    /// Section contents to change; sections not listed are unchanged. Each
    /// `id` must be a section of this post (422 otherwise).
    pub sections: Option<Vec<PostUpdateSection>>,
}

#[derive(Deserialize, ToSchema)]
pub struct PostTagCreate {
    pub name: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct PostSliceSet {
    /// A slice of life of the same journal; otherwise 422.
    pub slice_of_life_id: Option<i64>,
}

#[derive(Deserialize, ToSchema)]
pub struct PostMetricCreate {
    /// A metric of the post's journal; otherwise 422.
    pub journal_metric_id: Option<i64>,
    pub value: Option<i64>,
    pub label: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct SliceOfLifeCreate {
    pub name: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct SliceOfLifeUpdate {
    pub name: Option<String>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub description: Option<Option<String>>,
}

#[derive(Deserialize, ToSchema)]
pub struct JournalMetricCreate {
    pub label: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct JournalOverviewMonth {
    pub month: i64,
    pub post_count: i64,
    /// Posts written that month, `written_at` descending.
    pub posts: Vec<PostSummary>,
}

#[derive(Serialize, ToSchema)]
pub struct JournalOverviewYear {
    pub year: i64,
    pub post_count: i64,
}

#[derive(Serialize, ToSchema)]
pub struct JournalOverviewTag {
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
    /// Computed. Number of posts with this tag in the whole vault, as today.
    pub post_count: i64,
}

#[derive(Serialize, ToSchema)]
pub struct PostSummaryJournal {
    #[schema(value_type = i64)]
    pub id: Id,
    pub name: String,
}

#[derive(Serialize, ToSchema)]
pub struct PostJournal {
    #[schema(value_type = i64)]
    pub id: Id,
    pub name: String,
}

#[derive(Serialize, ToSchema)]
pub struct PostMetricItem {
    pub journal_metric: JournalMetric,
    /// Computed. Sum of the values in `post_metrics`.
    pub total: i64,
    pub post_metrics: Vec<PostMetric>,
}

#[derive(Serialize, ToSchema)]
pub struct SliceOfLifeDetailJournal {
    #[schema(value_type = i64)]
    pub id: Id,
    pub name: String,
}

#[derive(Deserialize, ToSchema)]
pub struct PostUpdateSection {
    #[schema(value_type = Option<i64>)]
    pub id: Option<Id>,
    /// Markdown.
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub content: Option<Option<String>>,
}

/// `Post::class`, the `fileable_type` of post photos.
const POST_FILEABLE: &str = "App\\Models\\Post";

/// `SliceOfLife::class`, the `fileable_type` of slice covers.
const SLICE_FILEABLE: &str = "App\\Models\\SliceOfLife";

fn midnight(day: NaiveDate) -> Timestamp {
    Timestamp(day.and_time(NaiveTime::MIN))
}

/// The last second of `day` (stored datetimes have no fractions).
fn end_of_day(day: NaiveDate) -> Timestamp {
    Timestamp(day.and_hms_opt(23, 59, 59).expect("a valid time"))
}

/// `Str::limit($value, $limit)`: at most `limit` characters; a cut value
/// loses its trailing whitespace (`rtrim`) and ends with `...`.
fn limit(value: &str, limit: usize) -> String {
    if value.chars().count() <= limit {
        return value.to_owned();
    }
    let cut: String = value.chars().take(limit).collect();
    format!("{}...", cut.trim_end_matches([' ', '\t', '\n', '\r', '\0', '\x0B']))
}

/// `Str::wordCount`, PHP's `str_word_count` in the C locale: runs of ASCII
/// letters, `'` and `-`, where the string's first `'` or `-` and its last
/// `-` don't count.
fn word_count(s: &str) -> i64 {
    let b = s.as_bytes();
    if b.is_empty() {
        return 0;
    }
    let (mut p, mut e) = (0, b.len());
    if b[0] == b'\'' || b[0] == b'-' {
        p += 1;
    }
    if b[e - 1] == b'-' {
        e -= 1;
    }
    let mut count = 0;
    while p < e {
        let start = p;
        while p < e && (b[p].is_ascii_alphabetic() || b[p] == b'\'' || b[p] == b'-') {
            p += 1;
        }
        if p > start {
            count += 1;
        }
        p += 1;
    }
    count
}

/// `$post->files` of these posts.
fn post_files(post_ids: Vec<Id>) -> Condition {
    Condition::all().add(files::Column::FileableType.eq(POST_FILEABLE)).add(files::Column::FileableId.is_in(post_ids))
}

/// The cover files of these slices, as Q7 deletes them with the slices:
/// `file_cover_image_id`, and covers still attached to the slice.
fn slice_files(slices: &[slice_of_lives::Model]) -> Condition {
    Condition::any().add(files::Column::Id.is_in(slices.iter().filter_map(|s| s.file_cover_image_id))).add(
        Condition::all()
            .add(files::Column::FileableType.eq(SLICE_FILEABLE))
            .add(files::Column::FileableId.is_in(slices.iter().map(|s| s.id))),
    )
}

/// Deletes the bytes of `files` rows that are gone (E009) right away, rather
/// than at the next storage sweep.
async fn purge(state: &AppState, rows: &[files::Model]) {
    for f in rows {
        state.storage.delete(f.vault_id, &f.uuid).await;
    }
}

/// `$vault->journals()->findOrFail($id)`.
async fn find_journal(state: &AppState, vault_id: Uuid, journal_id: Id) -> ApiResult<journals::Model> {
    journals::Entity::find_by_id(journal_id)
        .filter(journals::Column::VaultId.eq(vault_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// The journal and post of the path: 404 unless the post is in the journal.
async fn find_post(
    state: &AppState,
    vault_id: Uuid,
    journal_id: Id,
    post_id: Id,
) -> ApiResult<(journals::Model, posts::Model)> {
    let journal = find_journal(state, vault_id, journal_id).await?;
    let post = posts::Entity::find_by_id(post_id)
        .filter(posts::Column::JournalId.eq(journal.id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok((journal, post))
}

/// `$journal->slicesOfLife()->findOrFail($id)` (F1).
async fn find_slice(
    state: &AppState,
    vault_id: Uuid,
    journal_id: Id,
    slice_id: Id,
) -> ApiResult<(journals::Model, slice_of_lives::Model)> {
    let journal = find_journal(state, vault_id, journal_id).await?;
    let slice = journal_slice(state, journal.id, slice_id).await?.ok_or_else(ApiError::not_found)?;
    Ok((journal, slice))
}

async fn journal_slice(state: &AppState, journal_id: Id, slice_id: Id) -> ApiResult<Option<slice_of_lives::Model>> {
    Ok(slice_of_lives::Entity::find_by_id(slice_id)
        .filter(slice_of_lives::Column::JournalId.eq(journal_id))
        .one(&state.db)
        .await?)
}

fn check_name(v: &mut Validator, field: &str, name: &Option<String>) {
    if v.required(field, name) {
        v.max_len(field, name.as_deref(), 255);
    }
}

/// A PATCH of a required string: absent keeps `current`, present is
/// [`clean`]ed and must not be empty.
fn patched_name(v: &mut Validator, field: &str, value: Option<String>, current: &str) -> String {
    match value {
        Some(n) => {
            let n = clean(Some(n));
            check_name(v, field, &n);
            n.unwrap_or_default()
        }
        None => current.to_owned(),
    }
}

/// A PATCH of a nullable string: absent keeps `current`, `null` clears it.
fn patched_text(
    v: &mut Validator,
    field: &str,
    value: Option<Option<String>>,
    current: &Option<String>,
    max: usize,
) -> Option<String> {
    match value {
        Some(d) => {
            let d = clean(d);
            v.max_len(field, d.as_deref(), max);
            d
        }
        None => current.clone(),
    }
}

fn tag(t: tags::Model) -> Tag {
    Tag {
        id: t.id,
        vault_id: t.vault_id,
        name: t.name,
        slug: t.slug,
        posts_count: None,
        created_at: t.created_at.unwrap_or_else(crate::db::now),
        updated_at: t.updated_at.unwrap_or_else(crate::db::now),
    }
}

impl Journal {
    /// `JournalIndexViewHelper::dto`, with the date of the latest post.
    async fn load<C: ConnectionTrait>(db: &C, j: journals::Model) -> ApiResult<Journal> {
        let latest = posts::Entity::find()
            .filter(posts::Column::JournalId.eq(j.id))
            .order_by_desc(posts::Column::WrittenAt)
            .one(db)
            .await?;
        Ok(Journal {
            id: j.id,
            vault_id: j.vault_id,
            name: j.name,
            description: j.description,
            last_post_written_at: latest.map(|p| p.written_at.0.date()),
            created_at: j.created_at.unwrap_or_else(crate::db::now),
            updated_at: j.updated_at.unwrap_or_else(crate::db::now),
        })
    }
}

impl SliceOfLife {
    /// The slices with `SliceOfLifeHelper::getDateRange`'s oldest and newest
    /// post dates.
    async fn load_many<C: ConnectionTrait>(db: &C, slices: Vec<slice_of_lives::Model>) -> ApiResult<Vec<SliceOfLife>> {
        let mut ranges: HashMap<Id, (NaiveDate, NaiveDate)> = HashMap::new();
        if !slices.is_empty() {
            let posts = posts::Entity::find()
                .filter(posts::Column::SliceOfLifeId.is_in(slices.iter().map(|s| s.id)))
                .all(db)
                .await?;
            for p in posts {
                let Some(slice_id) = p.slice_of_life_id else { continue };
                let day = p.written_at.0.date();
                ranges.entry(slice_id).and_modify(|r| *r = (r.0.min(day), r.1.max(day))).or_insert((day, day));
            }
        }
        Ok(slices
            .into_iter()
            .map(|s| {
                let range = ranges.get(&s.id).copied();
                SliceOfLife {
                    id: s.id,
                    journal_id: s.journal_id,
                    name: s.name,
                    description: s.description,
                    file_cover_image_id: s.file_cover_image_id.map(|f| f.0),
                    oldest_post_written_at: range.map(|r| r.0),
                    newest_post_written_at: range.map(|r| r.1),
                    created_at: s.created_at.unwrap_or_else(crate::db::now),
                    updated_at: s.updated_at.unwrap_or_else(crate::db::now),
                }
            })
            .collect())
    }

    async fn load<C: ConnectionTrait>(db: &C, slice: slice_of_lives::Model) -> ApiResult<SliceOfLife> {
        Ok(Self::load_many(db, vec![slice]).await?.pop().expect("one slice"))
    }
}

impl PostSummary {
    /// The list form of each post, in their order: what the journal page,
    /// a slice of life page, the contact page's posts module and the
    /// calendar show of a post.
    pub async fn load_many<C: ConnectionTrait>(db: &C, posts: Vec<posts::Model>) -> ApiResult<Vec<PostSummary>> {
        if posts.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<Id> = posts.iter().map(|p| p.id).collect();
        let journal_ids: HashSet<Id> = posts.iter().map(|p| p.journal_id).collect();
        let journals: HashMap<Id, journals::Model> = journals::Entity::find()
            .filter(journals::Column::Id.is_in(journal_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|j| (j.id, j))
            .collect();

        // `Post::excerpt`: the first section with content.
        let mut excerpts: HashMap<Id, String> = HashMap::new();
        let sections = post_sections::Entity::find()
            .filter(post_sections::Column::PostId.is_in(ids.clone()))
            .filter(post_sections::Column::Content.is_not_null())
            .order_by_asc(post_sections::Column::Position)
            .order_by_asc(post_sections::Column::Id)
            .all(db)
            .await?;
        for s in sections {
            if let Some(content) = s.content {
                excerpts.entry(s.post_id).or_insert_with(|| limit(&content, 200));
            }
        }

        // `$post->files->first()`.
        let mut photos: HashMap<Id, files::Model> = HashMap::new();
        for f in files::Entity::find().filter(post_files(ids)).order_by_asc(files::Column::Id).all(db).await? {
            if let Some(post_id) = f.fileable_id {
                photos.entry(post_id).or_insert(f);
            }
        }

        posts
            .into_iter()
            .map(|p| {
                let journal =
                    journals.get(&p.journal_id).ok_or_else(|| ApiError::internal("a post without journal"))?;
                Ok(PostSummary {
                    id: p.id,
                    journal: PostSummaryJournal { id: journal.id, name: journal.name.clone() },
                    slice_of_life_id: p.slice_of_life_id.map(|s| s.0),
                    title: value_or_null(p.title),
                    published: p.published,
                    written_at: p.written_at.0.date(),
                    excerpt: excerpts.remove(&p.id),
                    first_photo: photos.remove(&p.id).map(Into::into),
                    created_at: p.created_at.unwrap_or_else(crate::db::now),
                    updated_at: p.updated_at.unwrap_or_else(crate::db::now),
                })
            })
            .collect()
    }
}

impl From<post_sections::Model> for PostSection {
    fn from(s: post_sections::Model) -> Self {
        PostSection {
            id: s.id,
            post_id: s.post_id,
            position: i64::from(s.position),
            label: s.label,
            content: s.content,
            created_at: s.created_at.unwrap_or_else(crate::db::now),
            updated_at: s.updated_at.unwrap_or_else(crate::db::now),
        }
    }
}

impl From<post_metrics::Model> for PostMetric {
    fn from(m: post_metrics::Model) -> Self {
        PostMetric {
            id: m.id,
            post_id: m.post_id,
            journal_metric_id: m.journal_metric_id,
            value: i64::from(m.value),
            label: m.label,
            created_at: m.created_at.unwrap_or_else(crate::db::now),
            updated_at: m.updated_at.unwrap_or_else(crate::db::now),
        }
    }
}

impl From<journal_metrics::Model> for JournalMetric {
    fn from(m: journal_metrics::Model) -> Self {
        JournalMetric {
            id: m.id,
            journal_id: m.journal_id,
            label: m.label,
            created_at: m.created_at.unwrap_or_else(crate::db::now),
            updated_at: m.updated_at.unwrap_or_else(crate::db::now),
        }
    }
}

impl From<posts::Model> for PostNeighbour {
    fn from(p: posts::Model) -> Self {
        PostNeighbour { id: p.id, title: value_or_null(p.title), written_at: p.written_at.0.date() }
    }
}

/// `PostShowViewHelper::getMood`: the mood tracking events of the caller's
/// contact in the vault rated on `day`; null when that contact is gone.
async fn mood<C: ConnectionTrait>(
    db: &C,
    contact_id: Uuid,
    day: NaiveDate,
) -> ApiResult<Option<Vec<MoodTrackingEvent>>> {
    if contacts::Entity::live().filter(contacts::Column::Id.eq(contact_id)).one(db).await?.is_none() {
        return Ok(None);
    }
    let events = mood_tracking_events::Entity::find()
        .filter(mood_tracking_events::Column::ContactId.eq(contact_id))
        .filter(mood_tracking_events::Column::RatedAt.gte(midnight(day)))
        .filter(mood_tracking_events::Column::RatedAt.lte(end_of_day(day)))
        .order_by_asc(mood_tracking_events::Column::Id)
        .all(db)
        .await?;
    let parameters: HashMap<Id, mood_tracking_parameters::Model> = if events.is_empty() {
        HashMap::new()
    } else {
        mood_tracking_parameters::Entity::find()
            .filter(mood_tracking_parameters::Column::Id.is_in(events.iter().map(|e| e.mood_tracking_parameter_id)))
            .all(db)
            .await?
            .into_iter()
            .map(|p| (p.id, p))
            .collect()
    };
    Ok(Some(
        events
            .into_iter()
            .filter_map(|e| {
                let p = parameters.get(&e.mood_tracking_parameter_id)?;
                Some(MoodTrackingEvent {
                    id: e.id,
                    contact_id: e.contact_id,
                    mood_tracking_parameter: MoodTrackingParameter {
                        id: p.id,
                        vault_id: p.vault_id,
                        label: p.label.clone(),
                        label_translation_key: p.label_translation_key.clone(),
                        hex_color: p.hex_color.clone(),
                        position: p.position.map(i64::from),
                        created_at: p.created_at.unwrap_or_else(crate::db::now),
                        updated_at: p.updated_at.unwrap_or_else(crate::db::now),
                    },
                    rated_at: e.rated_at.0.date(),
                    note: e.note,
                    number_of_hours_slept: e.number_of_hours_slept.map(i64::from),
                    created_at: e.created_at.unwrap_or_else(crate::db::now),
                    updated_at: e.updated_at.unwrap_or_else(crate::db::now),
                })
            })
            .collect(),
    ))
}

/// `PostShowViewHelper::data` and `PostEditViewHelper::data` of `post`,
/// for the caller.
async fn post_view(
    state: &AppState,
    access: &VaultAccess,
    journal: journals::Model,
    post: posts::Model,
) -> ApiResult<Post> {
    let db = &state.db;
    let slice_of_life = match post.slice_of_life_id {
        Some(slice_id) => match journal_slice(state, journal.id, slice_id).await? {
            Some(s) => Some(SliceOfLife::load(db, s).await?),
            None => None,
        },
        None => None,
    };

    let sections = post_sections::Entity::find()
        .filter(post_sections::Column::PostId.eq(post.id))
        .order_by_asc(post_sections::Column::Position)
        .order_by_asc(post_sections::Column::Id)
        .all(db)
        .await?;
    // `PostHelper::statistics`: about 200 words per minute.
    let word_count: i64 = sections.iter().filter_map(|s| s.content.as_deref()).map(word_count).sum();
    let time_to_read_in_minute = ((word_count as f64 / 200.0).round() as i64).max(1);

    let tag_ids: Vec<Id> = post_tag::Entity::find()
        .filter(post_tag::Column::PostId.eq(post.id))
        .all(db)
        .await?
        .into_iter()
        .map(|t| t.tag_id)
        .collect();
    let mut tags = if tag_ids.is_empty() {
        Vec::new()
    } else {
        tags::Entity::find().filter(tags::Column::Id.is_in(tag_ids)).all(db).await?
    };
    crate::text::sort_by_collator(&mut tags, |t| t.name.clone());

    let contact_ids: Vec<Uuid> = contact_post::Entity::find()
        .filter(contact_post::Column::PostId.eq(post.id))
        .all(db)
        .await?
        .into_iter()
        .map(|c| c.contact_id)
        .collect();
    let contacts = if contact_ids.is_empty() {
        Vec::new()
    } else {
        contacts::Entity::live()
            .filter(contacts::Column::Id.is_in(contact_ids))
            .order_by_asc(contacts::Column::Id)
            .all(db)
            .await?
    };

    let photos = files::Entity::find()
        .filter(post_files(vec![post.id]))
        .filter(files::Column::Type.eq(manage_storage::TYPE_PHOTO))
        .order_by_asc(files::Column::Id)
        .all(db)
        .await?;

    // `getMetrics`: every metric of the journal, with this post's values.
    let mut values: HashMap<Id, Vec<PostMetric>> = HashMap::new();
    let post_metrics = post_metrics::Entity::find()
        .filter(post_metrics::Column::PostId.eq(post.id))
        .order_by_asc(post_metrics::Column::Id)
        .all(db)
        .await?;
    for m in post_metrics {
        values.entry(m.journal_metric_id).or_default().push(m.into());
    }
    let metrics = journal_metrics::Entity::find()
        .filter(journal_metrics::Column::JournalId.eq(journal.id))
        .order_by_asc(journal_metrics::Column::Id)
        .all(db)
        .await?
        .into_iter()
        .map(|m| {
            let post_metrics = values.remove(&m.id).unwrap_or_default();
            PostMetricItem { total: post_metrics.iter().map(|v| v.value).sum(), journal_metric: m.into(), post_metrics }
        })
        .collect();

    // `whereDate('written_at', '<' / '>', $post->written_at)`.
    let day = post.written_at.0.date();
    let previous_post = posts::Entity::find()
        .filter(posts::Column::JournalId.eq(journal.id))
        .filter(posts::Column::WrittenAt.lt(midnight(day)))
        .order_by_desc(posts::Column::WrittenAt)
        .order_by_desc(posts::Column::Id)
        .one(db)
        .await?;
    let next_post = posts::Entity::find()
        .filter(posts::Column::JournalId.eq(journal.id))
        .filter(posts::Column::WrittenAt.gt(end_of_day(day)))
        .order_by_asc(posts::Column::WrittenAt)
        .order_by_asc(posts::Column::Id)
        .one(db)
        .await?;

    Ok(Post {
        id: post.id,
        journal: PostJournal { id: journal.id, name: journal.name },
        slice_of_life,
        title: value_or_null(post.title),
        published: post.published,
        written_at: day,
        view_count: i64::from(post.view_count),
        word_count,
        time_to_read_in_minute,
        sections: sections.into_iter().map(Into::into).collect(),
        tags: tags.into_iter().map(tag).collect(),
        contacts: ContactCard::load_many(db, contacts).await?,
        photos: photos.into_iter().map(Into::into).collect(),
        metrics,
        mood_tracking_events: mood(db, access.membership.contact_id, day).await?,
        previous_post: previous_post.map(Into::into),
        next_post: next_post.map(Into::into),
        created_at: post.created_at.unwrap_or_else(crate::db::now),
        updated_at: post.updated_at.unwrap_or_else(crate::db::now),
    })
}

/// `UploadFile` of a received photo stored under `key`.
async fn upload_photo<C: ConnectionTrait>(
    db: &C,
    id: &Identity,
    vault_id: Uuid,
    upload: &Upload,
    key: String,
) -> ApiResult<files::Model> {
    UploadFile {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        uuid: key,
        name: upload.name.clone(),
        mime_type: upload.mime_type.clone(),
        size: upload.size(),
        r#type: manage_storage::TYPE_PHOTO.into(),
    }
    .execute(db)
    .await
}

/// `UploadFile` then `AddPhotoToPost`, in one transaction.
async fn add_post_photo(
    state: &AppState,
    id: &Identity,
    vault_id: Uuid,
    journal_id: Id,
    post_id: Id,
    upload: &Upload,
    key: String,
) -> ApiResult<files::Model> {
    let tx = state.db.begin().await?;
    let file = upload_photo(&tx, id, vault_id, upload, key).await?;
    AddPhotoToPost {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id,
        post_id: Some(post_id),
        file_id: file.id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(file)
}

/// `UploadFile` then `SetSliceOfLifeCoverImage`, in one transaction.
async fn set_slice_cover(
    state: &AppState,
    id: &Identity,
    vault_id: Uuid,
    journal_id: Id,
    slice_id: Id,
    upload: &Upload,
    key: String,
) -> ApiResult<files::Model> {
    let tx = state.db.begin().await?;
    let file = upload_photo(&tx, id, vault_id, upload, key).await?;
    SetSliceOfLifeCoverImage {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id,
        slice_of_life_id: Some(slice_id),
        file_id: file.id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(file)
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/journals",
    operation_id = "listJournals",
    tag = "Journals",
    summary = "List the vault's journals, by name",
    description = "Not paginated. Sorted by `name` with the request locale's collation.",
    params(("vault_id" = uuid::Uuid, Path)),
    responses((status = 200, description = "The journals.", body = JournalList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R131"])), ("x-services" = json!([])))
)]
pub async fn list_journals(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
) -> ApiResult<Json<JournalList>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let rows = journals::Entity::find().filter(journals::Column::VaultId.eq(vault_id)).all(&state.db).await?;
    let mut data = Vec::with_capacity(rows.len());
    for j in rows {
        data.push(Journal::load(&state.db, j).await?);
    }
    crate::text::sort_by_collator(&mut data, |j| j.name.clone());
    Ok(Json(JournalList { data }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/journals",
    operation_id = "createJournal",
    tag = "Journals",
    summary = "Create a journal",
    params(("vault_id" = uuid::Uuid, Path)),
    request_body = JournalCreate,
    responses((status = 201, description = "The created journal.", body = Journal), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R133"])), ("x-services" = json!(["CreateJournal"])))
)]
pub async fn create_journal(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path(vault_id): Path<Uuid>,
    Json(body): Json<JournalCreate>,
) -> ApiResult<(StatusCode, Json<Journal>)> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let name = clean(body.name);
    let description = clean(body.description);
    let mut v = Validator::new();
    check_name(&mut v, "name", &name);
    v.max_len("description", description.as_deref(), 65535);
    v.finish()?;
    let tx = state.db.begin().await?;
    let journal = CreateJournal {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        name: name.unwrap_or_default(),
        description,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(Journal::load(&state.db, journal).await?)))
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/journals/{journal_id}",
    operation_id = "getJournal",
    tag = "Journals",
    summary = "Get a journal",
    description = "Feeds the journal edit page (R137) and the journal header of the \"choose a post template\" page (R140, templates from `listPostTemplates`), the photos, slices and metrics pages.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path)),
    responses((status = 200, description = "The journal.", body = Journal), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R137", "R140"])), ("x-services" = json!([])))
)]
pub async fn get_journal(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id)): Path<(Uuid, Id)>,
) -> ApiResult<Json<Journal>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let journal = find_journal(&state, vault_id, journal_id).await?;
    Ok(Json(Journal::load(&state.db, journal).await?))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/journals/{journal_id}",
    operation_id = "updateJournal",
    tag = "Journals",
    summary = "Edit a journal's name or description",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path)),
    request_body = JournalUpdate,
    responses((status = 200, description = "The updated journal.", body = Journal), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R138"])), ("x-services" = json!(["UpdateJournal"])))
)]
pub async fn update_journal(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id)): Path<(Uuid, Id)>,
    Json(body): Json<JournalUpdate>,
) -> ApiResult<Json<Journal>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let journal = find_journal(&state, vault_id, journal_id).await?;
    let mut v = Validator::new();
    let name = patched_name(&mut v, "name", body.name, &journal.name);
    let description = patched_text(&mut v, "description", body.description, &journal.description, 65535);
    v.finish()?;
    let tx = state.db.begin().await?;
    let journal = UpdateJournal {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        name,
        description,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(Journal::load(&state.db, journal).await?))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/journals/{journal_id}",
    operation_id = "deleteJournal",
    tag = "Journals",
    summary = "Delete a journal",
    description = "Its posts (with sections, tags, contacts and metrics), slices of life and journal metrics go with it by cascade. The `files` rows of the posts' photos and of slice covers are deleted too, with their bytes (Q7).",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R139"])), ("x-services" = json!(["DestroyJournal"])))
)]
pub async fn delete_journal(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id)): Path<(Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let journal = find_journal(&state, vault_id, journal_id).await?;
    // Q7: the photos of its posts and the covers of its slices go too.
    let post_ids: Vec<Id> = posts::Entity::find()
        .filter(posts::Column::JournalId.eq(journal.id))
        .all(&state.db)
        .await?
        .into_iter()
        .map(|p| p.id)
        .collect();
    let slices =
        slice_of_lives::Entity::find().filter(slice_of_lives::Column::JournalId.eq(journal.id)).all(&state.db).await?;
    let gone = files::Entity::find()
        .filter(Condition::any().add(post_files(post_ids)).add(slice_files(&slices)))
        .all(&state.db)
        .await?;
    let tx = state.db.begin().await?;
    DestroyJournal { account_id: id.user.account_id, vault_id, author_id: id.user.id, journal_id: journal.id }
        .execute(&tx)
        .await?;
    tx.commit().await?;
    purge(&state, &gone).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct GetJournalOverviewQuery {
    /// Defaults to the current year (UTC), as R134 does today.
    pub year: Option<i64>,
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/journals/{journal_id}/overview",
    operation_id = "getJournalOverview",
    tag = "Journals",
    summary = "Journal page aggregate for one year",
    description = "Everything the journal page shows (api-design.md §12): the journal, the posts of `year` grouped by month, the years that have posts, the tags used in the journal and its slices of life. The month heat-map colour is derived by the client from `months[].post_count`.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), GetJournalOverviewQuery),
    responses((status = 200, description = "The overview.", body = JournalOverview), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R134", "R136"])), ("x-services" = json!([])))
)]
pub async fn get_journal_overview(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id)): Path<(Uuid, Id)>,
    Query(query): Query<GetJournalOverviewQuery>,
) -> ApiResult<Json<JournalOverview>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let journal = find_journal(&state, vault_id, journal_id).await?;
    let year = query.year.unwrap_or_else(|| i64::from(Utc::now().year()));
    let mut v = Validator::new();
    v.between("year", Some(year), 1, 9999);
    v.finish()?;
    let db = &state.db;

    let all = posts::Entity::find()
        .filter(posts::Column::JournalId.eq(journal.id))
        .order_by_desc(posts::Column::WrittenAt)
        .order_by_desc(posts::Column::Id)
        .all(db)
        .await?;

    // `yearsOfContentInJournal`.
    let mut per_year: BTreeMap<i64, i64> = BTreeMap::new();
    for p in &all {
        *per_year.entry(i64::from(p.written_at.0.year())).or_default() += 1;
    }
    let years = per_year.into_iter().rev().map(|(year, post_count)| JournalOverviewYear { year, post_count }).collect();

    // `tags`: the tags of the journal's posts, each with its posts in the vault.
    let post_ids: Vec<Id> = all.iter().map(|p| p.id).collect();
    let mut tag_ids: Vec<Id> = Vec::new();
    if !post_ids.is_empty() {
        for link in post_tag::Entity::find().filter(post_tag::Column::PostId.is_in(post_ids)).all(db).await? {
            if !tag_ids.contains(&link.tag_id) {
                tag_ids.push(link.tag_id);
            }
        }
    }
    let mut tags = Vec::new();
    if !tag_ids.is_empty() {
        let mut counts: HashMap<Id, i64> = HashMap::new();
        for link in post_tag::Entity::find().filter(post_tag::Column::TagId.is_in(tag_ids.clone())).all(db).await? {
            *counts.entry(link.tag_id).or_default() += 1;
        }
        for t in tags::Entity::find().filter(tags::Column::Id.is_in(tag_ids)).all(db).await? {
            let post_count = counts.get(&t.id).copied().unwrap_or(0);
            let t = tag(t);
            tags.push(JournalOverviewTag {
                id: t.id,
                vault_id: t.vault_id,
                name: t.name,
                slug: t.slug,
                posts_count: None,
                created_at: t.created_at,
                updated_at: t.updated_at,
                post_count,
            });
        }
        crate::text::sort_by_collator(&mut tags, |t| t.name.clone());
    }

    // `postsInYear`: December first.
    let in_year: Vec<posts::Model> = all.into_iter().filter(|p| i64::from(p.written_at.0.year()) == year).collect();
    let mut per_month: HashMap<u32, Vec<PostSummary>> = HashMap::new();
    for p in PostSummary::load_many(db, in_year).await? {
        per_month.entry(p.written_at.month()).or_default().push(p);
    }
    let months = (1..=12u32)
        .rev()
        .map(|month| {
            let posts = per_month.remove(&month).unwrap_or_default();
            JournalOverviewMonth { month: i64::from(month), post_count: posts.len() as i64, posts }
        })
        .collect();

    let slices = slice_of_lives::Entity::find()
        .filter(slice_of_lives::Column::JournalId.eq(journal.id))
        .order_by_asc(slice_of_lives::Column::Id)
        .all(db)
        .await?;
    Ok(Json(JournalOverview {
        journal: Journal::load(db, journal).await?,
        year,
        months,
        years,
        tags,
        slices: SliceOfLife::load_many(db, slices).await?,
    }))
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/journals/{journal_id}/photos",
    operation_id = "listJournalPhotos",
    tag = "Journals",
    summary = "List every photo of the journal's posts",
    description = "Not paginated, as the page shows them all today. Ordered by the post's `written_at` descending, then by file id. The journal header comes from `getJournal`.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path)),
    responses((status = 200, description = "The photos.", body = JournalPhotoList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R135"])), ("x-services" = json!([])))
)]
pub async fn list_journal_photos(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id)): Path<(Uuid, Id)>,
) -> ApiResult<Json<JournalPhotoList>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let journal = find_journal(&state, vault_id, journal_id).await?;
    let posts = posts::Entity::find()
        .filter(posts::Column::JournalId.eq(journal.id))
        .order_by_desc(posts::Column::WrittenAt)
        .order_by_desc(posts::Column::Id)
        .all(&state.db)
        .await?;
    let mut per_post: HashMap<Id, Vec<files::Model>> = HashMap::new();
    let rows = files::Entity::find()
        .filter(post_files(posts.iter().map(|p| p.id).collect()))
        .order_by_asc(files::Column::Id)
        .all(&state.db)
        .await?;
    for f in rows {
        if let Some(post_id) = f.fileable_id {
            per_post.entry(post_id).or_default().push(f);
        }
    }
    // `JournalPhotoIndexViewHelper::data`: every file of the posts that have a photo.
    let mut data = Vec::new();
    for p in posts {
        let files = per_post.remove(&p.id).unwrap_or_default();
        if !files.iter().any(|f| f.r#type == manage_storage::TYPE_PHOTO) {
            continue;
        }
        data.extend(files.into_iter().map(|f| JournalPhoto {
            id: f.id,
            uuid: f.uuid,
            name: f.name,
            mime_type: f.mime_type,
            size: i64::from(f.size),
            r#type: f.r#type,
            created_at: f.created_at.unwrap_or_else(crate::db::now),
            post_id: p.id,
        }));
    }
    Ok(Json(JournalPhotoList { data }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/journals/{journal_id}/posts",
    operation_id = "createJournalPost",
    tag = "Journals",
    summary = "Create a post from a post template",
    description = "Replaces today's `GET posts/template/{template}`. Creates an unpublished draft with one empty section per template section (same `position`; `label` copied from the template section, translated in the request locale when it only has a translation key). The client then opens the edit page.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path)),
    request_body = PostCreate,
    responses((status = 201, description = "The created post.", body = Post), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R141"])), ("x-services" = json!(["CreatePost"])))
)]
pub async fn create_journal_post(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id)): Path<(Uuid, Id)>,
    Json(body): Json<PostCreate>,
) -> ApiResult<(StatusCode, Json<Post>)> {
    let access = access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let journal = find_journal(&state, vault_id, journal_id).await?;
    let post_template_id = body.post_template_id.map(Id);
    let title = clean(body.title);
    let mut v = Validator::new();
    if v.required("post_template_id", &post_template_id)
        && post_templates::Entity::find_by_id(post_template_id.unwrap_or(Id(0)))
            .filter(post_templates::Column::AccountId.eq(id.user.account_id))
            .one(&state.db)
            .await?
            .is_none()
    {
        v.fail("post_template_id", "exists", &[]);
    }
    v.max_len("title", title.as_deref(), 255);
    v.finish()?;
    // `PostController@store`: today, as a `Y-m-d` date.
    let written_at = body.written_at.unwrap_or_else(|| Utc::now().date_naive());
    let tx = state.db.begin().await?;
    let post = CreatePost {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        post_template_id: post_template_id.unwrap_or(Id(0)),
        title,
        published: body.published.unwrap_or(false),
        written_at: Some(written_at.format("%Y-%m-%d").to_string()),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(post_view(&state, &access, journal, post).await?)))
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/journals/{journal_id}/posts/{post_id}",
    operation_id = "getJournalPost",
    tag = "Journals",
    summary = "Get a post with everything its show and edit pages need",
    description = "Has no side effect; the show page also calls `recordJournalPostView`. The edit page additionally uses `listJournalSlices` and `listVaultTags`.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("post_id" = i64, Path)),
    responses((status = 200, description = "The post.", body = Post), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R142", "R143"])), ("x-services" = json!([])))
)]
pub async fn get_journal_post(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, post_id)): Path<(Uuid, Id, Id)>,
) -> ApiResult<Json<Post>> {
    let access = access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let (journal, post) = find_post(&state, vault_id, journal_id, post_id).await?;
    Ok(Json(post_view(&state, &access, journal, post).await?))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/journals/{journal_id}/posts/{post_id}",
    operation_id = "updateJournalPost",
    tag = "Journals",
    summary = "Edit a post's title, date or section contents",
    description = "The edit page autosaves through this call. Mentioned contacts are changed with `addJournalPostContact` / `removeJournalPostContact`, tags, slice and metrics with their own endpoints. The response carries the recomputed `word_count` and `time_to_read_in_minute`.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("post_id" = i64, Path)),
    request_body = PostUpdate,
    responses((status = 200, description = "The updated post.", body = Post), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R144"])), ("x-services" = json!(["UpdatePost"])))
)]
pub async fn update_journal_post(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, post_id)): Path<(Uuid, Id, Id)>,
    Json(body): Json<PostUpdate>,
) -> ApiResult<Json<Post>> {
    let access = access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (journal, post) = find_post(&state, vault_id, journal_id, post_id).await?;
    let mut v = Validator::new();
    let title = match body.title {
        Some(t) => clean(t),
        None => post.title.clone(),
    };
    v.max_len("title", title.as_deref(), 255);
    let mut sections = Vec::new();
    for (i, s) in body.sections.unwrap_or_default().into_iter().enumerate() {
        let id_field = format!("sections[{i}].id");
        let content_field = format!("sections[{i}].content");
        v.required(&id_field, &s.id);
        if v.required(&content_field, &s.content) {
            let content = s.content.and_then(clean);
            v.max_len(&content_field, content.as_deref(), 65535);
            sections.push(UpdatePostSection { id: s.id.unwrap_or(Id(0)), content: Some(content) });
        }
    }
    v.finish()?;
    // UpdatePost requires `sections` (PHP `required`) and skips entries
    // without `content`: a PATCH that changes no section sends one such.
    if sections.is_empty() {
        sections.push(UpdatePostSection { id: Id(0), content: None });
    }
    let written_at = body.written_at.unwrap_or_else(|| post.written_at.0.date());
    let tx = state.db.begin().await?;
    // F16: only UpdatePost; mentioned contacts change through their own operations.
    let post = UpdatePost {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        post_id: post.id,
        title,
        sections,
        written_at: Some(written_at.format("%Y-%m-%d").to_string()),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(post_view(&state, &access, journal, post).await?))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/journals/{journal_id}/posts/{post_id}",
    operation_id = "deleteJournalPost",
    tag = "Journals",
    summary = "Delete a post",
    description = "Also deletes the post's photo files (bytes included, api-design.md §10).",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("post_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R147"])), ("x-services" = json!(["DestroyPost"])))
)]
pub async fn delete_journal_post(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, post_id)): Path<(Uuid, Id, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (journal, post) = find_post(&state, vault_id, journal_id, post_id).await?;
    let gone = files::Entity::find().filter(post_files(vec![post.id])).all(&state.db).await?;
    let tx = state.db.begin().await?;
    DestroyPost {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        post_id: post.id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    purge(&state, &gone).await;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/journals/{journal_id}/posts/{post_id}/view",
    operation_id = "recordJournalPostView",
    tag = "Journals",
    summary = "Count one read of a post",
    description = "Increments `view_count`. Today R142 does this on every show-page load; the SPA calls it when it opens the show page (not the edit page).",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("post_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R142"])), ("x-services" = json!(["IncrementPostReadCounter"])))
)]
pub async fn record_journal_post_view(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, post_id)): Path<(Uuid, Id, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let (journal, post) = find_post(&state, vault_id, journal_id, post_id).await?;
    // F15: any member of the vault counts a read.
    IncrementPostReadCounter {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        post_id: post.id,
    }
    .execute(&state.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    put,
    path = "/vaults/{vault_id}/journals/{journal_id}/posts/{post_id}/contacts/{contact_id}",
    operation_id = "addJournalPostContact",
    tag = "Journals",
    summary = "Mention a contact in a post",
    description = "Idempotent. When the contact wasn't mentioned yet, writes an `added_to_post` feed item on the contact and sets its `last_updated_at` (X012, X013). The contact must be in the vault.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("post_id" = i64, Path), ("contact_id" = uuid::Uuid, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R144"])), ("x-services" = json!(["AddContactToPost"])))
)]
pub async fn add_journal_post_contact(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, post_id, contact_id)): Path<(Uuid, Id, Id, Uuid)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (journal, post) = find_post(&state, vault_id, journal_id, post_id).await?;
    let tx = state.db.begin().await?;
    AddContactToPost {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        post_id: post.id,
        contact_id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/journals/{journal_id}/posts/{post_id}/contacts/{contact_id}",
    operation_id = "removeJournalPostContact",
    tag = "Journals",
    summary = "Stop mentioning a contact in a post",
    description = "Writes a `removed_from_post` feed item on the contact and sets its `last_updated_at`. 404 when the contact isn't mentioned in the post.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("post_id" = i64, Path), ("contact_id" = uuid::Uuid, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R144"])), ("x-services" = json!(["RemoveContactFromPost"])))
)]
pub async fn remove_journal_post_contact(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, post_id, contact_id)): Path<(Uuid, Id, Id, Uuid)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (journal, post) = find_post(&state, vault_id, journal_id, post_id).await?;
    let tx = state.db.begin().await?;
    RemoveContactFromPost {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        post_id: post.id,
        contact_id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/journals/{journal_id}/posts/{post_id}/photos",
    operation_id = "uploadJournalPostPhoto",
    tag = "Journals",
    summary = "Upload a photo to a post",
    description = "Multipart upload (api-design.md §10). Stores a `files` row of type `photo` attached to the post. JPEG, PNG, GIF or WebP only.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("post_id" = i64, Path)),
    request_body(content_type = "multipart/form-data", content = FileUpload),
    responses((status = 201, description = "The stored photo.", body = File), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 413, description = "Upload above the per-file limit (`payload_too_large`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R145"])), ("x-services" = json!(["UploadFile", "AddPhotoToPost"])))
)]
pub async fn upload_journal_post_photo(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, post_id)): Path<(Uuid, Id, Id)>,
    multipart: Multipart,
) -> ApiResult<(StatusCode, Json<File>)> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (journal, post) = find_post(&state, vault_id, journal_id, post_id).await?;
    let upload = receive(&state, multipart, Accept::Images).await?;
    let key = state.storage.put(vault_id, &upload.bytes).await.map_err(ApiError::internal)?;
    let file = add_post_photo(&state, &id, vault_id, journal.id, post.id, &upload, key.clone()).await;
    if file.is_err() {
        state.storage.delete(vault_id, &key).await;
    }
    Ok((StatusCode::CREATED, Json(file?.into())))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/journals/{journal_id}/posts/{post_id}/photos/{file_id}",
    operation_id = "deleteJournalPostPhoto",
    tag = "Journals",
    summary = "Delete a post photo",
    description = "Deletes the file and its bytes. 404 unless the file is a photo of this post.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("post_id" = i64, Path), ("file_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R146"])), ("x-services" = json!(["DestroyFile"])))
)]
pub async fn delete_journal_post_photo(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, post_id, file_id)): Path<(Uuid, Id, Id, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (_, post) = find_post(&state, vault_id, journal_id, post_id).await?;
    // F17: only a photo of this post.
    let file = files::Entity::find_by_id(file_id)
        .filter(files::Column::VaultId.eq(vault_id))
        .filter(post_files(vec![post.id]))
        .filter(files::Column::Type.eq(manage_storage::TYPE_PHOTO))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let tx = state.db.begin().await?;
    DestroyFile { account_id: id.user.account_id, vault_id, author_id: id.user.id, file_id: file.id }
        .execute(&tx)
        .await?;
    tx.commit().await?;
    purge(&state, &[file]).await;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/journals/{journal_id}/posts/{post_id}/tags",
    operation_id = "createJournalPostTag",
    tag = "Journals",
    summary = "Create a vault tag and assign it to the post",
    description = "Always creates a new tag in the vault (as today; the page only offers this when no existing tag matches the search). Composite because a vault editor may create tags here, while the vault settings tag endpoint needs `vault:manage`.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("post_id" = i64, Path)),
    request_body = PostTagCreate,
    responses((status = 201, description = "The created tag, now assigned to the post.", body = Tag), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R148"])), ("x-services" = json!(["CreateTag", "AssignTag"])))
)]
pub async fn create_journal_post_tag(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, post_id)): Path<(Uuid, Id, Id)>,
    Json(body): Json<PostTagCreate>,
) -> ApiResult<(StatusCode, Json<Tag>)> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (journal, post) = find_post(&state, vault_id, journal_id, post_id).await?;
    let name = clean(body.name);
    let mut v = Validator::new();
    check_name(&mut v, "name", &name);
    v.finish()?;
    let (account_id, author_id) = (id.user.account_id, id.user.id);
    let tx = state.db.begin().await?;
    let created = CreateTag { account_id, author_id, vault_id, name: name.unwrap_or_default() }.execute(&tx).await?;
    let assigned =
        AssignTag { account_id, vault_id, author_id, journal_id: journal.id, post_id: post.id, tag_id: created.id }
            .execute(&tx)
            .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(tag(assigned))))
}

#[utoipa::path(
    put,
    path = "/vaults/{vault_id}/journals/{journal_id}/posts/{post_id}/tags/{tag_id}",
    operation_id = "assignJournalPostTag",
    tag = "Journals",
    summary = "Assign an existing vault tag to the post",
    description = "Idempotent. The tag must belong to the vault.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("post_id" = i64, Path), ("tag_id" = i64, Path)),
    responses((status = 200, description = "The assigned tag.", body = Tag), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R149"])), ("x-services" = json!(["AssignTag"])))
)]
pub async fn assign_journal_post_tag(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, post_id, tag_id)): Path<(Uuid, Id, Id, Id)>,
) -> ApiResult<Json<Tag>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (journal, post) = find_post(&state, vault_id, journal_id, post_id).await?;
    let tx = state.db.begin().await?;
    let assigned = AssignTag {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        post_id: post.id,
        tag_id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(tag(assigned)))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/journals/{journal_id}/posts/{post_id}/tags/{tag_id}",
    operation_id = "removeJournalPostTag",
    tag = "Journals",
    summary = "Remove a tag from the post",
    description = "The tag itself stays in the vault.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("post_id" = i64, Path), ("tag_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R150"])), ("x-services" = json!(["RemoveTag"])))
)]
pub async fn remove_journal_post_tag(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, post_id, tag_id)): Path<(Uuid, Id, Id, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (journal, post) = find_post(&state, vault_id, journal_id, post_id).await?;
    let tx = state.db.begin().await?;
    RemoveTag {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        post_id: post.id,
        tag_id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    put,
    path = "/vaults/{vault_id}/journals/{journal_id}/posts/{post_id}/slice",
    operation_id = "setJournalPostSlice",
    tag = "Journals",
    summary = "Put the post in a slice of life",
    description = "Replaces any previous slice. The slice must belong to the journal.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("post_id" = i64, Path)),
    request_body = PostSliceSet,
    responses((status = 200, description = "The slice of life the post is now in.", body = SliceOfLife), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R151"])), ("x-services" = json!(["AddPostToSliceOfLife"])))
)]
pub async fn set_journal_post_slice(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, post_id)): Path<(Uuid, Id, Id)>,
    Json(body): Json<PostSliceSet>,
) -> ApiResult<Json<SliceOfLife>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (journal, post) = find_post(&state, vault_id, journal_id, post_id).await?;
    let slice_id = body.slice_of_life_id.map(Id);
    let mut v = Validator::new();
    if v.required("slice_of_life_id", &slice_id)
        && journal_slice(&state, journal.id, slice_id.unwrap_or(Id(0))).await?.is_none()
    {
        v.fail("slice_of_life_id", "exists", &[]);
    }
    v.finish()?;
    let tx = state.db.begin().await?;
    let slice = AddPostToSliceOfLife {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        post_id: post.id,
        slice_of_life_id: slice_id.unwrap_or(Id(0)),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(SliceOfLife::load(&state.db, slice).await?))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/journals/{journal_id}/posts/{post_id}/slice",
    operation_id = "clearJournalPostSlice",
    tag = "Journals",
    summary = "Take the post out of its slice of life",
    description = "Sets `slice_of_life_id` to null; no-op when it already is.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("post_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R152"])), ("x-services" = json!(["RemovePostFromSliceOfLife"])))
)]
pub async fn clear_journal_post_slice(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, post_id)): Path<(Uuid, Id, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (journal, post) = find_post(&state, vault_id, journal_id, post_id).await?;
    let tx = state.db.begin().await?;
    RemovePostFromSliceOfLife {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        post_id: post.id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/journals/{journal_id}/posts/{post_id}/metrics",
    operation_id = "createJournalPostMetric",
    tag = "Journals",
    summary = "Record a value of a journal metric on the post",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("post_id" = i64, Path)),
    request_body = PostMetricCreate,
    responses((status = 201, description = "The created post metric.", body = PostMetric), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R153"])), ("x-services" = json!(["CreatePostMetric"])))
)]
pub async fn create_journal_post_metric(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, post_id)): Path<(Uuid, Id, Id)>,
    Json(body): Json<PostMetricCreate>,
) -> ApiResult<(StatusCode, Json<PostMetric>)> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (journal, post) = find_post(&state, vault_id, journal_id, post_id).await?;
    let journal_metric_id = body.journal_metric_id.map(Id);
    let label = clean(body.label);
    let mut v = Validator::new();
    if v.required("journal_metric_id", &journal_metric_id)
        && journal_metrics::Entity::find_by_id(journal_metric_id.unwrap_or(Id(0)))
            .filter(journal_metrics::Column::JournalId.eq(journal.id))
            .one(&state.db)
            .await?
            .is_none()
    {
        v.fail("journal_metric_id", "exists", &[]);
    }
    if v.required("value", &body.value) {
        v.between("value", body.value, i64::from(i32::MIN), i64::from(i32::MAX));
    }
    v.max_len("label", label.as_deref(), 255);
    v.finish()?;
    let tx = state.db.begin().await?;
    let metric = CreatePostMetric {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        post_id: post.id,
        journal_metric_id: journal_metric_id.unwrap_or(Id(0)),
        value: body.value.and_then(|n| i32::try_from(n).ok()).unwrap_or_default(),
        label,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(metric.into())))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/journals/{journal_id}/posts/{post_id}/metrics/{post_metric_id}",
    operation_id = "deleteJournalPostMetric",
    tag = "Journals",
    summary = "Delete a post metric value",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("post_id" = i64, Path), ("post_metric_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R154"])), ("x-services" = json!(["DestroyPostMetric"])))
)]
pub async fn delete_journal_post_metric(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, post_id, post_metric_id)): Path<(Uuid, Id, Id, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (journal, post) = find_post(&state, vault_id, journal_id, post_id).await?;
    let tx = state.db.begin().await?;
    DestroyPostMetric {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        post_id: post.id,
        post_metric_id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/journals/{journal_id}/slices",
    operation_id = "listJournalSlices",
    tag = "Journals",
    summary = "List the journal's slices of life, by name",
    description = "Not paginated. Sorted by `name` with the request locale's collation. Also the slice picker of the post edit page.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path)),
    responses((status = 200, description = "The slices of life.", body = SliceOfLifeList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R155"])), ("x-services" = json!([])))
)]
pub async fn list_journal_slices(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id)): Path<(Uuid, Id)>,
) -> ApiResult<Json<SliceOfLifeList>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let journal = find_journal(&state, vault_id, journal_id).await?;
    let rows =
        slice_of_lives::Entity::find().filter(slice_of_lives::Column::JournalId.eq(journal.id)).all(&state.db).await?;
    let mut data = SliceOfLife::load_many(&state.db, rows).await?;
    crate::text::sort_by_collator(&mut data, |s| s.name.clone());
    Ok(Json(SliceOfLifeList { data }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/journals/{journal_id}/slices",
    operation_id = "createJournalSlice",
    tag = "Journals",
    summary = "Create a slice of life",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path)),
    request_body = SliceOfLifeCreate,
    responses((status = 201, description = "The created slice of life.", body = SliceOfLife), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R156"])), ("x-services" = json!(["CreateSliceOfLife"])))
)]
pub async fn create_journal_slice(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id)): Path<(Uuid, Id)>,
    Json(body): Json<SliceOfLifeCreate>,
) -> ApiResult<(StatusCode, Json<SliceOfLife>)> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let journal = find_journal(&state, vault_id, journal_id).await?;
    let name = clean(body.name);
    let mut v = Validator::new();
    check_name(&mut v, "name", &name);
    v.finish()?;
    let tx = state.db.begin().await?;
    let slice = CreateSliceOfLife {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        name: name.unwrap_or_default(),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(SliceOfLife::load(&state.db, slice).await?)))
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/journals/{journal_id}/slices/{slice_id}",
    operation_id = "getJournalSlice",
    tag = "Journals",
    summary = "Get a slice of life with its posts and the contacts they mention",
    description = "Feeds the slice page (R157) and its edit form (R158).",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("slice_id" = i64, Path)),
    responses((status = 200, description = "The slice of life.", body = SliceOfLifeDetail), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R157", "R158"])), ("x-services" = json!([])))
)]
pub async fn get_journal_slice(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, slice_id)): Path<(Uuid, Id, Id)>,
) -> ApiResult<Json<SliceOfLifeDetail>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let (journal, slice) = find_slice(&state, vault_id, journal_id, slice_id).await?;
    let db = &state.db;
    let posts = posts::Entity::find()
        .filter(posts::Column::SliceOfLifeId.eq(slice.id))
        .order_by_desc(posts::Column::WrittenAt)
        .order_by_desc(posts::Column::Id)
        .all(db)
        .await?;

    // The contacts of the posts, each once, in the posts' order.
    let mut per_post: HashMap<Id, Vec<Uuid>> = HashMap::new();
    if !posts.is_empty() {
        let links = contact_post::Entity::find()
            .filter(contact_post::Column::PostId.is_in(posts.iter().map(|p| p.id)))
            .order_by_asc(contact_post::Column::ContactId)
            .all(db)
            .await?;
        for link in links {
            per_post.entry(link.post_id).or_default().push(link.contact_id);
        }
    }
    let mut contact_ids: Vec<Uuid> = Vec::new();
    for p in &posts {
        for c in per_post.remove(&p.id).unwrap_or_default() {
            if !contact_ids.contains(&c) {
                contact_ids.push(c);
            }
        }
    }
    let mut by_id: HashMap<Uuid, contacts::Model> = if contact_ids.is_empty() {
        HashMap::new()
    } else {
        contacts::Entity::live()
            .filter(contacts::Column::Id.is_in(contact_ids.clone()))
            .all(db)
            .await?
            .into_iter()
            .map(|c| (c.id, c))
            .collect()
    };
    let contacts: Vec<contacts::Model> = contact_ids.iter().filter_map(|c| by_id.remove(c)).collect();

    let s = SliceOfLife::load(db, slice).await?;
    Ok(Json(SliceOfLifeDetail {
        id: s.id,
        journal_id: s.journal_id,
        name: s.name,
        description: s.description,
        file_cover_image_id: s.file_cover_image_id,
        oldest_post_written_at: s.oldest_post_written_at,
        newest_post_written_at: s.newest_post_written_at,
        created_at: s.created_at,
        updated_at: s.updated_at,
        journal: SliceOfLifeDetailJournal { id: journal.id, name: journal.name },
        posts: PostSummary::load_many(db, posts).await?,
        contacts: ContactCard::load_many(db, contacts).await?,
    }))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/journals/{journal_id}/slices/{slice_id}",
    operation_id = "updateJournalSlice",
    tag = "Journals",
    summary = "Edit a slice of life's name or description",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("slice_id" = i64, Path)),
    request_body = SliceOfLifeUpdate,
    responses((status = 200, description = "The updated slice of life.", body = SliceOfLife), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R159"])), ("x-services" = json!(["UpdateSliceOfLife"])))
)]
pub async fn update_journal_slice(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, slice_id)): Path<(Uuid, Id, Id)>,
    Json(body): Json<SliceOfLifeUpdate>,
) -> ApiResult<Json<SliceOfLife>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (journal, slice) = find_slice(&state, vault_id, journal_id, slice_id).await?;
    let mut v = Validator::new();
    let name = patched_name(&mut v, "name", body.name, &slice.name);
    let description = patched_text(&mut v, "description", body.description, &slice.description, 255);
    v.finish()?;
    let tx = state.db.begin().await?;
    let slice = UpdateSliceOfLife {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        slice_of_life_id: slice.id,
        name,
        description,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(SliceOfLife::load(&state.db, slice).await?))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/journals/{journal_id}/slices/{slice_id}",
    operation_id = "deleteJournalSlice",
    tag = "Journals",
    summary = "Delete a slice of life",
    description = "Its posts stay in the journal with `slice_of_life_id` set to null. The cover image's `files` row is deleted, with its bytes (Q7).",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("slice_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R162"])), ("x-services" = json!(["DestroySliceOfLife"])))
)]
pub async fn delete_journal_slice(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, slice_id)): Path<(Uuid, Id, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (journal, slice) = find_slice(&state, vault_id, journal_id, slice_id).await?;
    // Q7: its cover files go too.
    let gone = files::Entity::find().filter(slice_files(std::slice::from_ref(&slice))).all(&state.db).await?;
    let tx = state.db.begin().await?;
    DestroySliceOfLife {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        slice_of_life_id: slice.id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    purge(&state, &gone).await;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    put,
    path = "/vaults/{vault_id}/journals/{journal_id}/slices/{slice_id}/cover",
    operation_id = "setJournalSliceCover",
    tag = "Journals",
    summary = "Upload a slice of life's cover image",
    description = "Multipart upload (api-design.md §10); JPEG, PNG, GIF or WebP. Stores a `files` row of type `photo` and sets `file_cover_image_id`. A previous cover's `files` row is deleted, with its bytes (Q7).",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("slice_id" = i64, Path)),
    request_body(content_type = "multipart/form-data", content = FileUpload),
    responses((status = 200, description = "The new cover `File`; the slice's `file_cover_image_id` is now its id.", body = File), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 413, description = "Upload above the per-file limit (`payload_too_large`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R160"])), ("x-services" = json!(["UploadFile", "SetSliceOfLifeCoverImage"])))
)]
pub async fn set_journal_slice_cover(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, slice_id)): Path<(Uuid, Id, Id)>,
    multipart: Multipart,
) -> ApiResult<Json<File>> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (journal, slice) = find_slice(&state, vault_id, journal_id, slice_id).await?;
    let upload = receive(&state, multipart, Accept::Images).await?;
    // Q7: SetSliceOfLifeCoverImage deletes the previous cover.
    let previous = match slice.file_cover_image_id {
        Some(f) => files::Entity::find_by_id(f).one(&state.db).await?,
        None => None,
    };
    let key = state.storage.put(vault_id, &upload.bytes).await.map_err(ApiError::internal)?;
    let file = set_slice_cover(&state, &id, vault_id, journal.id, slice.id, &upload, key.clone()).await;
    if file.is_err() {
        state.storage.delete(vault_id, &key).await;
    }
    let file = file?;
    purge(&state, &previous.into_iter().filter(|p| p.id != file.id).collect::<Vec<_>>()).await;
    Ok(Json(file.into()))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/journals/{journal_id}/slices/{slice_id}/cover",
    operation_id = "deleteJournalSliceCover",
    tag = "Journals",
    summary = "Remove a slice of life's cover image",
    description = "Deletes the cover file (and its bytes) and clears `file_cover_image_id`.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("slice_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R161"])), ("x-services" = json!(["RemoveSliceOfLifeCoverImage"])))
)]
pub async fn delete_journal_slice_cover(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, slice_id)): Path<(Uuid, Id, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let (journal, slice) = find_slice(&state, vault_id, journal_id, slice_id).await?;
    let cover = match slice.file_cover_image_id {
        Some(f) => files::Entity::find_by_id(f).one(&state.db).await?,
        None => None,
    };
    let tx = state.db.begin().await?;
    RemoveSliceOfLifeCoverImage {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        slice_of_life_id: Some(slice.id),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    purge(&state, cover.as_slice()).await;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/journals/{journal_id}/metrics",
    operation_id = "listJournalMetrics",
    tag = "Journals",
    summary = "List the journal's metrics, by label",
    description = "Not paginated. Sorted by `label` with the request locale's collation.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path)),
    responses((status = 200, description = "The journal metrics.", body = JournalMetricList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R163"])), ("x-services" = json!([])))
)]
pub async fn list_journal_metrics(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id)): Path<(Uuid, Id)>,
) -> ApiResult<Json<JournalMetricList>> {
    access::vault(&state, &id, vault_id, VaultPermission::View).await?;
    let journal = find_journal(&state, vault_id, journal_id).await?;
    let rows = journal_metrics::Entity::find()
        .filter(journal_metrics::Column::JournalId.eq(journal.id))
        .all(&state.db)
        .await?;
    let mut data: Vec<JournalMetric> = rows.into_iter().map(Into::into).collect();
    crate::text::sort_by_collator(&mut data, |m| m.label.clone());
    Ok(Json(JournalMetricList { data }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/journals/{journal_id}/metrics",
    operation_id = "createJournalMetric",
    tag = "Journals",
    summary = "Create a journal metric",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path)),
    request_body = JournalMetricCreate,
    responses((status = 201, description = "The created journal metric.", body = JournalMetric), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R164"])), ("x-services" = json!(["CreateJournalMetric"])))
)]
pub async fn create_journal_metric(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id)): Path<(Uuid, Id)>,
    Json(body): Json<JournalMetricCreate>,
) -> ApiResult<(StatusCode, Json<JournalMetric>)> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let journal = find_journal(&state, vault_id, journal_id).await?;
    let label = clean(body.label);
    let mut v = Validator::new();
    check_name(&mut v, "label", &label);
    v.finish()?;
    let tx = state.db.begin().await?;
    let metric = CreateJournalMetric {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        label: label.unwrap_or_default(),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(metric.into())))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/journals/{journal_id}/metrics/{journal_metric_id}",
    operation_id = "deleteJournalMetric",
    tag = "Journals",
    summary = "Delete a journal metric",
    description = "Its values on every post (`post_metrics`) are deleted by cascade.",
    params(("vault_id" = uuid::Uuid, Path), ("journal_id" = i64, Path), ("journal_metric_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R165"])), ("x-services" = json!(["DestroyJournalMetric"])))
)]
pub async fn delete_journal_metric(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, journal_id, journal_metric_id)): Path<(Uuid, Id, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, VaultPermission::Edit).await?;
    let journal = find_journal(&state, vault_id, journal_id).await?;
    let tx = state.db.begin().await?;
    DestroyJournalMetric {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        journal_id: journal.id,
        journal_metric_id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The operations of this module.
pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_journals, create_journal))
        .routes(routes!(get_journal, update_journal, delete_journal))
        .routes(routes!(get_journal_overview))
        .routes(routes!(list_journal_photos))
        .routes(routes!(create_journal_post))
        .routes(routes!(get_journal_post, update_journal_post, delete_journal_post))
        .routes(routes!(record_journal_post_view))
        .routes(routes!(add_journal_post_contact, remove_journal_post_contact))
        .routes(routes!(upload_journal_post_photo))
        .routes(routes!(delete_journal_post_photo))
        .routes(routes!(create_journal_post_tag))
        .routes(routes!(assign_journal_post_tag, remove_journal_post_tag))
        .routes(routes!(set_journal_post_slice, clear_journal_post_slice))
        .routes(routes!(create_journal_post_metric))
        .routes(routes!(delete_journal_post_metric))
        .routes(routes!(list_journal_slices, create_journal_slice))
        .routes(routes!(get_journal_slice, update_journal_slice, delete_journal_slice))
        .routes(routes!(set_journal_slice_cover, delete_journal_slice_cover))
        .routes(routes!(list_journal_metrics, create_journal_metric))
        .routes(routes!(delete_journal_metric))
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts_words_like_php() {
        assert_eq!(super::word_count("Hello fri3nd, you're looking good today!"), 7);
        assert_eq!(super::word_count("-well-known- words-"), 2);
        assert_eq!(super::word_count("'tis 'quoted'"), 2);
        assert_eq!(super::word_count("café naïve"), 3, "non-ASCII letters split words in the C locale");
        assert_eq!(super::word_count(" 42 "), 0);
        assert_eq!(super::word_count("a - b"), 3, "a lone inner hyphen is a word");
        assert_eq!(super::word_count(""), 0);
    }

    #[test]
    fn limits_like_laravel() {
        assert_eq!(super::limit("short", 200), "short");
        assert_eq!(super::limit("abcdef", 3), "abc...");
        assert_eq!(super::limit("ab  cdef", 4), "ab...");
        assert_eq!(super::limit("ééé", 2), "éé...");
    }
}

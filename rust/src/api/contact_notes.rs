//! `/api/v1` operations: contact notes.

use std::collections::{HashMap, HashSet};

use super::base::Emotion;
use super::contact_page::ModuleContext;
use super::paging::{PageQuery, PaginationMeta, paginate};
use super::schemas::UserSummary;
use crate::db::id::Id;
use crate::db::timestamp::Timestamp;
use crate::db::uuid::Uuid;
use crate::domains::base::contact_in_vault;
use crate::domains::contact::manage_notes::{CreateNote, DestroyNote, UpdateNote};
use crate::entities::{contacts, emotions, notes, user_vault, users};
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
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, TransactionTrait};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

#[derive(Serialize, ToSchema)]
pub struct Note {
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
}

impl Note {
    /// `ModuleNotesViewHelper::dto` of many notes of `vault_id`, in their
    /// order: the emotion and the author, with the author's own contact in
    /// the vault (`UserHelper::getInformationAboutContact`).
    pub async fn load_many<C: ConnectionTrait>(
        db: &C,
        vault_id: Uuid,
        rows: Vec<notes::Model>,
    ) -> ApiResult<Vec<Note>> {
        let emotion_ids: HashSet<Id> = rows.iter().filter_map(|n| n.emotion_id).collect();
        let mut emotions: HashMap<Id, emotions::Model> = HashMap::new();
        if !emotion_ids.is_empty() {
            for e in emotions::Entity::find()
                .filter(emotions::Column::Id.is_in(emotion_ids.into_iter().collect::<Vec<_>>()))
                .all(db)
                .await?
            {
                emotions.insert(e.id, e);
            }
        }
        let authors = Authors::load(db, vault_id, rows.iter().filter_map(|n| n.author_id)).await?;
        Ok(rows
            .into_iter()
            .map(|n| Note {
                emotion: n.emotion_id.and_then(|e| emotions.get(&e).cloned()).map(Into::into),
                author: authors.summary(n.author_id),
                id: n.id,
                contact_id: n.contact_id,
                title: n.title,
                body: n.body,
                created_at: n.created_at.unwrap_or_else(crate::db::now),
                updated_at: n.updated_at.unwrap_or_else(crate::db::now),
            })
            .collect())
    }

    async fn load<C: ConnectionTrait>(db: &C, vault_id: Uuid, note: notes::Model) -> ApiResult<Note> {
        Ok(Self::load_many(db, vault_id, vec![note]).await?.pop().expect("one note"))
    }
}

/// Users as other users of a vault see them (`UserSummary`), with their
/// own contact in the vault.
pub(super) struct Authors(HashMap<Uuid, (users::Model, Option<contacts::Model>)>);

impl Authors {
    pub(super) async fn load<C: ConnectionTrait>(
        db: &C,
        vault_id: Uuid,
        ids: impl IntoIterator<Item = Uuid>,
    ) -> ApiResult<Authors> {
        let ids: Vec<Uuid> = ids.into_iter().collect::<HashSet<_>>().into_iter().collect();
        let mut out = HashMap::new();
        if ids.is_empty() {
            return Ok(Authors(out));
        }
        let users = users::Entity::find().filter(users::Column::Id.is_in(ids.clone())).all(db).await?;
        let memberships = user_vault::Entity::find()
            .filter(user_vault::Column::VaultId.eq(vault_id))
            .filter(user_vault::Column::UserId.is_in(ids))
            .all(db)
            .await?;
        let contact_ids: Vec<Uuid> = memberships.iter().map(|m| m.contact_id).collect();
        let mut contacts: HashMap<Uuid, contacts::Model> = HashMap::new();
        if !contact_ids.is_empty() {
            for c in contacts::Entity::live().filter(contacts::Column::Id.is_in(contact_ids)).all(db).await? {
                contacts.insert(c.id, c);
            }
        }
        for u in users {
            let contact =
                memberships.iter().find(|m| m.user_id == u.id).and_then(|m| contacts.get(&m.contact_id)).cloned();
            out.insert(u.id, (u, contact));
        }
        Ok(Authors(out))
    }

    pub(super) fn summary(&self, id: Option<Uuid>) -> Option<UserSummary> {
        let (u, c) = self.0.get(&id?)?;
        Some(UserSummary::new(u, c.clone()))
    }
}

#[derive(Serialize, ToSchema)]
pub struct NoteList {
    pub data: Vec<Note>,
    pub meta: PaginationMeta,
}

#[derive(Deserialize, ToSchema)]
pub struct NoteCreate {
    pub title: Option<String>,
    pub body: Option<String>,
    /// Must be one of the account's emotions.
    pub emotion_id: Option<i64>,
}

#[derive(Deserialize, ToSchema)]
pub struct NoteUpdate {
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<String>)]
    pub title: Option<Option<String>>,
    pub body: Option<String>,
    #[serde(default, with = "::serde_with::rust::double_option")]
    #[schema(value_type = Option<i64>)]
    pub emotion_id: Option<Option<i64>>,
}

/// Notes block of the contact page (`ModuleNotesViewHelper`). The emotions
/// of the note form come from `listEmotions`.
#[derive(Serialize, ToSchema)]
pub struct NotesModule {
    /// The 3 newest notes, as `listContactNotes?per_page=3`.
    pub notes: Vec<Note>,
    /// Computed number of notes of the contact.
    pub total: i64,
}

/// `ModuleNotesViewHelper::data`: the 3 newest notes and how many there are.
pub async fn notes_module(state: &AppState, ctx: &ModuleContext) -> ApiResult<NotesModule> {
    let rows = newest_first(ctx.contact.id).paginate(&state.db, 3).fetch_page(0).await?;
    let total = notes::Entity::find().filter(notes::Column::ContactId.eq(ctx.contact.id)).count(&state.db).await?;
    Ok(NotesModule {
        notes: Note::load_many(&state.db, ctx.vault.id, rows).await?,
        total: i64::try_from(total).unwrap_or(i64::MAX),
    })
}

/// `$contact->notes()->orderBy('created_at', 'desc')`.
fn newest_first(contact_id: Uuid) -> sea_orm::Select<notes::Entity> {
    notes::Entity::find()
        .filter(notes::Column::ContactId.eq(contact_id))
        .order_by_desc(notes::Column::CreatedAt)
        .order_by_desc(notes::Column::Id)
}

/// `page`/`per_page` of a list query as [`PageQuery`].
pub(super) fn page_query(page: Option<i64>, per_page: Option<i64>) -> PageQuery {
    let positive = |v: i64| u64::try_from(v.max(1)).unwrap_or(1);
    PageQuery { page: page.map(positive), per_page: per_page.map(positive) }
}

async fn note_of(state: &AppState, contact_id: Uuid, note_id: Id) -> ApiResult<notes::Model> {
    notes::Entity::find_by_id(note_id)
        .filter(notes::Column::ContactId.eq(contact_id))
        .one(&state.db)
        .await?
        .ok_or_else(ApiError::not_found)
}

/// The note fields' rules: `title` nullable|max:255, `body`
/// required|max:65535, `emotion_id` one of the account's emotions.
async fn validate(
    state: &AppState,
    account_id: Uuid,
    title: Option<&str>,
    body: Option<&str>,
    emotion_id: Option<Id>,
) -> ApiResult<()> {
    let mut v = Validator::new();
    v.max_len("title", title, 255);
    if v.required("body", &body) {
        v.max_len("body", body, 65535);
    }
    if let Some(e) = emotion_id
        && emotions::Entity::find_by_id(e)
            .filter(emotions::Column::AccountId.eq(account_id))
            .one(&state.db)
            .await?
            .is_none()
    {
        v.fail("emotion_id", "exists", &[]);
    }
    v.finish()
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListContactNotesQuery {
    pub page: Option<i64>,
    pub per_page: Option<i64>,
}

#[utoipa::path(
    get,
    path = "/vaults/{vault_id}/contacts/{contact_id}/notes",
    operation_id = "listContactNotes",
    tag = "Contact modules",
    summary = "List a contact's notes, newest first",
    description = "Feeds the notes page (R065, 10 per page) and the notes module of the contact page, which shows the first 3 (`per_page=3`).",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ListContactNotesQuery),
    responses((status = 200, description = "Notes, ordered by `created_at` descending.", body = NoteList), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:view")), ("x-inventory" = json!(["R065"])), ("x-services" = json!([])))
)]
pub async fn list_contact_notes(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Query(query): Query<ListContactNotesQuery>,
) -> ApiResult<Json<NoteList>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::View).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    let (rows, meta) =
        paginate(&state.db, newest_first(contact.id), &page_query(query.page, query.per_page), 10).await?;
    Ok(Json(NoteList { data: Note::load_many(&state.db, vault_id, rows).await?, meta }))
}

#[utoipa::path(
    post,
    path = "/vaults/{vault_id}/contacts/{contact_id}/notes",
    operation_id = "createContactNote",
    tag = "Contact modules",
    summary = "Add a note to a contact",
    description = "Also sets the contact's `last_updated_at` and writes a `note_created` feed item (X012, X013).",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path)),
    request_body = NoteCreate,
    responses((status = 201, description = "The created note.", body = Note), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R066"])), ("x-services" = json!(["CreateNote"])))
)]
pub async fn create_contact_note(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<NoteCreate>,
) -> ApiResult<(StatusCode, Json<Note>)> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    let title = clean(body.title);
    let text = clean(body.body);
    let emotion_id = body.emotion_id.map(Id);
    validate(&state, id.user.account_id, title.as_deref(), text.as_deref(), emotion_id).await?;
    let tx = state.db.begin().await?;
    let note = CreateNote {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        emotion_id,
        title,
        body: text.unwrap_or_default(),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(Note::load(&state.db, vault_id, note).await?)))
}

#[utoipa::path(
    patch,
    path = "/vaults/{vault_id}/contacts/{contact_id}/notes/{note_id}",
    operation_id = "updateContactNote",
    tag = "Contact modules",
    summary = "Edit a note",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("note_id" = i64, Path)),
    request_body = NoteUpdate,
    responses((status = 200, description = "The updated note.", body = Note), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`)."), (status = 422, description = "`validation_failed` (with `errors`), `storage_limit_exceeded` or `vault_user_limit_reached`.")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R067"])), ("x-services" = json!(["UpdateNote"])))
)]
pub async fn update_contact_note(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, note_id)): Path<(Uuid, Uuid, Id)>,
    Json(body): Json<NoteUpdate>,
) -> ApiResult<Json<Note>> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    let note = note_of(&state, contact.id, note_id).await?;
    let title = match body.title {
        Some(t) => clean(t),
        None => note.title.clone(),
    };
    let text = match body.body {
        Some(b) => clean(Some(b)),
        None => Some(note.body.clone()),
    };
    let emotion_id = match body.emotion_id {
        Some(e) => e.map(Id),
        None => note.emotion_id,
    };
    validate(&state, id.user.account_id, title.as_deref(), text.as_deref(), emotion_id).await?;
    let tx = state.db.begin().await?;
    let note = UpdateNote {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        note_id: note.id,
        emotion_id,
        title,
        body: text.unwrap_or_default(),
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(Json(Note::load(&state.db, vault_id, note).await?))
}

#[utoipa::path(
    delete,
    path = "/vaults/{vault_id}/contacts/{contact_id}/notes/{note_id}",
    operation_id = "deleteContactNote",
    tag = "Contact modules",
    summary = "Delete a note",
    params(("vault_id" = uuid::Uuid, Path), ("contact_id" = uuid::Uuid, Path), ("note_id" = i64, Path)),
    responses((status = 204, description = "Done; no body."), (status = 401, description = "No valid session or token (`unauthenticated`)."), (status = 403, description = "`forbidden`, `csrf_token_mismatch`, `email_not_verified`, `token_ability_missing`, `password_confirmation_required` or `signup_disabled`."), (status = 404, description = "Doesn't exist or isn't visible to the user (`not_found`).")),
    extensions(("x-permission" = json!("vault:edit")), ("x-inventory" = json!(["R068"])), ("x-services" = json!(["DestroyNote"])))
)]
pub async fn delete_contact_note(
    State(state): State<AppState>,
    Auth(id): Auth,
    Path((vault_id, contact_id, note_id)): Path<(Uuid, Uuid, Id)>,
) -> ApiResult<StatusCode> {
    access::vault(&state, &id, vault_id, crate::domains::base::VaultPermission::Edit).await?;
    let contact = contact_in_vault(&state.db, vault_id, contact_id).await?;
    let note = note_of(&state, contact.id, note_id).await?;
    let tx = state.db.begin().await?;
    DestroyNote {
        account_id: id.user.account_id,
        vault_id,
        author_id: id.user.id,
        contact_id: contact.id,
        note_id: note.id,
    }
    .execute(&tx)
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The operations of this module.
pub fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_contact_notes, create_contact_note))
        .routes(routes!(update_contact_note, delete_contact_note))
}

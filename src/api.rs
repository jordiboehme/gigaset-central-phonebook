//! The API for the web interface.

use std::sync::Arc;

use axum::Json;
use axum::extract::rejection::BytesRejection;
use axum::extract::{FromRequest, Multipart, Path, Query, Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};

use crate::contact::{Contact, FIELDS, PHONE_FIELDS, field, parse_contact, parse_updates};
use crate::error::{Error, Result};
use crate::files::parse_json;
use crate::http::{MAX_UPLOAD, blocking};
use crate::store::{Change, Store, now_ms};
use crate::{duplicates, gigaset, settings, vcard};

type AppState = State<Arc<Store>>;
type Answer<T = Value> = Result<Json<T>>;

/// The JSON body of a request, or `null` if there is none.
pub struct Body(Value);

impl<S: Send + Sync> FromRequest<S> for Body {
    type Rejection = Error;

    async fn from_request(request: Request, state: &S) -> Result<Self> {
        let headers = request.headers();
        let kind = headers.get(header::CONTENT_TYPE);
        let kind = kind.and_then(|kind| kind.to_str().ok()).unwrap_or_default();
        let kind = kind.split(';').next().unwrap_or_default().trim();
        let is_json = kind.eq_ignore_ascii_case("application/json");
        let has_length = headers.contains_key(header::CONTENT_LENGTH);

        let body = axum::body::Bytes::from_request(request, state).await;
        let body = body.map_err(|e: BytesRejection| Error::User(e.status(), e.body_text()))?;
        if !is_json || (body.is_empty() && !has_length) {
            return Ok(Self(Value::Null));
        }
        if body.is_empty() {
            return Ok(Self(json!({})));
        }
        match parse_json(&body) {
            Ok(value) => Ok(Self(value)),
            Err(e) => Err(Error::bad_request(format!("Invalid JSON: {e}"))),
        }
    }
}

pub struct Upload {
    name: String,
    content: Vec<u8>,
}

/// The field `file` of an uploaded form.
impl<S: Send + Sync> FromRequest<S> for Upload {
    type Rejection = Error;

    async fn from_request(request: Request, state: &S) -> Result<Self> {
        let missing = || Error::bad_request("No file uploaded");
        let rejected = |status: StatusCode, reason: &str| {
            let reason = if status == StatusCode::PAYLOAD_TOO_LARGE {
                "File too large"
            } else {
                reason
            };
            Error::User(status, format!("Upload rejected: {reason}"))
        };
        let mut form = Multipart::from_request(request, state)
            .await
            .map_err(|_| missing())?;
        let mut upload = None;
        loop {
            let part = form.next_field().await;
            let Some(part) = part.map_err(|e| rejected(e.status(), &e.body_text()))? else {
                break;
            };
            let Some(name) = part.file_name().map(str::to_owned) else {
                continue;
            };
            if part.name() != Some("file") {
                return Err(rejected(StatusCode::BAD_REQUEST, "Unexpected file field"));
            }
            if upload.is_some() {
                return Err(rejected(StatusCode::BAD_REQUEST, "Too many files"));
            }
            let content = part.bytes().await;
            let content = content.map_err(|e| rejected(e.status(), &e.body_text()))?;
            if content.len() > MAX_UPLOAD {
                return Err(rejected(StatusCode::PAYLOAD_TOO_LARGE, ""));
            }
            let content = content.to_vec();
            upload = Some(Self { name, content });
        }
        upload.ok_or_else(missing)
    }
}

impl Upload {
    fn vcard(&self) -> Result<Vec<Contact>> {
        let contacts = vcard::parse(&String::from_utf8_lossy(&self.content));
        if contacts.is_empty() {
            return Err(Error::bad_request("No valid contacts found in file"));
        }
        Ok(contacts)
    }

    /// An exported phonebook. One broken entry refuses the whole file.
    fn json(&self) -> Result<Vec<Contact>> {
        let data =
            parse_json(&self.content).map_err(|_| Error::bad_request("Invalid JSON file"))?;
        let entries = data.get("entries").and_then(Value::as_array);
        entries
            .ok_or_else(|| Error::bad_request("Invalid phonebook format: missing entries array"))?
            .iter()
            .map(parse_contact)
            .collect()
    }
}

fn formatted(store: &Store, contacts: Vec<Contact>) -> Vec<Contact> {
    let format = store.settings().phone_format();
    contacts
        .into_iter()
        .map(|contact| format.format(contact))
        .collect()
}

pub async fn list(
    State(store): AppState,
    Query(query): Query<Vec<(String, String)>>,
) -> Answer<Vec<Contact>> {
    let mut contacts = blocking(move || store.contacts()).await?;
    let search = query.into_iter().find(|(name, _)| name == "search");
    if let Some((_, search)) = search.filter(|(_, search)| !search.is_empty()) {
        let lower = search.to_lowercase();
        contacts.retain(|contact| {
            FIELDS.iter().any(|name| match *name {
                "surname" | "name" => field(contact, name).to_lowercase().contains(&lower),
                phone => field(contact, phone).contains(&search),
            })
        });
    }
    Ok(Json(contacts))
}

pub async fn create(State(store): AppState, Body(body): Body) -> Result<Response> {
    let contact = parse_contact(&body)?;
    let entry = blocking(move || {
        let contact = store.settings().phone_format().format(contact);
        store.create(&contact)
    });
    Ok((StatusCode::CREATED, Json(entry.await?)).into_response())
}

pub async fn update(State(store): AppState, Path(id): Path<String>, Body(body): Body) -> Answer {
    let updates = parse_updates(&body)?;
    let entry = blocking(move || {
        let updates = store.settings().phone_format().format(updates);
        store.update(&id, updates)
    });
    entry
        .await?
        .map(Json)
        .ok_or_else(|| Error::not_found("Entry not found"))
}

pub async fn delete_one(State(store): AppState, Path(id): Path<String>) -> Result<StatusCode> {
    match blocking(move || store.delete(&[id.into()])).await? {
        0 => Err(Error::not_found("Entry not found")),
        _ => Ok(StatusCode::NO_CONTENT),
    }
}

pub async fn delete_many(State(store): AppState, Body(mut body): Body) -> Answer {
    let Some(Value::Array(ids)) = body.get_mut("ids").map(Value::take) else {
        return Err(Error::bad_request("ids must be an array"));
    };
    let deleted = blocking(move || store.delete(&ids)).await?;
    Ok(Json(json!({ "deleted": deleted })))
}

pub async fn import_vcard(State(store): AppState, upload: Upload) -> Answer {
    let imported = blocking(move || {
        let contacts = formatted(&store, upload.vcard()?);
        store.apply(&contacts, &[])
    });
    Ok(Json(json!({ "imported": imported.await? })))
}

pub async fn import_json(
    State(store): AppState,
    Query(query): Query<Vec<(String, String)>>,
    upload: Upload,
) -> Answer {
    let mode = query.iter().find(|(name, _)| name == "mode");
    let replace = mode.is_some_and(|(_, mode)| mode == "replace");
    let imported = blocking(move || {
        let contacts = formatted(&store, upload.json()?);
        if replace {
            store.replace_all(&contacts)?;
            return Ok(contacts.len());
        }
        store.apply(&contacts, &[])
    });
    Ok(Json(
        json!({ "imported": imported.await?, "replaced": replace }),
    ))
}

pub async fn export(State(store): AppState) -> Result<Response> {
    let phonebook = blocking(move || store.phonebook()).await?;
    let name = [(
        header::CONTENT_DISPOSITION,
        "attachment; filename=\"phonebook.json\"",
    )];
    Ok((name, Json(phonebook)).into_response())
}

pub async fn import_preview(State(store): AppState, upload: Upload) -> Answer {
    let preview = blocking(move || {
        let contacts = if upload.name.to_lowercase().ends_with(".json") {
            upload.json()?
        } else {
            upload.vcard()?
        };
        let contacts = formatted(&store, contacts);
        Ok(duplicates::preview(contacts, &store.contacts()?))
    });
    preview.await.map(Json)
}

/// What an import changes in an existing contact.
fn merge(stored: &Contact, imported: &Contact, strategy: &str) -> Contact {
    match strategy {
        "replace" => imported.clone(),
        // Fill empty phone fields, never overwrite
        "merge" => {
            let mut updates = Contact::new();
            for name in PHONE_FIELDS {
                let phone = field(imported, name);
                if field(stored, name).is_empty() && !phone.is_empty() {
                    updates.insert(name.into(), phone.into());
                }
            }
            updates
        }
        // Ignore the imported contact
        _ => Contact::new(),
    }
}

fn is_true(value: &Value) -> bool {
    !matches!(value, Value::Null | Value::Bool(false)) && *value != "" && *value != 0
}

pub async fn import_confirm(State(store): AppState, Body(body): Body) -> Answer {
    let list = |name: &str| match body.get(name) {
        Some(Value::Array(list)) => Ok(list.as_slice()),
        Some(value) if name == "newEntries" || is_true(value) => {
            Err(Error::bad_request(format!("{name} must be an array")))
        }
        None if name == "newEntries" => Err(Error::bad_request("newEntries must be an array")),
        _ => Ok(&[][..]),
    };
    let new = list("newEntries")?;
    let duplicates = list("duplicates")?;

    // Check everything first, then save once
    let new: Vec<_> = new.iter().map(parse_contact).collect::<Result<_>>()?;
    let per_duplicate = body.get("perDuplicate").is_some_and(is_true);
    let mut changes = Vec::new();
    for duplicate in duplicates {
        let existing = duplicate.get("existing").and_then(Value::as_object);
        let existing = existing
            .ok_or_else(|| Error::bad_request("Each duplicate needs an existing contact"))?;
        let imported = parse_contact(&duplicate["imported"])?;
        let strategy = if per_duplicate { duplicate } else { &body };
        let strategy = strategy["strategy"].as_str().unwrap_or("ignore").to_owned();
        if let Some(id) = existing.get("id").cloned() {
            changes.push((id, imported, strategy));
        }
    }
    let imported = blocking(move || {
        let changes: Vec<_> = changes
            .iter()
            .map(|(id, imported, strategy)| Change {
                id: id.clone(),
                change: Box::new(|stored| merge(stored, imported, strategy)),
            })
            .collect();
        store.apply(&new, &changes)
    });
    Ok(Json(json!({ "imported": imported.await? })))
}

pub async fn conversion_status(State(store): AppState) -> Answer {
    let status = blocking(move || {
        let settings = store.settings();
        let format = settings.phone_format();
        let contacts = store.contacts()?;
        let unconverted = contacts
            .iter()
            .filter(|contact| !format.changes(contact).is_empty());
        Ok(json!({
            "unconvertedCount": unconverted.count(),
            "totalCount": contacts.len(),
            "isConfigured": settings.is_configured(),
        }))
    });
    status.await.map(Json)
}

pub async fn convert_all(State(store): AppState) -> Answer {
    let result = blocking(move || {
        let format = store.settings().phone_format();
        let contacts = store.contacts()?;
        let changes: Vec<_> = contacts
            .iter()
            .filter(|contact| !format.changes(contact).is_empty())
            .filter_map(|contact| contact.get("id").cloned())
            .map(|id| Change {
                id,
                change: Box::new(|stored| format.changes(stored)),
            })
            .collect();
        let converted = store.apply(&[], &changes)?;
        Ok(json!({ "convertedCount": converted, "totalCount": contacts.len() }))
    });
    result.await.map(Json)
}

pub async fn find_duplicates(State(store): AppState) -> Answer {
    let contacts = blocking(move || store.contacts()).await?;
    Ok(Json(duplicates::find(&contacts)))
}

pub async fn settings(State(store): AppState) -> Json<Map<String, Value>> {
    Json(blocking(move || store.settings()).await.public())
}

pub async fn update_settings(
    State(store): AppState,
    Body(body): Body,
) -> Answer<Map<String, Value>> {
    let updates = settings::check(&body)?.clone();
    let settings = blocking(move || store.update_settings(&updates)).await?;
    Ok(Json(settings.public()))
}

fn device_answer(status: StatusCode, success: bool, message: &str) -> Response {
    (
        status,
        Json(json!({ "success": success, "message": message })),
    )
        .into_response()
}

pub async fn gigaset_test(Body(body): Body) -> Response {
    let get = |name: &str| {
        let text = body.get(name).and_then(Value::as_str);
        text.filter(|text| !text.is_empty()).map(str::to_owned)
    };
    let (Some(url), Some(user), Some(password)) =
        (get("deviceUrl"), get("username"), get("password"))
    else {
        let message = "Device URL, username, and password are required";
        return device_answer(StatusCode::BAD_REQUEST, false, message);
    };
    match blocking(move || gigaset::test(&url, &user, &password)).await {
        Ok(()) => device_answer(StatusCode::OK, true, "Connection successful"),
        Err(message) => device_answer(StatusCode::OK, false, &message),
    }
}

pub async fn gigaset_refresh(State(store): AppState) -> Response {
    let refresh = move || {
        let settings = store.settings();
        let get = |name| Some(settings.gigaset(name)).filter(|text| !text.is_empty());
        let (Some(url), Some(user), Some(_)) = (get("deviceUrl"), get("username"), get("password"))
        else {
            let message = "Gigaset device not configured. Please configure in Settings.";
            return (StatusCode::BAD_REQUEST, Err(message.to_owned()));
        };
        let Some(password) = store.gigaset_password(&settings) else {
            let message = "Failed to decrypt stored password. Please re-enter credentials.";
            return (StatusCode::BAD_REQUEST, Err(message.to_owned()));
        };
        let started = now_ms();
        let result = gigaset::refresh(url, user, &password);
        if result.is_ok() {
            store.set_refreshed(started);
        }
        (StatusCode::OK, result)
    };
    match blocking(refresh).await {
        (status, Ok(())) => device_answer(status, true, "Phonebook refresh triggered successfully"),
        (status, Err(message)) => device_answer(status, false, &message),
    }
}

pub async fn gigaset_status(State(store): AppState) -> Json<Value> {
    let status = move || {
        let settings = store.settings();
        let timestamps = store.timestamps();
        let has = |name| !settings.gigaset(name).is_empty();
        json!({
            "configured": has("deviceUrl") && has("username") && has("password"),
            "deviceUrl": settings.gigaset("deviceUrl"),
            "username": settings.gigaset("username"),
            "hasPassword": has("password"),
            "showRefreshReminder": settings.show_refresh_reminder(),
            "needsRefresh": timestamps.needs_refresh(),
            "phonebookModified": timestamps.phonebook_modified,
            "gigasetRefreshed": timestamps.gigaset_refreshed,
        })
    };
    Json(blocking(status).await)
}
